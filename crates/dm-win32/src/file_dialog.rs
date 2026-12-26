//! Native Windows `IFileOpenDialog` helper for picking a local `.torrent` file off the UI thread.

use std::path::PathBuf;

#[cfg(windows)]
pub fn pick_torrent_file(owner_hwnd: isize) -> Option<PathBuf> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::w;

    unsafe {
        let init_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog =
            match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                Ok(d) => d,
                Err(_) => {
                    if init_hr.is_ok() {
                        CoUninitialize();
                    }
                    return None;
                }
            };

        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("Torrent files (*.torrent)"),
                pszSpec: w!("*.torrent"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("All files (*.*)"),
                pszSpec: w!("*.*"),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(w!("Open .torrent file"));
        if let Ok(opts) = dialog.GetOptions() {
            let _ = dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST);
        }

        let owner = (owner_hwnd != 0).then(|| HWND(owner_hwnd as *mut c_void));
        let picked = if dialog.Show(owner).is_ok() {
            dialog.GetResult().ok().and_then(|item| {
                let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path = raw.to_string().ok().map(PathBuf::from);
                CoTaskMemFree(Some(raw.0 as *const c_void));
                path
            })
        } else {
            None
        };

        drop(dialog);
        if init_hr.is_ok() {
            CoUninitialize();
        }
        picked
    }
}

#[cfg(not(windows))]
pub fn pick_torrent_file(_owner_hwnd: isize) -> Option<PathBuf> {
    None
}
