//! Shared secret detection for the phone and desktop composer, host checks,
//! and bounded display text. Keep recognizable credentials out of a model
//! request, including enrollment data pasted during VPS setup.
use regex::Regex;
use std::sync::LazyLock;

static FORMATTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i:togle-(?:pair|recovery):v[0-9]+:[A-Za-z0-9_:.+-]+)|-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|$)|\b(?:(?:sk|pk|rk|gh[pousr]|github_pat|glpat|hf|npm|pypi)[-_][A-Za-z0-9_-]{16,}|xox[aboprs][-_][A-Za-z0-9_-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{16,}|whsec_[A-Za-z0-9+/=]{20,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|GOCSPX-[A-Za-z0-9_-]{20,}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})"
).expect("credential formats are constant")
});
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)\b(?:otp|one[- ]time (?:code|password)|(?:login|sign[- ]?in|verification|pairing|device) code)(?: is)?[\s:=#-]+\d{6,10}\b|\b(?:password|passwd|pwd|secret|token|(?:api|access|private|signing)[-_]?key|client[-_]?secret|service[-_]?role[-_]?key|authorization|cookie)"?[ \t]*(?:=|:)|\b(?:bearer|basic)[ \t]+[A-Za-z0-9._~+/=-]{16,}|https://(?:hooks\.slack\.com/services/|(?:discord|discordapp)\.com/api/webhooks/)|\b(?:Account|SharedAccess)Key=|\b[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]*:[^\s/@]+@|\b(?:curl|mysql|mysqldump|mysqladmin|docker)\b[^\r\n]{0,200}?(?:--password|--user|[ \t]-[pu])[ \t=]+"#
).expect("credential labels are constant")
});

pub fn contains_secret(text: &str) -> bool {
    static ASSIGNED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:\b|--)(?:[a-z0-9_-]+[_-])?(?:password|pass|passwd|pwd|secret|(?:access[-_]?|auth[-_]?|refresh[-_]?|id[-_]?)?token|(?:api|access|private|signing)[-_]?key|client[-_]?secret|service[-_]?role[-_]?key|authorization|cookie)"?(?:[ \t]*(?:=|:)|[ \t]+(?:["']|[a-z0-9._~+/=-]{16,}))|--(?:[a-z0-9_-]+[-_])?(?:password|pass|passwd|pwd|secret|token|(?:api|access|private|signing)[-_]?key)\s+\S+"#)
            .expect("credential assignments are constant")
    });
    FORMATTED.is_match(text) || LABEL.is_match(text) || ASSIGNED.is_match(text)
}

pub fn redacted(text: &str, limit: usize) -> String {
    let masked = FORMATTED.replace_all(text, "••••");
    let mut cleaned = String::new();
    for line in masked.lines() {
        if !cleaned.is_empty() {
            cleaned.push('\n');
        }
        if LABEL.is_match(line) {
            cleaned.push_str("••••");
        } else {
            cleaned.push_str(line);
        }
        if cleaned.len() >= limit {
            cleaned.truncate(cleaned.floor_char_boundary(limit));
            break;
        }
    }
    cleaned
}

pub const PRIVATE_PROMPT: &str = "Keep sign-in codes, device invitations and credentials out of Geni. Use Settings or the host CLI for setup.";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enrollment_data_never_belongs_in_chat_or_a_shared_label() {
        for text in [
            "togle-pair:v2:fixture.room:AA1111",
            "set up a VPS with togle-recovery:v1:DEVICE:DEMO",
            "My sign-in code is 123456",
            "verification code: 12345678",
            "OTP 123456",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nEXAMPLE\n-----END OPENSSH PRIVATE KEY-----",
        ] {
            assert!(contains_secret(text), "{text}");
            let displayed = redacted(text, 500);
            assert!(displayed.contains("••••"));
            for secret in ["AA1111", "DEMO", "123456", "EXAMPLE"] {
                assert!(!displayed.contains(secret));
            }
        }
        for text in [
            "Where can I enter my verification code?",
            "Help me set up Togle on my VPS",
            "Open account settings",
            "Look up issue 123456",
            "Schedule a password reset review on weekdays",
        ] {
            assert!(!contains_secret(text), "{text}");
        }
    }
}
