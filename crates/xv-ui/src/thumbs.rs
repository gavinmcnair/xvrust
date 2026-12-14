//! Thumbnails, made on background threads as they are asked for and kept for
//! the browser and the sidebar.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use xv_core::Image;

/// Largest thumbnail, in device pixels.
pub(crate) const MAX: (u32, u32) = (192, 144);
/// How many to keep; about 250 MB at the largest size.
const KEEP: usize = 3000;

/// `None` marks a file that could not be decoded.
pub(crate) type Thumb = Option<Arc<Image>>;

#[derive(Default)]
struct State {
    queue: VecDeque<PathBuf>,
    /// Being made now, so not to be queued a second time.
    working: HashSet<PathBuf>,
    ready: HashMap<PathBuf, Thumb>,
    order: VecDeque<PathBuf>,
    /// Counts finished thumbnails, so the windows know when to redraw.
    made: u64,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
pub(crate) struct Thumbs {
    shared: Arc<Shared>,
    started: bool,
    seen: u64,
}

fn work(shared: &Shared) {
    let mut state = shared.lock();
    while !state.closed {
        let Some(path) = state.queue.pop_front() else {
            state = shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        if state.ready.contains_key(&path) {
            continue;
        }
        state.working.insert(path.clone());
        drop(state);
        // A decoder panic must not leave the count wrong.
        let made = std::panic::catch_unwind(|| xv_core::thumbnail(&path, MAX.0, MAX.1).ok());
        let thumb = made.unwrap_or(None).map(Arc::new);
        state = shared.lock();
        state.working.remove(&path);
        state.made += 1;
        state.ready.insert(path.clone(), thumb);
        state.order.push_back(path);
        while state.order.len() > KEEP {
            if let Some(old) = state.order.pop_front() {
                state.ready.remove(&old);
            }
        }
    }
}

impl Thumbs {
    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get() - 1);
        for _ in 0..threads.clamp(1, 6) {
            let shared = self.shared.clone();
            std::thread::spawn(move || work(&shared));
        }
    }

    /// Ask for these, most urgent first, dropping requests no longer visible.
    pub(crate) fn want(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut state = self.shared.lock();
        state.queue.clear();
        let missing: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| !state.ready.contains_key(p) && !state.working.contains(p))
            .collect();
        if missing.is_empty() {
            return;
        }
        state.queue.extend(missing);
        drop(state);
        self.start();
        self.shared.wake.notify_all();
    }

    /// The thumbnail if it has been made: `None` means not yet.
    pub(crate) fn get(&self, path: &Path) -> Option<Thumb> {
        self.shared.lock().ready.get(path).cloned()
    }

    /// Forget everything about these files, so they are made again.
    pub(crate) fn forget(&self, paths: &[PathBuf]) {
        let mut state = self.shared.lock();
        for p in paths {
            state.ready.remove(p);
        }
    }

    pub(crate) fn busy(&self) -> bool {
        let state = self.shared.lock();
        !state.queue.is_empty() || !state.working.is_empty()
    }

    /// True if thumbnails have finished since the last call.
    pub(crate) fn collect(&mut self) -> bool {
        let made = self.shared.lock().made;
        std::mem::replace(&mut self.seen, made) != made
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}
