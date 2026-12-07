use crate::model::{AiService, AiUsage, UsageLimit};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub fn parse_line(line: &str, now: DateTime<Utc>) -> Option<AiUsage> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["type"] != "event_msg" || v["payload"]["type"] != "token_count" {
        return None;
    }
    let limits = &v["payload"]["rate_limits"];
    fn limit(v: &Value, weekly: bool, now: DateTime<Utc>) -> Option<UsageLimit> {
        let used = v["used_percent"].as_f64().filter(|v| v.is_finite())?;
        let timestamp = v["resets_at"].as_i64()?;
        DateTime::from_timestamp(timestamp, 0)?;
        Some(UsageLimit::new(
            (100.0 - used).round().clamp(0.0, 100.0) as u8,
            Some(timestamp),
            weekly,
            false,
            now,
        ))
    }
    Some(AiUsage {
        service: AiService::Codex,
        name: "Codex".into(),
        current: limit(&limits["primary"], false, now)?,
        secondary: limit(&limits["secondary"], true, now)?,
        has_data: true,
    })
}
#[cfg(test)]
fn parse_jsonl(input: &str, now: DateTime<Utc>) -> Option<AiUsage> {
    input.lines().rev().find_map(|line| parse_line(line, now))
}

// Read backwards in blocks: even multi-GB transcripts do not get loaded into memory.
pub fn read_latest(path: &Path, now: DateTime<Utc>) -> Option<AiUsage> {
    let mut file = File::open(path).ok()?;
    let mut position = file.metadata().ok()?.len();
    let mut reversed = Vec::new();
    let mut oversized = false;
    while position > 0 {
        let count = position.min(16384) as usize;
        position -= count as u64;
        file.seek(SeekFrom::Start(position)).ok()?;
        let mut block = vec![0; count];
        file.read_exact(&mut block).ok()?;
        for byte in block.into_iter().rev() {
            if byte == b'\n' {
                if !oversized {
                    reversed.reverse();
                    if let Ok(line) = std::str::from_utf8(&reversed) {
                        if let Some(u) = parse_line(line, now) {
                            return Some(u);
                        }
                    }
                }
                reversed.clear();
                oversized = false;
            } else if !oversized {
                reversed.push(byte);
                if reversed.len() > 1024 * 1024 {
                    reversed.clear();
                    oversized = true;
                }
            }
        }
    }
    if oversized {
        return None;
    }
    reversed.reverse();
    parse_line(std::str::from_utf8(&reversed).ok()?, now)
}
fn collect(path: &Path, files: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect(&entry.path(), files);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
                files.push((time, entry.path()));
                files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                files.truncate(15);
            }
        }
    }
}
pub fn fetch() -> Result<AiUsage, String> {
    let mut files = Vec::new();
    collect(&super::home().join(".codex/sessions"), &mut files);
    files
        .iter()
        .find_map(|(_, path)| read_latest(path, Utc::now()))
        .ok_or("No Codex rate limit event".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn event(used: f64, reset: i64) -> String {
        serde_json::json!({"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":used,"resets_at":reset},"secondary":{"used_percent":10.4,"resets_at":reset}}}}).to_string()
    }
    #[test]
    fn tail_and_invalid_lines() {
        let now = DateTime::from_timestamp(1800000000, 0).unwrap();
        let input = format!(
            "{}\n{}\nbroken\n{{}}\n",
            event(80.0, 1800003600),
            event(25.4, 1800007200)
        );
        let u = parse_jsonl(&input, now).unwrap();
        assert_eq!(u.current.percent, 75);
        assert_eq!(u.secondary.percent, 90);
        assert_eq!(u.current.reset, "Resets in 2 hr 0 min");
        assert_eq!(u.secondary.reset, "Resets in 2 hr 0 min");
        let path = std::env::temp_dir().join(format!("notch-jsonl-{}.jsonl", std::process::id()));
        fs::write(&path, format!("{}\n{}\ninvalid", input, "x".repeat(35000))).unwrap();
        assert_eq!(read_latest(&path, now).unwrap().current.percent, 75);
        fs::remove_file(path).unwrap();
        assert!(parse_jsonl("garbage\n{}", now).is_none());
    }
    #[test]
    fn weekly_reset_days() {
        let now = DateTime::from_timestamp(1800000000, 0).unwrap();
        let u = parse_line(&event(25.4, now.timestamp() + 2 * 86400), now).unwrap();
        assert_eq!(u.secondary.reset, "Resets in 2 d");
    }
    #[test]
    fn expired() {
        let u = parse_line(&event(99.0, 10), Utc::now()).unwrap();
        assert_eq!(u.current.percent, 100);
        assert_eq!(u.current.reset, "Reset");
        assert_eq!(u.secondary.reset, "Reset");
    }
}
