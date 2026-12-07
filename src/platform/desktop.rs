//! Shared interaction state for the Unix desktop backends. Native objects stay on the UI thread.
use super::AppArgs;
use crate::{
    cache,
    model::{AiUsage, DockSide, remap_selection},
    providers,
    render::{Action, Frame},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

pub struct Desktop {
    pub adjusting: bool,
    pub top_offset: f32,
    pub args: AppArgs,
    pub selected: Option<usize>,
    pub pinned: bool,
    pub monitor: usize,
    pub quit: bool,
    pub dirty: bool,
    pending: Option<usize>,
    hover_since: Instant,
    refreshed: Instant,
    busy: Arc<AtomicBool>,
    tx: mpsc::Sender<Vec<AiUsage>>,
    rx: Receiver<Vec<AiUsage>>,
}
impl Desktop {
    pub fn new(args: AppArgs, monitors: usize) -> Self {
        let selected = args.open.and_then(|s| {
            args.state
                .visible(&args.services)
                .iter()
                .position(|u| u.service == s)
        });
        let selected = selected.filter(|_| !args.adjust);
        let monitor = args
            .state
            .monitor_index
            .filter(|i| *i < monitors)
            .unwrap_or(monitors.saturating_sub(1));
        let (tx, rx) = mpsc::channel();
        let app = Self {
            adjusting: args.adjust,
            top_offset: args.state.top_offset.unwrap_or(super::DEFAULT_TOP_OFFSET),
            args,
            selected,
            pinned: selected.is_some(),
            monitor,
            quit: false,
            dirty: true,
            pending: selected,
            hover_since: Instant::now(),
            refreshed: Instant::now(),
            busy: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
        };
        app.refresh();
        app
    }
    pub fn save(&mut self) {
        self.args.state.top_offset = Some(self.top_offset);
        if let Err(e) = self.args.state.save(&cache::path()) {
            eprintln!("Cache: {e}");
        }
    }
    pub fn toggle_adjusting(&mut self) {
        self.adjusting = !self.adjusting;
        self.selected = None;
        self.pending = None;
        self.pinned = false;
        self.hover_since = Instant::now();
        self.dirty = true;
        self.save();
    }
    pub fn set_top_offset(&mut self, offset: f32, work_h: f32, window_h: f32) {
        self.top_offset = super::clamp_top_offset(offset, work_h, window_h);
        self.args.state.top_offset = Some(self.top_offset);
        self.dirty = true;
    }
    pub fn refresh(&self) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let services = self.args.services.clone();
        let tx = self.tx.clone();
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            let updates =
                std::panic::catch_unwind(|| services.into_iter().map(providers::fetch).collect())
                    .unwrap_or_default();
            let _ = tx.send(updates);
            busy.store(false, Ordering::Release);
        });
    }
    pub fn tick(&mut self, hit: Option<Action>) {
        let old = self.args.state.visible(&self.args.services);
        while let Ok(updates) = self.rx.try_recv() {
            self.args.state.merge(updates);
            self.save();
            self.dirty = true;
        }
        if self.refreshed.elapsed() >= Duration::from_secs(30) {
            self.args.state.merge(Vec::new());
            self.refresh();
            self.refreshed = Instant::now();
            self.dirty = true;
        }
        let new = self.args.state.visible(&self.args.services);
        let changed = old
            .iter()
            .map(|u| u.service)
            .ne(new.iter().map(|u| u.service));
        if changed {
            self.selected = remap_selection(&old, &new, self.selected);
            self.pending = remap_selection(&old, &new, self.pending);
            self.pinned &= self.selected.is_some();
            self.hover_since = Instant::now();
            return; // The caller's hit belongs to the previous frame.
        }
        if !self.pinned && !self.adjusting {
            let next = match hit {
                Some(Action::Ring(i)) => Some(i),
                Some(_) => self.selected,
                None => None,
            };
            if next != self.pending {
                self.pending = next;
                self.hover_since = Instant::now();
            }
            if self.hover_since.elapsed() >= Duration::from_millis(220) && self.selected != next {
                self.selected = next;
                self.dirty = true;
            }
        }
    }
    pub fn action(&mut self, action: Action, monitors: usize) {
        match action {
            Action::Adjust => self.toggle_adjusting(),
            Action::Ring(i) => {
                self.pinned = !(self.selected == Some(i) && self.pinned);
                self.selected = Some(i);
            }
            Action::Pin => self.pinned = !self.pinned,
            Action::Refresh => self.refresh(),
            Action::Side => {
                self.args.state.side = match self.args.state.side {
                    DockSide::Left => DockSide::Right,
                    DockSide::Right => DockSide::Left,
                }
            }
            Action::Monitor => {
                self.monitor = (self.monitor + 1) % monitors;
                self.args.state.monitor_index = Some(self.monitor);
            }
            Action::Quit => self.quit = true,
            Action::Card => return,
        }
        self.save();
        self.dirty = true;
    }
    pub fn frame(&self, scale: f32, notch_shift_y: f32) -> Frame {
        self.args.renderer.render(
            &self.args.state.visible(&self.args.services),
            self.args.state.side,
            self.selected,
            self.pinned,
            scale,
            self.adjusting,
            notch_shift_y,
        )
    }
}
pub fn hit(frame: &Frame, x: f32, y: f32) -> Option<Action> {
    frame
        .hits
        .iter()
        .rev()
        .find(|h| h.contains(x, y))
        .map(|h| h.action)
}

