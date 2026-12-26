//! Unified spring-glide motion bundle powering:
//! - Smooth wheel / touchpad scrolling on every `uniform_list` and `overflow_y_scroll` container
//!   (using `rustyfiles`'s verified `DispatchPhase::Capture` `ScrollEvent` canvas probe pattern)
//! - Gliding active selection pills across every tab strip (`Options`, `Inspector`, `Torrent Search`,
//!   and `Torrent Picker`) so the entire app shares the exact same fluid feel as the menu bar.

use std::cell::RefCell;
use std::rc::Rc;

use dm_core::{MotionPreset, Spring};
use gpui::{
    AnyElement, DispatchPhase, IntoElement, ScrollDelta, ScrollEvent, ScrollHandle, Styled,
    UniformListScrollHandle, canvas, point, px,
};

/// Single-axis spring tracker for smooth scrolling.
pub struct SmoothTrack {
    pub spring: Spring,
    pub active: bool,
}

impl SmoothTrack {
    fn new(preset: MotionPreset) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            spring: Spring::at(0.0, preset),
            active: false,
        }))
    }

    fn reset(&mut self, base: &ScrollHandle) {
        self.active = false;
        self.spring.snap(0.0);
        base.set_offset(point(px(0.0), px(0.0)));
    }
}

/// Damped-spring pair gliding a tab bar's active indicator pill (`x`, `width`).
pub struct GlidePair {
    pub x: Spring,
    pub w: Spring,
    pub last_idx: Option<usize>,
}

impl GlidePair {
    fn new(x0: f32, w0: f32, preset: MotionPreset) -> Self {
        Self {
            x: Spring::at(x0, preset),
            w: Spring::at(w0, preset),
            last_idx: None,
        }
    }

    pub fn update_target(&mut self, idx: usize, x: f32, w: f32, preset: MotionPreset) -> (f32, f32) {
        if self.last_idx.is_none() || !preset.is_enabled() {
            self.x.snap(x);
            self.w.snap(w);
        } else if self.last_idx != Some(idx) {
            self.x.set_target(x, preset);
            self.w.set_target(w, preset);
        }
        self.last_idx = Some(idx);
        (self.x.pos, self.w.pos)
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.x.step(dt);
        self.w.step(dt);
        !self.settled()
    }

    pub fn settled(&self) -> bool {
        self.x.settled() && self.w.settled()
    }

    pub fn reset(&mut self) {
        self.last_idx = None;
    }
}

/// Tuned spring parameters for scrolling: matches the menu bar's fluid glide without
/// jarring overshoot bounce against list boundaries.
fn scroll_spring_params(preset: MotionPreset) -> (f32, f32) {
    match preset {
        MotionPreset::Snappy => (20.0, 0.94),
        MotionPreset::Bouncy => (18.0, 0.80),
        MotionPreset::Calm => (14.0, 1.0),
        MotionPreset::Off => (0.0, 1.0),
    }
}

fn step_scroll_track(track: &Rc<RefCell<SmoothTrack>>, base: &ScrollHandle, dt: f32) -> bool {
    let mut tr = track.borrow_mut();
    if !tr.active {
        return false;
    }
    let max_y = f32::from(base.max_offset().y).max(0.0);
    tr.spring.target = tr.spring.target.clamp(-max_y, 0.0);
    tr.spring.step(dt);
    let next_y = tr.spring.pos.clamp(-max_y, 0.0);
    let off = base.offset();
    if (next_y - f32::from(off.y)).abs() > 0.05 {
        base.set_offset(point(off.x, px(next_y)));
    }
    if tr.spring.settled() {
        tr.active = false;
        false
    } else {
        true
    }
}

