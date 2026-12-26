//! Window backdrop material controller honoring `rustyfiles`'s `look.json`:
//! Mica, Mica Alt, Acrylic, Solid, and optional HyperGlass (`rf-glass`).

use dm_core::{GlassConfig, WindowMaterial};

/// The backdrop actually applied to the HWND after any hardware/OS fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveMaterial {
    Mica,
    MicaAlt,
    Acrylic,
    Solid,
    Glass,
}

#[derive(Default)]
pub struct BackdropController {
    hwnd: isize,
    active: Option<ActiveMaterial>,
    dark: Option<bool>,
    glass_attached: bool,
}

impl BackdropController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_material(&self) -> ActiveMaterial {
        self.active.unwrap_or(ActiveMaterial::Mica)
    }

    /// Applies the requested material, theme dark flag, and optional HyperGlass params.
    /// Falls back cleanly: `Glass -> Acrylic`, unsupported backdrop -> `Solid`.
    pub fn apply(
        &mut self,
        hwnd: isize,
        material: WindowMaterial,
        dark: bool,
        glass: Option<GlassConfig>,
    ) -> ActiveMaterial {
        if hwnd == 0 {
            return ActiveMaterial::Solid;
        }
        self.hwnd = hwnd;

        #[cfg(windows)]
        {
            set_immersive_dark_mode(hwnd, dark);
            let want_glass = material == WindowMaterial::Glass;
            if want_glass {
                if self.ensure_glass(hwnd, dark, glass.unwrap_or_default()) {
                    // Underlying DWM backdrop must be cleared so HyperGlass DirectComposition shows through.
                    let _ = set_dwm_backdrop(hwnd, WindowMaterial::Solid);
                    self.active = Some(ActiveMaterial::Glass);
                    self.dark = Some(dark);
                    return ActiveMaterial::Glass;
                }
                log::info!("backdrop: HyperGlass unavailable, falling back to Acrylic");
            } else if self.glass_attached {
                self.detach_glass(hwnd);
            }

            let target = if want_glass { WindowMaterial::Acrylic } else { material };
            let resolved = if set_dwm_backdrop(hwnd, target) {
                match target {
                    WindowMaterial::Mica => ActiveMaterial::Mica,
                    WindowMaterial::MicaAlt => ActiveMaterial::MicaAlt,
                    WindowMaterial::Acrylic => ActiveMaterial::Acrylic,
                    WindowMaterial::Solid | WindowMaterial::Glass => ActiveMaterial::Solid,
                }
            } else {
                ActiveMaterial::Solid
            };
            self.active = Some(resolved);
            self.dark = Some(dark);
            resolved
        }

        #[cfg(not(windows))]
        {
            let _ = (material, dark, glass);
            self.active = Some(ActiveMaterial::Solid);
            self.dark = Some(dark);
            ActiveMaterial::Solid
        }
    }

    #[cfg(all(windows, feature = "hyperglass"))]
    fn ensure_glass(&mut self, hwnd: isize, dark: bool, cfg: GlassConfig) -> bool {
        rf_glass::set_look(rf_glass::LookParams {
            frost: cfg.frost.min(100) as f32,
            tint: cfg.tint.min(100) as f32,
            refraction: cfg.refraction.min(100) as f32,
            saturation: cfg.saturation.min(100) as f32,
        });
        if !self.glass_attached {
            if !rf_glass::attach(hwnd, dark) {
                return false;
            }
            self.glass_attached = true;
        } else if self.dark != Some(dark) {
            rf_glass::set_dark(hwnd, dark);
        }
        !matches!(rf_glass::state(hwnd), rf_glass::GlassState::Failed(_))
    }

    #[cfg(all(windows, not(feature = "hyperglass")))]
    fn ensure_glass(&mut self, _hwnd: isize, _dark: bool, _cfg: GlassConfig) -> bool {
        false
    }

    #[cfg(all(windows, feature = "hyperglass"))]
    fn detach_glass(&mut self, hwnd: isize) {
        rf_glass::detach(hwnd);
        self.glass_attached = false;
    }

    #[cfg(all(windows, not(feature = "hyperglass")))]
    fn detach_glass(&mut self, _hwnd: isize) {
        self.glass_attached = false;
    }
}

impl Drop for BackdropController {
    fn drop(&mut self) {
        #[cfg(all(windows, feature = "hyperglass"))]
        if self.glass_attached && self.hwnd != 0 {
            rf_glass::detach(self.hwnd);
        }
    }
}

/// Drives a spring-animated liquid glass lens on `rf-glass`'s dedicated Direct3D 11 GPU thread.
/// Coordinates are logical pixels converted by `scale_factor`. No-op without HyperGlass.
#[cfg(all(windows, feature = "hyperglass"))]
#[allow(clippy::too_many_arguments)]
pub fn set_lens(
    hwnd: isize,
    slot: u8,
    key: u64,
    rect: [f32; 4],
    clip: [f32; 4],
    radius_px: f32,
    animate: bool,
) {
    if hwnd == 0 {
        return;
    }
    rf_glass::set_lens(
        hwnd,
        slot,
        Some(rf_glass::LensSpec {
            key,
            rect,
            clip,
            radius: radius_px,
        }),
        animate,
    );
}

#[cfg(not(all(windows, feature = "hyperglass")))]
#[allow(clippy::too_many_arguments)]
pub fn set_lens(
    _hwnd: isize,
    _slot: u8,
    _key: u64,
    _rect: [f32; 4],
    _clip: [f32; 4],
    _radius_px: f32,
    _animate: bool,
) {
}

#[cfg(all(windows, feature = "hyperglass"))]
pub fn clear_lens(hwnd: isize, slot: u8, animate: bool) {
    if hwnd != 0 {
        rf_glass::set_lens(hwnd, slot, None, animate);
    }
}

#[cfg(not(all(windows, feature = "hyperglass")))]
pub fn clear_lens(_hwnd: isize, _slot: u8, _animate: bool) {}

#[cfg(windows)]
fn set_immersive_dark_mode(hwnd: isize, dark: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let val: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&val).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(windows)]
fn set_dwm_backdrop(hwnd: isize, material: WindowMaterial) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute,
    };
    let kind = match material {
        WindowMaterial::Mica => DWMSBT_MAINWINDOW.0,
        WindowMaterial::MicaAlt => DWMSBT_TABBEDWINDOW.0,
        WindowMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW.0,
        WindowMaterial::Solid | WindowMaterial::Glass => DWMSBT_NONE.0,
    };
    unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::from_ref(&kind).cast(),
            std::mem::size_of::<i32>() as u32,
        )
        .is_ok()
    }
}
