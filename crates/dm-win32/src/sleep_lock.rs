//! RAII sleep-lock guard using `SetThreadExecutionState` to prevent Windows
//! from sleeping while downloads are active.

#[derive(Default)]
pub struct SleepLock {
    held: bool,
}

impl SleepLock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Ensures the execution state matches `active`.
    pub fn set_active(&mut self, active: bool) {
        if self.held == active {
            return;
        }
        #[cfg(windows)]
        {
            use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
            let flags = if active {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            unsafe {
                let _ = SetThreadExecutionState(flags);
            }
        }
        self.held = active;
    }
}

impl Drop for SleepLock {
    fn drop(&mut self) {
        self.set_active(false);
    }
}