/// Alpha scanlines give native input regions the exact visible silhouette, including the notch lip.
#[cfg(any(target_os = "linux", test))]
pub fn input_runs(frame: &Frame) -> Vec<(i16, i16, u16)> {
    let width = frame.pixmap.width() as usize;
    let mut runs = Vec::new();
    for (y, row) in frame.pixmap.data().chunks_exact(width * 4).enumerate() {
        let mut start = None;
        for x in 0..=width {
            let opaque = x < width && row[x * 4 + 3] != 0;
            match (start, opaque) {
                (None, true) => start = Some(x),
                (Some(s), false) => {
                    runs.push((s as i16, y as i16, (x - s) as u16));
                    start = None;
                }
                _ => {}
            }
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::State, model::AiService, render::Renderer};

    #[test]
    fn input_region_matches_alpha_including_transparent_holes() {
        let mut pixmap = tiny_skia::Pixmap::new(5, 2).unwrap();
        for (x, y) in [(0, 0), (1, 0), (3, 0), (4, 1)] {
            pixmap.data_mut()[(y * 5 + x) * 4 + 3] = 255;
        }
        let frame = Frame {
            pixmap,
            hits: Vec::new(),
        };
        assert_eq!(input_runs(&frame), vec![(0, 0, 2), (3, 0, 1), (4, 1, 1)]);
    }

    #[test]
    fn hover_debounce_preserves_card_and_pin() {
        let Ok(renderer) = Renderer::new() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        // Construct without launching a fetch or writing the real user's cache.
        let mut app = Desktop {
            args: AppArgs {
                state: State::default(),
                services: vec![AiService::Codex],
                renderer,
                open: None,
                adjust: false,
            },
            adjusting: false,
            top_offset: super::super::DEFAULT_TOP_OFFSET,
            selected: None,
            pinned: false,
            monitor: 0,
            quit: false,
            dirty: false,
            pending: None,
            hover_since: Instant::now(),
            refreshed: Instant::now(),
            busy: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
        };
        app.tick(Some(Action::Ring(0)));
        assert_eq!(app.selected, None);
        app.hover_since = Instant::now() - Duration::from_millis(221);
        app.tick(Some(Action::Ring(0)));
        assert_eq!(app.selected, Some(0));
        app.tick(Some(Action::Card));
        assert_eq!(app.selected, Some(0));
        app.pinned = true;
        app.tick(None);
        assert_eq!(app.selected, Some(0));
        app.pinned = false;
        app.tick(None);
        app.hover_since = Instant::now() - Duration::from_millis(221);
        app.tick(None);
        assert_eq!(app.selected, None);
        app.adjusting = true;
        app.hover_since = Instant::now() - Duration::from_millis(221);
        app.tick(Some(Action::Ring(0)));
        assert_eq!(app.selected, None);
        assert_eq!(app.pending, None);
    }
}
