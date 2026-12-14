//! Decoding in the background, with the neighbours of the current file decoded
//! ahead of time so that stepping through a folder is immediate.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use xv_core::Loaded;

/// Decoded pictures kept in memory, in bytes.
const BUDGET: usize = 768 << 20;

/// What a file looked like when it was read, to notice changes.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

pub(crate) type Outcome = Result<Arc<Loaded>, String>;

#[derive(Default)]
struct State {
    /// Most urgent first. Replaced whenever the user moves.
    queue: VecDeque<PathBuf>,
    working: HashSet<PathBuf>,
    ready: HashMap<PathBuf, (Stamp, Outcome)>,
    /// Ready entries, least recently wanted first.
    age: VecDeque<PathBuf>,
    closed: bool,
}

impl State {
    fn touch(&mut self, path: &Path) {
        self.age.retain(|p| p != path);
        self.age.push_back(path.to_path_buf());
    }

    fn evict(&mut self) {
        let size = |o: &Outcome| o.as_ref().map_or(0, |l| l.image.pixels().len() * 3);
        let mut used: usize = self.ready.values().map(|(_, o)| size(o)).sum();
        // Whatever is newest stays, however large it is.
        while (used > BUDGET || self.ready.len() > 256) && self.age.len() > 1 {
            let Some(old) = self.age.pop_front() else {
                break;
            };
            if let Some((_, o)) = self.ready.remove(&old) {
                used -= size(&o);
            }
        }
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic elsewhere leaves the maps usable.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Loader(Arc<Shared>);

fn work(shared: &Shared) {
    let mut state = shared.lock();
    loop {
        if state.closed {
            return;
        }
        let Some(path) = state.queue.pop_front() else {
            state = shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        // One already being read is left to the thread reading it.
        if state.ready.contains_key(&path) || !state.working.insert(path.clone()) {
            continue;
        }
        drop(state);
        let seen = stamp(&path);
        let outcome = xv_core::load(&path)
            .map(Arc::new)
            .map_err(|e| e.to_string());
        state = shared.lock();
        state.working.remove(&path);
        state.ready.insert(path.clone(), (seen, outcome));
        state.touch(&path);
        state.evict();
    }
}

impl Loader {
    pub(crate) fn new() -> Self {
        let shared = Arc::new(Shared::default());
        // Several, so reading ahead keeps pace with a held-down key.
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2);
        for _ in 0..workers.clamp(2, 4) {
            let shared = shared.clone();
            std::thread::spawn(move || work(&shared));
        }
        Self(shared)
    }

    /// Ask for these files, most urgent first, forgetting earlier requests.
    pub(crate) fn want(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut state = self.0.lock();
        state.queue.clear();
        for path in paths {
            // A file that changed on disk is read again.
            if state
                .ready
                .get(&path)
                .is_some_and(|(s, _)| *s != stamp(&path))
            {
                state.ready.remove(&path);
            }
            if state.ready.contains_key(&path) {
                state.touch(&path);
            } else {
                state.queue.push_back(path);
            }
        }
        drop(state);
        self.0.wake.notify_all();
    }

    /// The result for `path`, if decoding has finished. A result made from
    /// an older version of the file is thrown away and decoding starts again.
    pub(crate) fn get(&self, path: &Path) -> Option<Outcome> {
        let now = stamp(path);
        let mut state = self.0.lock();
        match state.ready.get(path) {
            Some((seen, o)) if *seen == now => return Some(o.clone()),
            Some(_) => {
                state.ready.remove(path);
            }
            None => {}
        }
        if !state.working.contains(path) && !state.queue.iter().any(|p| p == path) {
            state.queue.push_front(path.to_path_buf());
            self.0.wake.notify_one();
        }
        None
    }

    pub(crate) fn forget(&self, path: &Path) {
        let mut state = self.0.lock();
        state.ready.remove(path);
        state.age.retain(|p| p != path);
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.wake.notify_all();
    }
}
