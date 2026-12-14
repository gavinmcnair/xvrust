//! Playing animations: frames are decoded on a thread, then swapped into the
//! picture as their time comes.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

use xv_core::{AnimationFrame, Image};

pub(crate) enum Player {
    Decoding {
        first: Arc<Image>,
        frames: Receiver<Vec<AnimationFrame>>,
    },
    Playing {
        frames: Vec<AnimationFrame>,
        at: usize,
        due: Instant,
    },
}

impl Player {
    /// Start decoding `path`, whose first frame is on screen as `first`.
    pub(crate) fn open(path: PathBuf, first: Arc<Image>) -> Player {
        let (send, frames) = channel();
        std::thread::spawn(move || {
            if let Ok(Some(all)) = xv_core::animation(&path) {
                // The viewer may have moved on already.
                let _ = send.send(all);
            }
        });
        Player::Decoding { first, frames }
    }

    /// Advance if due. `shown` is the picture on screen: should anything else
    /// have changed it, this returns `None` and playback is over.
    pub(crate) fn tick(mut self, shown: &mut Arc<Image>) -> (Option<Player>, Option<usize>) {
        match &mut self {
            Player::Decoding { first, frames } => {
                if !Arc::ptr_eq(shown, first) {
                    return (None, None);
                }
                match frames.try_recv() {
                    Ok(frames) => {
                        let due = Instant::now() + frames[0].1;
                        *shown = frames[0].0.clone();
                        let playing = Player::Playing { frames, at: 0, due };
                        (Some(playing), Some(0))
                    }
                    Err(TryRecvError::Empty) => (Some(self), None),
                    Err(TryRecvError::Disconnected) => (None, None),
                }
            }
            Player::Playing { frames, at, due } => {
                if !Arc::ptr_eq(shown, &frames[*at].0) {
                    return (None, None);
                }
                let now = Instant::now();
                if now < *due {
                    return (Some(self), None);
                }
                *at = (*at + 1) % frames.len();
                // Fall behind gracefully rather than racing to catch up.
                *due = (*due + frames[*at].1).max(now);
                *shown = frames[*at].0.clone();
                let frame = *at;
                (Some(self), Some(frame))
            }
        }
    }
}
