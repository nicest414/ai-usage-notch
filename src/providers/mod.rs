pub mod claude;
pub mod codex;
pub mod gemini;
use crate::model::{AiService, AiUsage};
use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}
pub fn on_path(names: &[&str]) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .flat_map(|p| names.iter().map(move |n| p.join(n)))
            .find(|p| p.is_file())
    })
}
pub fn agy_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("agy/bin/agy.exe"))
        .filter(|p| p.is_file())
        .or_else(|| on_path(&["agy.exe", "agy"]))
}
pub fn detect_services() -> Vec<AiService> {
    let mut services = Vec::new();
    if agy_path().is_some() {
        services.push(AiService::Gemini);
    }
    if home().join(".codex/sessions").is_dir()
        || on_path(&["codex.exe", "codex.cmd", "codex"]).is_some()
    {
        services.push(AiService::Codex);
    }
    if home().join(".claude").is_dir() || on_path(&["claude.exe", "claude.cmd", "claude"]).is_some()
    {
        services.push(AiService::Claude);
    }
    if services.is_empty() {
        services.extend([AiService::Gemini, AiService::Codex]);
    }
    services
}
pub fn fetch(service: AiService) -> AiUsage {
    let result = match service {
        AiService::Gemini => gemini::fetch(),
        AiService::Codex => codex::fetch(),
        AiService::Claude => return claude::fetch(),
    };
    result.unwrap_or_else(|_| AiUsage::unavailable(service))
}
