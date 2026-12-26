//! Queries Windows' system animation preference (`SPI_GETCLIENTAREAANIMATION`) so
//! Reduce Motion is honored automatically when enabled in Windows Accessibility settings.

#[cfg(windows)]
pub fn system_animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_ok() { enabled != 0 } else { true }
}

#[cfg(not(windows))]
pub fn system_animations_enabled() -> bool {
    true
}
