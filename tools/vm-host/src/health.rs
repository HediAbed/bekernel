use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Default)]
pub struct Health {
    stopping: AtomicBool,
    failure: Mutex<Option<String>>,
    exit: Mutex<Option<i32>>,
}

impl Health {
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    pub fn fail(&self, message: String) {
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        failure.get_or_insert(message);
    }

    pub fn take_failure(&self) -> Option<String> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Health {
    pub fn request_exit(&self, code: i32) {
        self.exit.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(code);
    }

    pub fn take_exit(&self) -> Option<i32> {
        self.exit.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}
