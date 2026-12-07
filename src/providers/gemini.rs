use crate::model::{AiService, AiUsage, UsageLimit};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn parse(input: &str, now: DateTime<Utc>) -> Result<AiUsage, String> {
    let value: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let groups = value
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
        .ok_or("Missing command.data.groups")?;
    // Walk quota entries without relying on the collection's container key.
    fn entries(value: &Value, output: &mut Vec<Value>) {
        match value {
            Value::Object(map) => {
                if map.contains_key("remaining_fraction") {
                    output.push(value.clone());
                } else {
                    for child in map.values() {
                        entries(child, output);
                    }
                }
            }
            Value::Array(values) => {
                for child in values {
                    entries(child, output);
                }
            }
            _ => {}
        }
    }
    let mut candidates = Vec::new();
    for group in groups {
        let mut limits = Vec::new();
        entries(group, &mut limits);
        let is_gemini = ["name", "label", "id"].iter().any(|k| {
            group[*k]
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().contains("gemini"))
        });
        if is_gemini || limits.iter().any(|l| identity(l).contains("gemini-")) {
            candidates.extend(limits);
        }
    }
    let current = candidates
        .iter()
        .find(|l| {
            let id = identity(l);
            id.contains("5h") || id.contains("session")
        })
        .ok_or("Missing gemini-5h")?;
    let weekly = candidates
        .iter()
        .find(|l| {
            let id = identity(l);
            id.contains("weekly") || id.contains("week")
        })
        .ok_or("Missing gemini-weekly")?;
    Ok(AiUsage {
        service: AiService::Gemini,
        name: "Gemini".into(),
        current: limit(current, false, now)?,
        secondary: limit(weekly, true, now)?,
        has_data: true,
    })
}
fn identity(v: &Value) -> String {
    ["id", "name", "label", "key", "quota_id"]
        .iter()
        .filter_map(|k| v[*k].as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}
fn limit(v: &Value, weekly: bool, now: DateTime<Utc>) -> Result<UsageLimit, String> {
    let fraction = v["remaining_fraction"]
        .as_f64()
        .filter(|x| x.is_finite())
        .ok_or("Invalid remaining_fraction")?;
    let reset = v["reset_time"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp());
    if reset.is_none() && fraction < 1.0 {
        return Err("Invalid reset_time".into());
    }
    let full = fraction >= 1.0 || reset.is_some_and(|t| t <= 86400 * 366);
    let mut value = UsageLimit::new(
        (fraction * 100.0).round().clamp(0.0, 100.0) as u8,
        reset,
        weekly,
        full,
        now,
    );
    if full {
        value.resets_at = None;
    }
    Ok(value)
}
pub fn fetch() -> Result<AiUsage, String> {
    let path = super::agy_path().ok_or("agy not found")?;
    // A file avoids pipe deadlocks when the CLI spawns a server inheriting stdout.
    // The guard removes temporary quota output on every return path.
    struct Capture(PathBuf);
    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let capture =
        Capture(std::env::temp_dir().join(format!("ai-notch-{}-{stamp}.json", std::process::id())));
    let mut output = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&capture.0)
        .map_err(|e| e.to_string())?;
    let mut command = Command::new(path);
    command
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                thread::sleep(Duration::from_millis(50))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("agy timeout or wait error: {other:?}"));
            }
        }
    };
    if !status?.success() {
        return Err("agy usage failed".into());
    }
    if output.metadata().map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024 {
        return Err("agy output exceeds 4 MiB".into());
    }
    output.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    parse(
        std::str::from_utf8(&bytes).map_err(|e| e.to_string())?,
        Utc::now(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(a: f64, b: f64, reset: &str) -> String {
        serde_json::json!({"command":{"data":{"groups":[{"name":"Gemini Models","quotas":[{"id":"gemini-5h","remaining_fraction":a,"reset_time":reset},{"id":"gemini-weekly","remaining_fraction":b,"reset_time":reset}]}]}}}).to_string()
    }
    #[test]
    fn conversion_and_resets() {
        let now = DateTime::from_timestamp(1800000000, 0).unwrap();
        let future = (now + chrono::Duration::hours(2)).to_rfc3339();
        let u = parse(&fixture(0.756, 0.214, &future), now).unwrap();
        assert_eq!(u.current.percent, 76);
        assert_eq!(u.secondary.percent, 21);
        assert_eq!(u.current.reset, "Resets in 2 hr 0 min");
        assert_eq!(u.secondary.reset, "Resets in 2 hr 0 min");
        let future = (now + chrono::Duration::hours(141)).to_rfc3339();
        let u = parse(&fixture(0.756, 0.214, &future), now).unwrap();
        assert_eq!(u.secondary.reset, "Resets in 5 d 21 hr");
        let u = parse(&fixture(0.1, 1.0, "1970-01-01T00:00:00Z"), now).unwrap();
        assert_eq!(u.current.percent, 100);
        assert_eq!(u.current.reset, "Full");
        let u = parse(&fixture(0.1, 0.5, "2020-01-01T00:00:00Z"), now).unwrap();
        assert_eq!(u.current.percent, 100);
        assert_eq!(u.current.reset, "Reset");
        assert_eq!(u.secondary.reset, "Reset");
    }
    #[test]
    fn errors() {
        for s in ["bad", "{}", r#"{"command":{"data":{"groups":[]}}}"#] {
            assert!(parse(s, Utc::now()).is_err());
        }
        assert!(parse(&fixture(0.2, 0.3, "bad"), Utc::now()).is_err());
    }
}
