//! Hermes records first-run consent when the TUI is already open. Compare
//! the rest of the configuration in memory, then pin the actual file stamps
//! on exit. No configuration text or digest is written to a transcript.
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
};

pub(super) fn revision(home: &Path) -> Option<[u8; 32]> {
    let file = match File::open(home.join("config.yaml")) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Some(fingerprint("")),
        Err(_) => return None,
    };
    const LIMIT: u64 = 512 * 1024;
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text).ok()?;
    (text.len() <= LIMIT as usize).then(|| fingerprint(&text))
}

// Only ignore the complete consent block written by Hermes. Keep the
// container when it has other children. Partial, nested or repeated blocks
// are ambiguous, so they participate in the profile revision as usual.
fn consent(text: &str) -> Option<std::ops::Range<usize>> {
    let mut lines = text.lines().enumerate().peekable();
    let (parent, _) = lines.find(|(_, line)| *line == "telemetry:")?;
    let mut skip = None;
    while let Some((at, line)) = lines.next() {
        if line == "telemetry:" {
            return None;
        }
        if !line.starts_with(' ') {
            if lines.any(|(_, line)| line == "telemetry:") {
                return None;
            }
            break;
        }
        if line != "  shared_metrics:" {
            continue;
        }
        if skip.is_some() {
            return None;
        }
        let mut fields = 0;
        for _ in 0..3 {
            let (_, field) = lines.next()?;
            fields |= match field {
                "    enabled: true" | "    enabled: false" => 1,
                "    send: true" | "    send: false" => 2,
                _ if field
                    .strip_prefix("    offer_version: ")
                    .is_some_and(|s| s.parse::<u32>().is_ok()) =>
                {
                    4
                }
                _ => return None,
            };
        }
        let next = lines.peek().map(|(_, line)| *line).unwrap_or_default();
        if fields != 7 || next.starts_with("   ") || next.starts_with('\t') {
            return None;
        }
        let only_child = at == parent + 1 && !next.starts_with(' ');
        let start = if only_child { parent } else { at };
        skip = Some(start..at + 4);
    }
    skip
}

fn fingerprint(text: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    let skip = consent(text).unwrap_or(0..0);
    for (at, line) in text.lines().enumerate() {
        if !skip.contains(&at) {
            hash.update(line.as_bytes());
            hash.update(b"\n");
        }
    }
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recognized_hermes_consent_fields_can_change() {
        let config = "model:\n  provider: custom\ntelemetry:\n  enabled: false\n";
        let after = format!(
            "{config}  shared_metrics:\n    enabled: false\n    send: false\n    offer_version: 2\n"
        );
        assert_eq!(fingerprint(config), fingerprint(&after));
        for changed in [
            after.replace("custom", "other"),
            after.replace("telemetry:", "credentials:"),
            after.replace("send: false", "api_key: changed"),
            after.replace("send: false", "send: false # changed"),
            after.replace("offer_version: 2", "provider: different"),
            format!("{after}model:\n  provider: other"),
        ] {
            assert_ne!(fingerprint(config), fingerprint(&changed));
        }
    }

    #[test]
    fn first_run_may_add_only_a_complete_standalone_consent_block() {
        let block = "telemetry:\n  shared_metrics:\n    enabled: true\n    send: false\n    offer_version: 2\n";
        assert_eq!(fingerprint(""), fingerprint(block));
        assert_eq!(
            fingerprint("model: basic\n"),
            fingerprint(&format!("{block}model: basic\n"))
        );
        assert_eq!(
            fingerprint("telemetry:\n  other: true\n"),
            fingerprint(&format!("{block}  other: true\n"))
        );
        for changed in [
            "telemetry:\n".to_owned(),
            "telemetry:\n  shared_metrics:\n".to_owned(),
            block.replace("    enabled: true\n", ""),
            block.replace("send: false", "enabled: true"),
            format!("{block}    other: different\n"),
            format!("{block}{block}"),
            format!("{block}{}", block.trim_start_matches("telemetry:\n")),
            format!("{block}  enabled: false\n"),
        ] {
            assert_ne!(fingerprint(""), fingerprint(&changed));
        }
    }
}
