use crate::{cache::State, model::AiService, render::Renderer};

pub const DEFAULT_TOP_OFFSET: f32 = 140.0;

/// All arguments are logical pixels, relative to the top of the work area.
pub fn clamp_top_offset(offset: f32, work_logical_h: f32, window_logical_h: f32) -> f32 {
    let max = (work_logical_h - window_logical_h).max(0.0);
    let max = if max.is_finite() { max } else { 0.0 };
    let offset = if offset.is_nan() {
        DEFAULT_TOP_OFFSET
    } else {
        offset
    };
    offset.clamp(0.0, max)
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
    fn position_clamps_to_work_area() {
        assert_eq!(clamp_top_offset(-10.0, 1080.0, 208.0), 0.0);
        assert_eq!(clamp_top_offset(1000.0, 1080.0, 208.0), 872.0);
        assert_eq!(clamp_top_offset(140.0, 180.0, 208.0), 0.0);
        assert_eq!(clamp_top_offset(140.0, 1080.0, 208.0), 140.0);
        assert_eq!(clamp_top_offset(f32::NAN, 1080.0, 208.0), 140.0);
        assert_eq!(clamp_top_offset(f32::INFINITY, 1080.0, 208.0), 872.0);
        assert_eq!(clamp_top_offset(f32::NEG_INFINITY, 1080.0, 208.0), 0.0);
    }
}
