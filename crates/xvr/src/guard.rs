//! Deciding whether a new size for the image window is the user's doing.
//!
//! Desktops that remember window geometry per application send the remembered
//! size on focus changes (a right-click is enough), at any time and possibly
//! saved by an earlier run. Nothing in the event tells it apart from a border
//! drag, but a drag is a series of changing sizes and a remembered size is one
//! jump, repeated.

use std::time::{Duration, Instant};

use winit::dpi::PhysicalSize;

/// A drag produces sizes much closer together than this.
const DRAG_GAP: Duration = Duration::from_millis(500);

/// Equal but for rounding between logical and device pixels.
pub fn near(a: PhysicalSize<u32>, b: PhysicalSize<u32>) -> bool {
    a.width.abs_diff(b.width) <= 2 && a.height.abs_diff(b.height) <= 2
}

#[derive(Default)]
pub struct SizeGuard {
    /// Sizes the window has had before; these are never taken for a drag.
    had: Vec<PhysicalSize<u32>>,
    /// Where an unexpected series of sizes began, and when it last moved.
    series: Option<(PhysicalSize<u32>, Instant)>,
}

impl SizeGuard {
    /// Note that the application has moved the window from `old` to `new`.
    pub fn moved(&mut self, old: PhysicalSize<u32>, new: PhysicalSize<u32>) {
        self.had.retain(|r| !near(*r, new));
        if !near(old, new) {
            self.had.push(old);
            // Only recent sizes can still be in the desktop's memory.
            if self.had.len() > 32 {
                self.had.remove(0);
            }
        }
        self.series = None;
    }

    /// Whether to take `size` when the window should be `wanted`. `insisting`
    /// is set while the desktop is changing things around.
    pub fn accept(
        &mut self,
        size: PhysicalSize<u32>,
        wanted: PhysicalSize<u32>,
        insisting: bool,
        now: Instant,
    ) -> bool {
        if near(size, wanted) {
            return true;
        }
        if insisting || self.had.iter().any(|r| near(*r, size)) {
            return false;
        }
        match self.series {
            Some((start, last)) if now.duration_since(last) < DRAG_GAP => {
                // The start is kept, so that a slow drag adds up.
                self.series = Some((start, now));
                !near(start, size)
            }
            _ => {
                self.series = Some((size, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: u32, h: u32) -> PhysicalSize<u32> {
        PhysicalSize::new(w, h)
    }

    #[test]
    fn a_remembered_size_is_refused_however_often_and_late() {
        let mut guard = SizeGuard::default();
        let start = Instant::now();
        for n in 0..20 {
            // Repeated both quickly and after long gaps.
            let at = start + Duration::from_millis(n * if n < 10 { 50 } else { 5000 });
            assert!(!guard.accept(size(1584, 1056), size(960, 540), false, at));
        }
    }

    #[test]
    fn a_drag_is_followed_even_when_slow() {
        let mut guard = SizeGuard::default();
        let start = Instant::now();
        let mut wanted = size(960, 540);
        let mut taken = 0;
        for n in 1..40 {
            let at = start + Duration::from_millis(16 * u64::from(n));
            let next = size(960 + n, 540);
            if guard.accept(next, wanted, false, at) {
                wanted = next;
                taken += 1;
            }
        }
        assert!(taken > 30, "{taken}");
        assert_eq!(wanted, size(999, 540));
    }

    #[test]
    fn sizes_the_window_had_are_not_a_drag() {
        let mut guard = SizeGuard::default();
        let now = Instant::now();
        guard.moved(size(960, 540), size(300, 300));
        guard.moved(size(300, 300), size(500, 400));
        for old in [size(960, 540), size(300, 300), size(960, 540)] {
            assert!(!guard.accept(old, size(500, 400), false, now));
        }
    }
}
