//! Closed-form damped harmonic oscillator springs ported from `rustyfiles`'s
//! `rf-glass/src/spring.rs`, with selectable user presets (`Snappy`, `Bouncy`, `Calm`, `Off`).
//!
//! Using the exact analytical solution guarantees frame-rate-independent motion at
//! 60 / 120 / 144 / 240 Hz, never blows up after a stall, and settles cleanly to rest
//! so the UI uses 0% CPU when nothing is moving.

use serde::{Deserialize, Serialize};

/// Longest step integrated at once (prevents teleporting after a stall).
pub const MAX_STEP: f32 = 0.05;
const REST_DISTANCE: f32 = 0.25;
const REST_SPEED: f32 = 1.0;
const TRAVEL_EPS: f32 = 0.5;

/// User-selectable motion feel exposed in Options → Interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPreset {
    /// Matches `rustyfiles`'s exact spring feel (~1% overshoot, crisp settle).
    #[default]
    Snappy,
    /// Playful spring pop (~8% overshoot).
    Bouncy,
    /// Critically damped smooth glide (zero overshoot).
    Calm,
    /// Instant state changes (also honored automatically when Reduce Motion is enabled).
    Off,
}

impl MotionPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Snappy => "Snappy",
            Self::Bouncy => "Bouncy",
            Self::Calm => "Calm",
            Self::Off => "Off",
        }
    }

    pub fn is_enabled(self) -> bool {
        self != Self::Off
    }

    /// `(omega_lead, omega_trail, zeta)` parameters for the closed-form damped spring.
    pub fn params(self) -> (f32, f32, f32) {
        match self {
            Self::Snappy => (22.0, 15.0, 0.82),
            Self::Bouncy => (26.0, 15.0, 0.62),
            Self::Calm => (20.0, 16.0, 1.0),
            Self::Off => (0.0, 0.0, 1.0),
        }
    }

    /// Duration in milliseconds for eased pop-in / dropdown / tab-switch animations.
    pub fn reveal_ms(self) -> u64 {
        match self {
            Self::Snappy => 200,
            Self::Bouncy => 255,
            Self::Calm => 225,
            Self::Off => 0,
        }
    }

    /// Spatial easing curve (`0.0` at `t=0`, `1.0` at `t=1`, slight overshoot on `Bouncy`/`Snappy`).
    /// Always clamp before passing to `opacity(...)`.
    pub fn ease_spatial(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Off => 1.0,
            Self::Calm => 1.0 - (1.0 - t).powi(4),
            Self::Snappy => {
                // Gentle ease-out-back (c1 = 0.75) for a subtle crisp snap.
                let c1 = 0.75;
                let c3 = c1 + 1.0;
                1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
            }
            Self::Bouncy => {
                // Playful spring overshoot (c1 = 1.95).
                let c1 = 1.95;
                let c3 = c1 + 1.0;
                1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
            }
        }
    }
}

/// 1D closed-form damped harmonic spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
    pub omega: f32,
    pub zeta: f32,
}

impl Spring {
    pub fn at(x: f32, preset: MotionPreset) -> Self {
        let (omega, _, zeta) = preset.params();
        Self {
            pos: x,
            vel: 0.0,
            target: x,
            omega,
            zeta,
        }
    }

    pub fn set_target(&mut self, target: f32, preset: MotionPreset) {
        self.target = target;
        if preset == MotionPreset::Off {
            self.snap(target);
            return;
        }
        let (omega, _, zeta) = preset.params();
        self.omega = omega;
        self.zeta = zeta;
    }

    pub fn snap(&mut self, x: f32) {
        self.pos = x;
        self.vel = 0.0;
        self.target = x;
    }

    pub fn step(&mut self, dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP)
        } else {
            0.0
        };
        if dt == 0.0 || self.omega <= 0.0 {
            if self.omega <= 0.0 {
                self.snap(self.target);
            }
            return;
        }
        let w = self.omega;
        let z = self.zeta.clamp(0.2, 2.0);
        let e0 = self.pos - self.target;
        let v0 = self.vel;

        if z < 0.999 {
            // Underdamped oscillator (Snappy / Bouncy).
            let wd = w * (1.0 - z * z).sqrt();
            let decay = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let b = (v0 + z * w * e0) / wd;
            self.pos = self.target + decay * (e0 * c + b * s);
            self.vel = decay * (v0 * c - (w * w * e0 + z * w * v0) / wd * s);
        } else {
            // Critically damped limit (Calm) — no division by zero at zeta = 1.0.
            let decay = (-w * dt).exp();
            let b = v0 + w * e0;
            self.pos = self.target + decay * (e0 + b * dt);
            self.vel = decay * (v0 - w * b * dt);
        }

        if self.rested() {
            self.snap(self.target);
        }
    }

    pub fn rested(&self) -> bool {
        (self.pos - self.target).abs() < REST_DISTANCE && self.vel.abs() < REST_SPEED
    }

    pub fn settled(&self) -> bool {
        self.pos == self.target && self.vel == 0.0
    }
}

