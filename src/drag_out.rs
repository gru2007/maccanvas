//! File export requests from the Screen Sharing worker.

#[cfg(any(windows, test))]
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};
use tempfile::NamedTempFile;

#[cfg(windows)]
#[path = "drag_out/windows.rs"]
mod windows;
#[cfg(windows)]
pub use windows::{NativeDrag, pointer_left_window};

/// The session worker owns this end of the transfer. Explorer only receives
/// the temporary file after the Screen Sharing download finishes.
pub struct ExportRequest {
    pub(crate) name: String,
    sender: Sender<NamedTempFile>,
    cancelled: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
}

impl ExportRequest {
    #[cfg(any(windows, test))]
    pub(crate) fn new(name: String) -> (Self, Receiver<NamedTempFile>) {
        let (sender, receiver) = mpsc::channel();
        (
            Self {
                name,
                sender,
                cancelled: Arc::new(AtomicBool::new(false)),
                requested: Arc::new(AtomicBool::new(false)),
            },
            receiver,
        )
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn request_signal(&self) -> Arc<AtomicBool> {
        self.requested.clone()
    }

    pub(crate) fn complete(self, file: NamedTempFile) {
        let _ = self.sender.send(file);
    }
}
