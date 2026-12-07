pub mod claude;
pub mod codex;
pub mod gemini;
use crate::model::{AiService, AiUsage};
use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default()
}
pub fn on_path(names: &[&str]) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .flat_map(|p| names.iter().map(move |n| p.join(n)))
            .find(|p| executable(p))
    })
}
fn executable(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return path
            .metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    }
    #[cfg(not(unix))]
    true
}
pub fn agy_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("agy/bin/agy.exe"))
        .into_iter()
        .collect::<Vec<_>>();
    #[cfg(not(windows))]
    let candidates = vec![
        home().join(".local/bin/agy"),
        PathBuf::from("/usr/local/bin/agy"),
        PathBuf::from("/opt/homebrew/bin/agy"),
    ];
    candidates.into_iter().find(|p| executable(p)).or_else(|| {
        #[cfg(windows)]
        let names = &["agy.exe", "agy"][..];
        #[cfg(not(windows))]
        let names = &["agy"][..];
        on_path(names)
    })
}
pub fn detect_services() -> Vec<AiService> {
    #[cfg(windows)]
    let (codex_names, claude_names) = (
        &["codex.exe", "codex.cmd", "codex"][..],
        &["claude.exe", "claude.cmd", "claude"][..],
    );
    #[cfg(not(windows))]
    let (codex_names, claude_names) = (&["codex"][..], &["claude"][..]);
    let mut services = Vec::new();
    if agy_path().is_some() {
        services.push(AiService::Gemini);
    }
    if home().join(".codex/sessions").is_dir() || on_path(codex_names).is_some() {
        services.push(AiService::Codex);
    }
    if home().join(".claude").is_dir() || on_path(claude_names).is_some() {
        services.push(AiService::Claude);
    }
    if services.is_empty() {
        services.extend([AiService::Gemini, AiService::Codex]);
    }
    services
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn cli_requires_executable_permission() {
        let path =
            std::env::temp_dir().join(format!("notch-executable-test-{}", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .unwrap();
        assert!(!executable(&path));
        file.set_permissions(std::fs::Permissions::from_mode(0o700))
            .unwrap();
        assert!(executable(&path));
        drop(file);
        std::fs::remove_file(path).unwrap();
    }
}
pub fn fetch(service: AiService) -> AiUsage {
    let result = match service {
        AiService::Gemini => gemini::fetch(),
        AiService::Codex => codex::fetch(),
        AiService::Claude => return claude::fetch(),
    };
    result.unwrap_or_else(|_| AiUsage::unavailable(service))
}