/// 4-edge rectangle spring (`[left, top, right, bottom]`) whose leading edge stretches ahead
/// of the trailing edge during travel, matching `rustyfiles`'s liquid glass lens motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectSpring {
    pub e: [Spring; 4],
}

fn edges(r: [f32; 4]) -> [f32; 4] {
    [r[0], r[1], r[0] + r[2], r[1] + r[3]]
}

impl RectSpring {
    pub fn at(r: [f32; 4], preset: MotionPreset) -> Self {
        Self {
            e: edges(r).map(|x| Spring::at(x, preset)),
        }
    }

    pub fn snap(&mut self, r: [f32; 4]) {
        for (s, x) in self.e.iter_mut().zip(edges(r)) {
            s.snap(x);
        }
    }

    pub fn slide_to(&mut self, r: [f32; 4], preset: MotionPreset) {
        if preset == MotionPreset::Off {
            self.snap(r);
            return;
        }
        let (w_lead, w_trail, zeta) = preset.params();
        let old = self.target_rect();
        let dx = (r[0] + r[2] * 0.5) - (old[0] + old[2] * 0.5);
        let dy = (r[1] + r[3] * 0.5) - (old[1] + old[3] * 0.5);
        let pick = |d: f32| {
            if d > TRAVEL_EPS {
                (w_trail, w_lead)
            } else if d < -TRAVEL_EPS {
                (w_lead, w_trail)
            } else {
                (w_lead, w_lead)
            }
        };
        let (lx, rx) = pick(dx);
        let (ty, by) = pick(dy);
        for ((s, x), w) in self.e.iter_mut().zip(edges(r)).zip([lx, ty, rx, by]) {
            s.target = x;
            s.omega = w;
            s.zeta = zeta;
        }
    }

    pub fn step(&mut self, dt: f32) {
        for s in &mut self.e {
            s.step(dt);
        }
    }

    pub fn settled(&self) -> bool {
        self.e.iter().all(Spring::settled)
    }

    pub fn rect(&self) -> [f32; 4] {
        let [l, t, r, b] = self.e.map(|s| s.pos);
        [l, t, (r - l).max(0.0), (b - t).max(0.0)]
    }

    pub fn target_rect(&self) -> [f32; 4] {
        let [l, t, r, b] = self.e.map(|s| s.target);
        [l, t, (r - l).max(0.0), (b - t).max(0.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calm_settles_without_overshoot_and_bouncy_overshoots() {
        let mut calm = Spring::at(0.0, MotionPreset::Calm);
        calm.set_target(100.0, MotionPreset::Calm);
        for _ in 0..80 {
            calm.step(1.0 / 60.0);
            assert!(calm.pos <= 100.001, "calm overshot: {}", calm.pos);
        }
        assert!(calm.settled());

        let mut bouncy = Spring::at(0.0, MotionPreset::Bouncy);
        bouncy.set_target(100.0, MotionPreset::Bouncy);
        let mut peak = 0.0f32;
        for _ in 0..80 {
            bouncy.step(1.0 / 60.0);
            peak = peak.max(bouncy.pos);
        }
        assert!(peak > 103.0, "bouncy should visibly overshoot, peak={peak}");
        assert!(bouncy.settled());
    }

    #[test]
    fn handles_nan_and_stretches_leading_edge() {
        let mut r = RectSpring::at([0.0, 0.0, 100.0, 32.0], MotionPreset::Snappy);
        r.slide_to([0.0, 120.0, 100.0, 32.0], MotionPreset::Snappy);
        r.step(f32::NAN);
        assert_eq!(r.rect(), [0.0, 0.0, 100.0, 32.0]);
        r.step(1.0 / 60.0);
        // Moving down: bottom edge leads top edge, so height stretches > 32 px mid-travel.
        assert!(r.rect()[3] > 32.0, "rect should stretch while sliding");
    }
}
