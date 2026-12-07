//! Background jobs for the UI: run blocking work (commands, scans) in a
//! thread and poll the result each frame. While a job runs, the UI asks for
//! a repaint every 100 ms; once it is done, the app is idle again (0% CPU).

use eframe::egui;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// True while any background job of this process runs (postpones the
/// inactivity sign-out).
pub fn busy() -> bool {
    RUNNING.load(Ordering::SeqCst) > 0
}

pub struct Job<T> {
    rx: Receiver<T>,
    pub started: Instant,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        RUNNING.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            // Decrements even if `work` panics.
            struct Done;
            impl Drop for Done {
                fn drop(&mut self) {
                    RUNNING.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _done = Done;
            let _ = tx.send(work());
        });
        Self { rx, started: Instant::now() }
    }

    /// The result once done; schedules a repaint while still running.
    /// A panicking job yields `None` forever — wrap fallible work in
    /// `Result` instead of panicking.
    pub fn poll(&self, ctx: &egui::Context) -> Option<T> {
        match self.rx.try_recv() {
            Ok(v) => Some(v),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                None
            }
            Err(TryRecvError::Disconnected) => None,
        }
    }
}

/// Polls an optional job slot: returns the result and clears the slot.
pub fn take<T: Send + 'static>(slot: &mut Option<Job<T>>, ctx: &egui::Context) -> Option<T> {
    let done = slot.as_ref()?.poll(ctx)?;
    *slot = None;
    Some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_delivers_result() {
        let ctx = egui::Context::default();
        let mut slot = Some(Job::spawn(|| 40 + 2));
        let mut got = None;
        for _ in 0..200 {
            got = take(&mut slot, &ctx);
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, Some(42));
        assert!(slot.is_none());
    }
}
