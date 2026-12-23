//! Allow a single quoted trailing name as a slot only for a short report.
//! Other eligible requests must repeat as a whole.
use super::{LazyLock, Regex, digest, normalize};

pub(super) struct Candidate {
    pub(super) fingerprint: String,
    pub(super) instructions: String,
    pub(super) value: Option<String>,
}

impl Candidate {
    pub(super) fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let text = normalize(raw);
        if !(16..=300).contains(&text.encode_utf16().count())
            || raw.encode_utf16().count() > 300
            || text.starts_with('/')
            || text == "get updates"
            || text.starts_with("get updates ")
            || raw.chars().any(char::is_control)
            || super::super::private_text(raw)
            || super::super::learning::Style::correction(raw).is_some()
            || raw.contains("{input}")
        {
            return None;
        }
        let (instructions, value) = match slot(raw) {
            Some((instructions, value)) => (instructions, Some(value)),
            None => (raw.to_owned(), None),
        };
        let fingerprint = digest(normalize(&instructions)).ok()?;
        Some(Self {
            fingerprint,
            instructions,
            value,
        })
    }
}

fn slot(raw: &str) -> Option<(String, String)> {
    static REPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:please )?(?:summari[sz]e|review|check|compare|list|report|identify|explain|show|analyse|analyze)\b").unwrap()
    });
    static ACTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:inbox|mailbox|(?:company|work|urgent|unread|my|check|read|triage|process) (?:e-?mails?|mail)|send|submit|post|publish|reply|archive|deploy|delete|remove|write|install|update|edit|change|merge|fix|commit|push|buy|pay|approve|create|run|execute|build|restart|stop|cancel|modify)\b|[;{}]|&&|\|\|").unwrap()
    });
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^([^"'‘’“”]{12,}?)\s+(?:"([^"]+)"|'([^']+)'|“([^”]+)”|‘([^’]+)’)[.?!]?$"#)
            .unwrap()
    });
    static VALUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}][\p{L}\p{N} ._-]{1,59}$").unwrap());
    if raw.encode_utf16().count() > 100 || !REPORT.is_match(raw) || ACTION.is_match(raw) {
        return None;
    }
    let capture = NAME.captures(raw)?;
    let name = capture.iter().skip(2).flatten().next()?.as_str().trim();
    VALUE
        .is_match(name)
        .then(|| (format!("{} {{input}}", capture[1].trim()), normalize(name)))
}

pub(super) fn title(instructions: &str, template: bool) -> String {
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i) (?:for |about |on )?\{input\}$").unwrap());
    let name = if template {
        END.replace(instructions, "")
    } else {
        instructions.into()
    };
    if name.chars().count() <= 44 {
        name.into_owned()
    } else {
        format!("{}…", name.chars().take(43).collect::<String>().trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_read_only_named_argument_is_parameterized() {
        for text in [
            "Review progress for 'Pricing'",
            "review progress for “Mobile”.",
            "Review progress for ‘Québec-2’",
            "Review progress for \"Pricing level 2\"",
        ] {
            let candidate = Candidate::parse(text).unwrap();
            assert_eq!(
                normalize(&candidate.instructions),
                "review progress for {input}"
            );
            assert!(candidate.value.is_some());
        }
        for text in [
            "Review and delete 'Pricing'",
            "Check my inbox for 'Design'",
            "List open decisions for 'A' and 'B'",
            "List open decisions for 'folder/subfolder'",
            "List open decisions for 'Mobile' twice",
            "List open decisions for 'x'",
        ] {
            assert!(Candidate::parse(text).unwrap().value.is_none(), "{text}");
        }
        for text in [
            "short text",
            "Get updates from this team",
            "Show things at https://example.invalid",
            "Summarise acct@example.org",
            "List the new access_token",
            "/some-skill a long argument",
            "Review progress for {input}",
            "List tasks\nthen send them",
        ] {
            assert!(Candidate::parse(text).is_none(), "{text}");
        }
    }
}
