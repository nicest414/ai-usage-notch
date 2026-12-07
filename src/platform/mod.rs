use crate::{cache::State, model::AiService, render::Renderer};

pub const DEFAULT_TOP_OFFSET: f32 = 140.0;

/// All arguments are logical pixels, relative to the top of the work area.
/// Allow 24 pixels of top overhang and 34 pixels for the bottom lip and corners.
pub fn clamp_top_offset(offset: f32, work_logical_h: f32, window_logical_h: f32) -> f32 {
    let min = -24.0;
    let max = (work_logical_h - window_logical_h + 34.0).max(min);
    let max = if max.is_finite() { max } else { min };
    let offset = if offset.is_nan() {
        DEFAULT_TOP_OFFSET
    } else {
        offset
    };
    offset.clamp(min, max)
}

#[derive(Debug, Clone, Copy)]
pub struct DockPlacement {
    /// Window Y relative to the work area, clamped inside its vertical bounds.
    pub window_top: f32,
    /// Notch and ring translation within the clipped canvas.
    pub notch_shift_y: f32,
}

pub fn resolve_dock_placement(
    offset: f32,
    work_logical_h: f32,
    window_logical_h: f32,
) -> DockPlacement {
    let clamped = clamp_top_offset(offset, work_logical_h, window_logical_h);
    let win_max = (work_logical_h - window_logical_h).max(0.0);
    let window_top = clamped.clamp(0.0, win_max);
    DockPlacement {
        window_top,
        notch_shift_y: clamped - window_top,
    }
}

#[cfg(any(unix, test))]
#[cfg_attr(test, allow(dead_code))]
mod desktop;
#[cfg(target_os = "linux")]
mod linux_x11;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
pub mod windows;

pub struct AppArgs {
    pub state: State,
    pub services: Vec<AiService>,
    pub renderer: Renderer,
    pub open: Option<AiService>,
    pub adjust: bool,
}

pub fn run(args: AppArgs) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::run(
            args.state,
            args.services,
            args.renderer,
            args.open,
            args.adjust,
        )
    }
    #[cfg(target_os = "linux")]
    {
        linux_x11::run(args)
    }
    #[cfg(target_os = "macos")]
    {
        macos::run(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_placement_keeps_window_inside_work_area() {
        for (offset, window_top, notch_shift_y) in [
            (140.0, 140.0, 0.0),
            (-100.0, 0.0, -24.0),
            (-24.0, 0.0, -24.0),
            (-10.0, 0.0, -10.0),
            (872.0, 872.0, 0.0),
            (890.0, 872.0, 18.0),
            (906.0, 872.0, 34.0),
            (1000.0, 872.0, 34.0),
        ] {
            let placement = resolve_dock_placement(offset, 1080.0, 208.0);
            assert_eq!(placement.window_top, window_top);
            assert_eq!(placement.notch_shift_y, notch_shift_y);
        }
        for work_h in [100.0, 180.0, 208.0] {
            let placement = resolve_dock_placement(1000.0, work_h, 208.0);
            assert_eq!(placement.window_top, 0.0);
            assert_eq!(
                placement.notch_shift_y,
                clamp_top_offset(1000.0, work_h, 208.0)
            );
        }
    }

    #[test]
    fn position_allows_top_and_bottom_overhang() {
        assert_eq!(clamp_top_offset(-30.0, 1080.0, 208.0), -24.0);
        assert_eq!(clamp_top_offset(-24.0, 1080.0, 208.0), -24.0);
        assert_eq!(clamp_top_offset(-10.0, 1080.0, 208.0), -10.0);
        assert_eq!(clamp_top_offset(906.0, 1080.0, 208.0), 906.0);
        assert_eq!(clamp_top_offset(1000.0, 1080.0, 208.0), 906.0);
        assert_eq!(clamp_top_offset(140.0, 1080.0, 208.0), 140.0);
        assert_eq!(clamp_top_offset(f32::INFINITY, 1080.0, 208.0), 906.0);
        assert_eq!(clamp_top_offset(f32::NEG_INFINITY, 1080.0, 208.0), -24.0);
    }

    #[test]
    fn position_clamps_when_window_exceeds_work_area() {
        assert_eq!(clamp_top_offset(140.0, 180.0, 208.0), 6.0);
        assert_eq!(clamp_top_offset(140.0, 150.0, 208.0), -24.0);
        assert_eq!(clamp_top_offset(140.0, 100.0, 208.0), -24.0);
    }

    #[test]
    fn nan_position_clamps_default_offset() {
        assert_eq!(clamp_top_offset(f32::NAN, 1080.0, 208.0), 140.0);
        assert_eq!(clamp_top_offset(f32::NAN, 180.0, 208.0), 6.0);
        assert_eq!(clamp_top_offset(f32::NAN, 100.0, 208.0), -24.0);
    }
}
