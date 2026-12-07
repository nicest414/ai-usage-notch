use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiService {
    Gemini,
    Codex,
    Claude,
}
impl AiService {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gemini => "Gemini",
            Self::Codex => "Codex",
            Self::Claude => "Claude",
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockSide {
    Left,
    #[default]
    Right,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageLimit {
    pub label: String,
    pub percent: u8,
    pub reset: String,
    pub detail_text: String,
    #[serde(default)]
    pub resets_at: Option<i64>,
}
impl UsageLimit {
    pub fn new(
        percent: u8,
        timestamp: Option<i64>,
        weekly: bool,
        full: bool,
        now: DateTime<Utc>,
    ) -> Self {
        let expired = timestamp.is_some_and(|t| t <= now.timestamp());
        let percent = if full || expired {
            100
        } else {
            percent.min(100)
        };
        let reset = if full {
            "Full".into()
        } else if expired {
            "Reset".into()
        } else if let Some(t) = timestamp.and_then(|t| DateTime::from_timestamp(t, 0)) {
            let minutes = (t - now).num_minutes();
            if weekly && minutes >= 24 * 60 {
                let days = minutes / (24 * 60);
                let hours = (minutes % (24 * 60)) / 60;
                if hours > 0 {
                    format!("Resets in {days} d {hours} hr")
                } else {
                    format!("Resets in {days} d")
                }
            } else if minutes < 1 {
                "Resets in <1 min".into()
            } else if minutes < 60 {
                format!("Resets in {minutes} min")
            } else {
                format!("Resets in {} hr {} min", minutes / 60, minutes % 60)
            }
        } else {
            "Unavailable".into()
        };
        Self {
            label: if weekly {
                "Weekly limit"
            } else {
                "Current session"
            }
            .into(),
            percent,
            reset,
            detail_text: format!("{percent}% Left"),
            resets_at: timestamp,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiUsage {
    pub service: AiService,
    pub name: String,
    pub current: UsageLimit,
    pub secondary: UsageLimit,
    pub has_data: bool,
}
impl AiUsage {
    pub fn unavailable(service: AiService) -> Self {
        let mut current = UsageLimit::new(0, None, false, false, Utc::now());
        current.detail_text = "--".into();
        if service == AiService::Claude {
            current.reset = "No quota API".into();
        }
        let mut secondary = current.clone();
        secondary.label = "Weekly limit".into();
        Self {
            service,
            name: service.name().into(),
            current,
            secondary,
            has_data: false,
        }
    }
    pub fn refresh_time(&mut self, now: DateTime<Utc>) {
        if !self.has_data {
            return;
        }
        for (weekly, value) in [(false, &mut self.current), (true, &mut self.secondary)] {
            if value.resets_at.is_some() {
                *value = UsageLimit::new(value.percent, value.resets_at, weekly, false, now);
            }
        }
    }
}
/// Keep an interactive placeholder until at least one service has quota data.
pub fn visible_usages(usages: &[AiUsage]) -> Vec<AiUsage> {
    let available: Vec<_> = usages.iter().filter(|u| u.has_data).cloned().collect();
    if available.is_empty() {
        usages.first().cloned().into_iter().collect()
    } else {
        available
    }
}

pub fn remap_selection(old: &[AiUsage], new: &[AiUsage], index: Option<usize>) -> Option<usize> {
    let service = old.get(index?)?.service;
    new.iter().position(|u| u.service == service)
}

pub fn remaining_color(percent: u8) -> [u8; 3] {
    match percent {
        60..=255 => [0x1c, 0xd7, 0x60],
        31..=59 => [0xf2, 0xd6, 0],
        _ => [0xff, 0x55, 0x1a],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visibility_filters_unavailable_services_and_preserves_order() {
        let mut gemini = AiUsage::unavailable(AiService::Gemini);
        gemini.has_data = true;
        let mut codex = AiUsage::unavailable(AiService::Codex);
        codex.has_data = true;
        let usages = vec![AiUsage::unavailable(AiService::Claude), gemini, codex];
        let visible = visible_usages(&usages);
        assert_eq!(
            visible.iter().map(|u| u.service).collect::<Vec<_>>(),
            vec![AiService::Gemini, AiService::Codex]
        );
        assert!(visible.iter().all(|u| u.has_data));
        assert_eq!(remap_selection(&usages, &visible, Some(2)), Some(1));
        assert_eq!(remap_selection(&usages, &visible, Some(0)), None);
        assert_eq!(remap_selection(&usages, &visible, Some(99)), None);
    }
    #[test]
    fn visibility_keeps_only_first_placeholder_when_all_unavailable() {
        let usages = vec![
            AiUsage::unavailable(AiService::Gemini),
            AiUsage::unavailable(AiService::Codex),
            AiUsage::unavailable(AiService::Claude),
        ];
        let visible = visible_usages(&usages);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].service, AiService::Gemini);
        assert!(!visible[0].has_data);
        assert!(visible_usages(&[]).is_empty());
    }
    #[test]
    fn colors() {
        for p in [0, 30] {
            assert_eq!(remaining_color(p), [255, 85, 26]);
        }
        for p in [31, 59] {
            assert_eq!(remaining_color(p), [242, 214, 0]);
        }
        for p in [60, 100] {
            assert_eq!(remaining_color(p), [28, 215, 96]);
        }
    }
    #[test]
    fn weekly_reset_formats() {
        let now = DateTime::from_timestamp(1800000000, 0).unwrap();
        for (seconds, expected) in [
            (-1, "Reset"),
            (0, "Reset"),
            (30, "Resets in <1 min"),
            (60, "Resets in 1 min"),
            (3599, "Resets in 59 min"),
            (3600, "Resets in 1 hr 0 min"),
            (3660, "Resets in 1 hr 1 min"),
            (86399, "Resets in 23 hr 59 min"),
            (86400, "Resets in 1 d"),
            (2 * 86400 + 3599, "Resets in 2 d"),
            (5 * 86400 + 21 * 3600 + 3599, "Resets in 5 d 21 hr"),
        ] {
            let limit = UsageLimit::new(10, Some(now.timestamp() + seconds), true, false, now);
            assert_eq!(limit.reset, expected, "remaining seconds: {seconds}");
        }
    }
    #[test]
    fn reset_formats() {
        let now = DateTime::from_timestamp(1800000000, 0).unwrap();
        assert_eq!(
            UsageLimit::new(10, Some(now.timestamp() - 1), false, false, now).percent,
            100
        );
        assert_eq!(UsageLimit::new(10, None, false, true, now).reset, "Full");
        assert_eq!(
            UsageLimit::new(10, Some(now.timestamp() + 30), false, false, now).reset,
            "Resets in <1 min"
        );
        assert_eq!(
            UsageLimit::new(10, Some(now.timestamp() + 3660), false, false, now).reset,
            "Resets in 1 hr 1 min"
        );
    }
}
