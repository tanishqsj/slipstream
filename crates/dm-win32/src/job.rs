//! Windows Job Object RAII guard configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
//! Guarantees `aria2c.exe` terminates immediately even if Slipstream panics or is killed.

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
use std::process::Child;

#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};

pub struct JobObject {
    #[cfg(windows)]
    handle: HANDLE,
}

// Job object handles are kernel objects safe to send/share across threads.
unsafe impl Send for JobObject {}
unsafe impl Sync for JobObject {}

impl JobObject {
    /// Creates an anonymous Job Object with `KILL_ON_JOB_CLOSE`.
    #[cfg(windows)]
    pub fn new_kill_on_close() -> Result<Self, String> {
        let handle = unsafe { CreateJobObjectW(None, None) }
            .map_err(|e| format!("CreateJobObjectW failed: {e}"))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(e) = ok {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("SetInformationJobObject failed: {e}"));
        }
        Ok(Self { handle })
    }

    #[cfg(not(windows))]
    pub fn new_kill_on_close() -> Result<Self, String> {
        Ok(Self {})
    }

    /// Assigns a spawned child process to this Job Object.
    #[cfg(windows)]
    pub fn assign_child(&self, child: &Child) -> Result<(), String> {
        let proc_handle = HANDLE(child.as_raw_handle());
        unsafe { AssignProcessToJobObject(self.handle, proc_handle) }
            .map_err(|e| format!("AssignProcessToJobObject failed: {e}"))
    }

    #[cfg(not(windows))]
    pub fn assign_child(&self, _child: &Child) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for JobObject {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}
