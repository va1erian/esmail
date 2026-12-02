//! The scroll benchmark: drives one scroll position per frame, painting each
//! synchronously, and reports frame intervals, UI-thread CPU per frame and
//! (for Blitz) frames shown with part of the page missing.
//!
//! A frame here is `UpdateWindow` on the view: paint, `EndDraw` and present,
//! as the message loop would run them. Presenting may wait for the display's
//! vertical blank, so intervals are quantised to the refresh rate and the
//! interesting figure is how many exceed one refresh.

use std::time::Instant;

use std::time::Duration;

use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use crate::host::View;

/// Wheel scrolling: one notch (60 DIP) per frame, down to the end and back.
pub const WHEEL_STEP_DIP: f32 = 60.0;
/// Jumps (End, Home, the middle...), each held this many frames.
pub const HOLD_FRAMES: usize = 30;

pub struct Run {
    pub name: &'static str,
    /// Milliseconds between consecutive frames.
    pub intervals: Vec<f64>,
    /// Milliseconds of UI-thread CPU per frame.
    pub cpu: Vec<f64>,
    pub incomplete: u64,
}

impl Run {
    pub fn report(&self, refresh_ms: f64) -> String {
        let over = self.intervals.iter().filter(|&&t| t > refresh_ms * 1.5).count();
        format!(
            "{:<6} frames {:>4}  interval p50 {:>5.1} p95 {:>5.1} p99 {:>5.1} max {:>6.1} ms  \
             >1.5 refresh {:>3}  ui cpu p50 {:>5.2} p95 {:>5.2} max {:>6.2} ms  incomplete {:>3}",
            self.name,
            self.intervals.len(),
            percentile(&self.intervals, 0.50),
            percentile(&self.intervals, 0.95),
            percentile(&self.intervals, 0.99),
            percentile(&self.intervals, 1.0),
            over,
            percentile(&self.cpu, 0.50),
            percentile(&self.cpu, 0.95),
            percentile(&self.cpu, 1.0),
            self.incomplete,
        )
    }
}

/// Paints the view at each position in turn, one frame each.
pub fn run(view: &View, name: &'static str, positions: &[f32], clock: &CycleClock) -> Run {
    let hwnd = view.hwnd().raw() as _;
    let incomplete = view.incomplete_frames();
    let mut intervals = Vec::with_capacity(positions.len());
    let mut cpu = Vec::with_capacity(positions.len());
    let mut last = Instant::now();
    for &y in positions {
        let before = thread_cycles();
        view.set_scroll(y);
        // SAFETY: `hwnd` is the view's live window; `set_scroll` invalidated it.
        unsafe { UpdateWindow(hwnd) };
        cpu.push(clock.ms(thread_cycles() - before));
        let now = Instant::now();
        intervals.push((now - last).as_secs_f64() * 1000.0);
        last = now;
    }
    Run {
        name,
        intervals,
        cpu,
        incomplete: view.incomplete_frames() - incomplete,
    }
}

/// The page's furthest scroll offset: scroll past the end and let a paint
/// clamp it.
pub fn max_scroll(view: &View) -> f32 {
    view.set_scroll(f32::MAX / 2.0);
    // SAFETY: as in `run`.
    unsafe { UpdateWindow(view.hwnd().raw() as _) };
    let max = view.scroll();
    view.set_scroll(0.0);
    max
}

/// Down to `max` a notch at a time, and back up.
pub fn wheel_positions(max: f32) -> Vec<f32> {
    let steps = (max / WHEEL_STEP_DIP).ceil() as usize;
    let down = (0..=steps).map(|i| (i as f32 * WHEEL_STEP_DIP).min(max));
    let up = (0..steps).rev().map(|i| i as f32 * WHEEL_STEP_DIP);
    down.chain(up).collect()
}

/// End, Home, then the middle and the quarters, each held a while.
pub fn jump_positions(max: f32) -> Vec<f32> {
    [1.0, 0.0, 0.5, 0.25, 0.75, 1.0]
        .iter()
        .flat_map(|f| std::iter::repeat_n(max * f, HOLD_FRAMES))
        .collect()
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// Converts this thread's CPU cycles to milliseconds. Windows counts thread
/// time in scheduler ticks (about 15.6 ms), too coarse for one frame, but
/// counts cycles exactly; the rate comes from a short busy wait.
pub struct CycleClock {
    per_ms: f64,
}

impl CycleClock {
    pub fn calibrate() -> CycleClock {
        let span = Duration::from_millis(100);
        let (start, cycles) = (Instant::now(), thread_cycles());
        while start.elapsed() < span {
            std::hint::spin_loop();
        }
        let per_ms = (thread_cycles() - cycles) as f64 / start.elapsed().as_secs_f64() / 1000.0;
        CycleClock { per_ms }
    }

    fn ms(&self, cycles: u64) -> f64 {
        cycles as f64 / self.per_ms
    }
}

fn thread_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: the pseudo-handle is always valid and `cycles` outlives the call.
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    cycles
}
