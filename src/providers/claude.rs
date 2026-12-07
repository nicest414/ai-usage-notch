use crate::model::{AiService, AiUsage};
pub fn fetch() -> AiUsage {
    // Claude's local transcripts/settings do not establish an authoritative quota.
    AiUsage::unavailable(AiService::Claude)
}
