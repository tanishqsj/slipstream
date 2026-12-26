//! Windows taskbar button progress (`ITaskbarList3`), matching `rustyfiles`'s `rf-win::taskbar_progress`.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TaskbarState {
    None,
    Busy,
    Normal(f32),
    Paused(f32),
    Error(f32),
}

#[cfg(windows)]
pub fn set_taskbar_progress(hwnd: isize, state: TaskbarState) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
        TaskbarList,
    };

    thread_local! {
        static LIST: Option<ITaskbarList3> = unsafe {
            CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                .ok()
                .filter(|l| l.HrInit().is_ok())
        };
    }

    if hwnd == 0 {
        return;
    }
    LIST.with(|list| {
        let Some(list) = list else { return };
        let h = HWND(hwnd as *mut _);
        unsafe {
            let (flag, value) = match state {
                TaskbarState::None => (TBPF_NOPROGRESS, None),
                TaskbarState::Busy => (TBPF_INDETERMINATE, None),
                TaskbarState::Normal(v) => (TBPF_NORMAL, Some(v)),
                TaskbarState::Paused(v) => (TBPF_PAUSED, Some(v)),
                TaskbarState::Error(v) => (TBPF_ERROR, Some(v)),
            };
            if let Some(v) = value {
                let _ = list.SetProgressValue(h, (v.clamp(0.0, 1.0) * 1000.0) as u64, 1000);
            }
            let _ = list.SetProgressState(h, flag);
        }
    });
}

#[cfg(not(windows))]
pub fn set_taskbar_progress(_hwnd: isize, _state: TaskbarState) {}