fn make_probe(
    base: ScrollHandle,
    track: Rc<RefCell<SmoothTrack>>,
    preset: MotionPreset,
    enabled: bool,
) -> Option<AnyElement> {
    if !enabled || !preset.is_enabled() {
        return None;
    }
    let (omega, zeta) = scroll_spring_params(preset);
    Some(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let view = window.current_view();
                let base_ev = base.clone();
                let track_ev = track.clone();
                window.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture
                        || ev.modifiers.control
                        || ev.modifiers.alt
                        || !bounds.contains(&ev.position)
                    {
                        return;
                    }
                    let dy = match ev.delta {
                        ScrollDelta::Lines(p) => {
                            if p.y.abs() < p.x.abs() {
                                return;
                            }
                            p.y * 36.0
                        }
                        ScrollDelta::Pixels(p) => {
                            if p.y.abs() < p.x.abs() {
                                return;
                            }
                            f32::from(p.y)
                        }
                    };
                    if dy.abs() < 0.1 {
                        return;
                    }
                    let max_y = f32::from(base_ev.max_offset().y).max(0.0);
                    if max_y <= 0.5 {
                        return;
                    }
                    let cur_y = f32::from(base_ev.offset().y);
                    {
                        let mut tr = track_ev.borrow_mut();
                        if !tr.active {
                            tr.spring = Spring::at(cur_y, preset);
                            tr.spring.omega = omega;
                            tr.spring.zeta = zeta;
                            tr.active = true;
                        }
                        let next_target = (tr.spring.target + dy).clamp(-max_y, 0.0);
                        tr.spring.target = next_target;
                        tr.spring.omega = omega;
                        tr.spring.zeta = zeta;
                    }
                    cx.stop_propagation();
                    cx.notify(view);
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

/// Shared bundle of scroll handles, scroll springs, and tab-pill glide springs kept alive on `SlipstreamWindow`.
#[derive(Clone)]
pub struct MotionUi {
    pub main_list: UniformListScrollHandle,
    pub main_track: Rc<RefCell<SmoothTrack>>,
    pub insp_overview: ScrollHandle,
    pub insp_overview_track: Rc<RefCell<SmoothTrack>>,
    pub insp_files: UniformListScrollHandle,
    pub insp_files_track: Rc<RefCell<SmoothTrack>>,
    pub insp_peers: UniformListScrollHandle,
    pub insp_peers_track: Rc<RefCell<SmoothTrack>>,
    pub insp_trackers: UniformListScrollHandle,
    pub insp_trackers_track: Rc<RefCell<SmoothTrack>>,
    pub options_body: ScrollHandle,
    pub options_body_track: Rc<RefCell<SmoothTrack>>,
    pub torrent_search: UniformListScrollHandle,
    pub torrent_search_track: Rc<RefCell<SmoothTrack>>,
    pub torrent_tree: UniformListScrollHandle,
    pub torrent_tree_track: Rc<RefCell<SmoothTrack>>,

    pub opt_tab: Rc<RefCell<GlidePair>>,
    pub insp_tab: Rc<RefCell<GlidePair>>,
    pub ts_cat: Rc<RefCell<GlidePair>>,
    pub ts_sort: Rc<RefCell<GlidePair>>,
    pub tt_order: Rc<RefCell<GlidePair>>,
}

impl MotionUi {
    pub fn new(preset: MotionPreset) -> Self {
        Self {
            main_list: UniformListScrollHandle::new(),
            main_track: SmoothTrack::new(preset),
            insp_overview: ScrollHandle::new(),
            insp_overview_track: SmoothTrack::new(preset),
            insp_files: UniformListScrollHandle::new(),
            insp_files_track: SmoothTrack::new(preset),
            insp_peers: UniformListScrollHandle::new(),
            insp_peers_track: SmoothTrack::new(preset),
            insp_trackers: UniformListScrollHandle::new(),
            insp_trackers_track: SmoothTrack::new(preset),
            options_body: ScrollHandle::new(),
            options_body_track: SmoothTrack::new(preset),
            torrent_search: UniformListScrollHandle::new(),
            torrent_search_track: SmoothTrack::new(preset),
            torrent_tree: UniformListScrollHandle::new(),
            torrent_tree_track: SmoothTrack::new(preset),

            opt_tab: Rc::new(RefCell::new(GlidePair::new(0.0, 74.0, preset))),
            insp_tab: Rc::new(RefCell::new(GlidePair::new(0.0, 25.0, preset))),
            ts_cat: Rc::new(RefCell::new(GlidePair::new(0.0, 44.0, preset))),
            ts_sort: Rc::new(RefCell::new(GlidePair::new(0.0, 80.0, preset))),
            tt_order: Rc::new(RefCell::new(GlidePair::new(0.0, 122.0, preset))),
        }
    }

    pub fn probe_uniform(
        handle: &UniformListScrollHandle,
        track: &Rc<RefCell<SmoothTrack>>,
        preset: MotionPreset,
        enabled: bool,
    ) -> Option<AnyElement> {
        let base = handle.0.borrow().base_handle.clone();
        make_probe(base, track.clone(), preset, enabled)
    }

    pub fn probe_scroll(
        handle: &ScrollHandle,
        track: &Rc<RefCell<SmoothTrack>>,
        preset: MotionPreset,
        enabled: bool,
    ) -> Option<AnyElement> {
        make_probe(handle.clone(), track.clone(), preset, enabled)
    }

    pub fn reset_options_body(&self) {
        self.options_body_track
            .borrow_mut()
            .reset(&self.options_body);
    }

    pub fn reset_modal_tabs(&self) {
        self.opt_tab.borrow_mut().reset();
        self.tt_order.borrow_mut().reset();
        self.ts_cat.borrow_mut().reset();
        self.ts_sort.borrow_mut().reset();
        self.reset_options_body();
    }

    pub fn reset_torrent_search_scroll(&self) {
        let base = self.torrent_search.0.borrow().base_handle.clone();
        self.torrent_search_track.borrow_mut().reset(&base);
    }

    pub fn reset_main_list_scroll(&self) {
        let base = self.main_list.0.borrow().base_handle.clone();
        self.main_track.borrow_mut().reset(&base);
    }

    /// Steps every active scroll spring and tab-pill glide spring. Returns `true` if another
    /// animation frame is needed (drops to 0% CPU once all springs settle).
    pub fn step_all(&self, dt: f32) -> bool {
        let mut moving = false;
        let main_base = self.main_list.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.main_track, &main_base, dt);
        moving |= step_scroll_track(&self.insp_overview_track, &self.insp_overview, dt);
        let if_base = self.insp_files.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.insp_files_track, &if_base, dt);
        let ip_base = self.insp_peers.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.insp_peers_track, &ip_base, dt);
        let it_base = self.insp_trackers.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.insp_trackers_track, &it_base, dt);
        moving |= step_scroll_track(&self.options_body_track, &self.options_body, dt);
        let ts_base = self.torrent_search.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.torrent_search_track, &ts_base, dt);
        let tt_base = self.torrent_tree.0.borrow().base_handle.clone();
        moving |= step_scroll_track(&self.torrent_tree_track, &tt_base, dt);

        moving |= self.opt_tab.borrow_mut().step(dt);
        moving |= self.insp_tab.borrow_mut().step(dt);
        moving |= self.ts_cat.borrow_mut().step(dt);
        moving |= self.ts_sort.borrow_mut().step(dt);
        moving |= self.tt_order.borrow_mut().step(dt);
        moving
    }

    /// Checked after rendering tab strips so newly-retargeted tab pills request their first
    /// animation frame immediately instead of waiting for an unrelated redraw.
    pub fn needs_frame(&self) -> bool {
        !self.opt_tab.borrow().settled()
            || !self.insp_tab.borrow().settled()
            || !self.ts_cat.borrow().settled()
            || !self.ts_sort.borrow().settled()
            || !self.tt_order.borrow().settled()
            || self.main_track.borrow().active
            || self.insp_overview_track.borrow().active
            || self.insp_files_track.borrow().active
            || self.insp_peers_track.borrow().active
            || self.insp_trackers_track.borrow().active
            || self.options_body_track.borrow().active
            || self.torrent_search_track.borrow().active
            || self.torrent_tree_track.borrow().active
    }
}
