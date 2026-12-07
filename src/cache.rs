use crate::model::{AiService, AiUsage, DockSide, visible_usages};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub monitor_index: Option<usize>,
    #[serde(default)]
    pub top_offset: Option<f32>,
    pub side: DockSide,
    pub usage: Vec<AiUsage>,
}
impl State {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .map(|mut s| {
                s.usage.retain(|u| {
                    u.has_data && u.current.percent <= 100 && u.secondary.percent <= 100
                });
                for u in &mut s.usage {
                    u.refresh_time(chrono::Utc::now());
                }
                s
            })
            .unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(self)?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, bytes)?;
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            };
            let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
            let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            if unsafe {
                MoveFileExW(
                    from.as_ptr(),
                    to.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(windows))]
        fs::rename(temp, path)?;
        Ok(())
    }
    pub fn merge(&mut self, updates: Vec<AiUsage>) {
        for usage in updates.into_iter().filter(|u| u.has_data) {
            if let Some(old) = self.usage.iter_mut().find(|u| u.service == usage.service) {
                *old = usage;
            } else {
                self.usage.push(usage);
            }
        }
        for u in &mut self.usage {
            u.refresh_time(chrono::Utc::now());
        }
    }
    pub fn visible(&self, services: &[AiService]) -> Vec<AiUsage> {
        let usages: Vec<_> = services
            .iter()
            .map(|s| {
                self.usage
                    .iter()
                    .find(|u| u.service == *s)
                    .cloned()
                    .unwrap_or_else(|| AiUsage::unavailable(*s))
            })
            .collect();
        visible_usages(&usages)
    }
}
pub fn path() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "macos")]
    let base = crate::providers::home().join("Library/Application Support");
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::providers::home().join(".local/state"));
    base.join("ai_usage_notch/state_rs.json")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_retention() {
        let path = std::env::temp_dir().join(format!("notch-cache-{}.json", std::process::id()));
        let mut state = State {
            monitor_index: Some(2),
            top_offset: Some(275.5),
            side: DockSide::Left,
            ..State::default()
        };
        let mut u = AiUsage::unavailable(AiService::Codex);
        u.has_data = true;
        u.current.percent = 76;
        state.merge(vec![u]);
        state.save(&path).unwrap();
        state.save(&path).unwrap();
        let mut loaded = State::load(&path);
        loaded.merge(vec![AiUsage::unavailable(AiService::Codex)]);
        assert_eq!(loaded.usage[0].current.percent, 76);
        assert_eq!(loaded.side, DockSide::Left);
        assert_eq!(loaded.monitor_index, Some(2));
        assert_eq!(loaded.top_offset, Some(275.5));
        let visible = loaded.visible(&[AiService::Gemini, AiService::Codex, AiService::Claude]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].service, AiService::Codex);
        assert_eq!(visible[0].current.percent, 76);
        assert_eq!(
            State::default()
                .visible(&[AiService::Gemini, AiService::Codex])
                .len(),
            1
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_state_has_default_position() {
        let state: State =
            serde_json::from_str(r#"{"monitor_index":0,"side":"Right","usage":[]}"#).unwrap();
        assert_eq!(state.top_offset, None);
        assert_eq!(
            state
                .top_offset
                .unwrap_or(crate::platform::DEFAULT_TOP_OFFSET),
            140.0
        );
    }
}
