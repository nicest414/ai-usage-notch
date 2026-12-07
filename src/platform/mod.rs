use crate::{cache::State, model::AiService, render::Renderer};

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
}

pub fn run(args: AppArgs) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::run(args.state, args.services, args.renderer, args.open)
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
