//! Tiny background-job helper: run a closure on a thread, poll the result from the UI.

use std::sync::mpsc::{channel, Receiver, TryRecvError};

pub struct Pending<T>(Receiver<Result<T, String>>);

pub fn spawn<T: Send + 'static>(ctx: &eframe::egui::Context, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Pending<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown".into());
            Err(format!("internal error: {}", msg))
        });
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    Pending(rx)
}

impl<T> Pending<T> {
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.0.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("background task ended unexpectedly".into())),
        }
    }
}

/// Poll an optional pending job; returns the result once and clears the slot.
pub fn take<T>(slot: &mut Option<Pending<T>>) -> Option<Result<T, String>> {
    let r = slot.as_mut()?.poll();
    if r.is_some() {
        *slot = None;
    }
    r
}

/// A progress channel for long jobs (log lines + fraction).
#[derive(Clone)]
pub struct Progress {
    inner: std::sync::Arc<std::sync::Mutex<ProgressState>>,
    ctx: eframe::egui::Context,
}

#[derive(Default, Clone)]
pub struct ProgressState {
    pub log: Vec<String>,
    pub frac: f32,
    pub done: bool,
    pub cancel: bool,
}

impl Progress {
    pub fn new(ctx: &eframe::egui::Context) -> Self {
        Progress { inner: Default::default(), ctx: ctx.clone() }
    }
    pub fn log(&self, s: impl Into<String>) {
        if let Ok(mut g) = self.inner.lock() {
            g.log.push(format!("[{}] {}", chrono::Local::now().format("%H:%M:%S"), s.into()));
            if g.log.len() > 5000 {
                g.log.drain(0..1000);
            }
        }
        self.ctx.request_repaint();
    }
    pub fn set(&self, f: f32) {
        if let Ok(mut g) = self.inner.lock() {
            g.frac = f.clamp(0.0, 1.0);
        }
        self.ctx.request_repaint();
    }
    pub fn finish(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.done = true;
            g.frac = 1.0;
        }
        self.ctx.request_repaint();
    }
    pub fn cancelled(&self) -> bool {
        self.inner.lock().map(|g| g.cancel).unwrap_or(false)
    }
    pub fn request_cancel(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.cancel = true;
        }
    }
    pub fn state(&self) -> ProgressState {
        self.inner.lock().map(|g| g.clone()).unwrap_or_default()
    }
}
