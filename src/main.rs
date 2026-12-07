#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod cache;
mod model;
mod platform;
mod providers;
mod render;
use model::{AiService, DockSide};

#[derive(Default)]
struct Options {
    adjust: bool,
    open: Option<AiService>,
    side: Option<DockSide>,
    monitor: Option<usize>,
    screenshot: Option<std::path::PathBuf>,
}
impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut o = Self::default();
        for arg in args {
            if arg == "--adjust" {
                o.adjust = true;
            } else if let Some(v) = arg.strip_prefix("--open=") {
                o.open = Some(match v {
                    "gemini" => AiService::Gemini,
                    "codex" => AiService::Codex,
                    "claude" => AiService::Claude,
                    _ => return Err(format!("Invalid service: {v}")),
                });
            } else if let Some(v) = arg.strip_prefix("--side=") {
                o.side = Some(match v {
                    "left" => DockSide::Left,
                    "right" => DockSide::Right,
                    _ => return Err(format!("Invalid side: {v}")),
                });
            } else if let Some(v) = arg.strip_prefix("--monitor=") {
                o.monitor = Some(
                    v.parse()
                        .map_err(|_| "--monitor expects a zero-based index")?,
                );
            } else if let Some(v) = arg.strip_prefix("--screenshot=") {
                if v.is_empty() {
                    return Err("Empty screenshot path".into());
                }
                o.screenshot = Some(v.into());
            } else {
                return Err(format!("Unknown argument: {arg}"));
            }
        }
        Ok(o)
    }
}
fn run() -> Result<(), String> {
    let options = Options::parse(std::env::args().skip(1))?;
    #[cfg(windows)]
    platform::windows::enable_dpi();
    let mut state = cache::State::load(&cache::path());
    if let Some(side) = options.side {
        state.side = side;
    }
    if let Some(monitor) = options.monitor {
        state.monitor_index = Some(monitor);
    }
    let services = providers::detect_services();
    let renderer = render::Renderer::new()?;
    if let Some(path) = options.screenshot {
        state.merge(services.iter().copied().map(providers::fetch).collect());
        let usages = state.visible(&services);
        let selected = options
            .open
            .and_then(|s| usages.iter().position(|u| u.service == s));
        #[cfg(not(windows))]
        let scale = 1.0;
        #[cfg(windows)]
        let scale = {
            let monitors = platform::windows::monitors();
            monitors
                .get(platform::windows::selected_monitor(&state, &monitors))
                .map_or(1.0, |m| m.dpi as f32 / 96.0)
        };
        renderer
            .render(
                &usages,
                state.side,
                selected,
                selected.is_some(),
                scale,
                options.adjust,
            )
            .pixmap
            .save_png(path)
            .map_err(|e| e.to_string())?;
        if let Err(e) = state.save(&cache::path()) {
            eprintln!("Cache: {e}");
        }
        return Ok(());
    }
    platform::run(platform::AppArgs {
        state,
        services,
        renderer,
        open: options.open,
        adjust: options.adjust,
    })
}
fn main() {
    if let Err(error) = run() {
        eprintln!("AI Usage Notch: {error}");
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            let text: Vec<u16> = error.encode_utf16().chain(Some(0)).collect();
            let title: Vec<u16> = "AI Usage Notch".encode_utf16().chain(Some(0)).collect();
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_flag_is_optional_and_composes_with_open() {
        assert!(!Options::parse(std::iter::empty()).unwrap().adjust);
        let options =
            Options::parse(["--adjust", "--open=codex"].into_iter().map(str::to_owned)).unwrap();
        assert!(options.adjust);
        assert_eq!(options.open, Some(AiService::Codex));
    }
}
