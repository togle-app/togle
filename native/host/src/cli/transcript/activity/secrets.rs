//! Takes keys, tokens and passwords out of what an agent printed or changed.
//! Only the value goes: the line around it still says what happened. The
//! rules are those of session-text.ts and secret-redaction.ts.
use regex::{Captures, Regex};
use std::{borrow::Cow, sync::LazyLock};

const REMOVED: &str = "[secret removed]";

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the credential formats are constant")
}

/// A value that its own format gives away.
static FORMATS: LazyLock<Regex> = LazyLock::new(|| {
    rule(concat!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
        r"|(?-u:\b)(?:(?:sk|pk|rk)[-_][A-Za-z0-9_-]{16,}",
        r"|(?:gh[pousr]|github_pat|glpat|hf|npm|pypi)[-_][A-Za-z0-9_-]{16,}",
        r"|xox[aboprs][-_][A-Za-z0-9_-]{10,}",
        r"|(?:AKIA|ASIA)[0-9A-Z]{16}(?-u:\b)",
        r"|AIza[0-9A-Za-z_-]{16,}",
        r"|whsec_[A-Za-z0-9+/=]{20,}",
        r"|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}",
        r"|GOCSPX-[A-Za-z0-9_-]{20,}",
        r"|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})",
    ))
});

/// What stands before a value, and the value.
static LABELED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?-u:\b)(https://hooks\.slack\.com/services/)[A-Za-z0-9/_-]{20,}",
        r"(?-u:\b)(https://(?:discord|discordapp)\.com/api/webhooks/[0-9]+/)[A-Za-z0-9_-]{20,}",
        r#"(?-u:\b)((?:Account|SharedAccess)Key=)[^;\s"']{10,200}"#,
        r"((?-u:\b)curl(?-u:\b)[^\n]{0,200}?\s(?:-u|--user)\s+[^:\s]{1,100}:)\S{1,200}",
        r"((?-u:\b)mysql(?:dump|admin)?(?-u:\b)[^\n]{0,200}?\s-p)[^\s-]\S{0,200}",
        r"((?-u:\b)docker\s+login(?-u:\b)[^\n]{0,200}?\s(?:-p|--password)[\s=]+)\S{1,200}",
        r"(?i)(?-u:\b)((?:bearer|basic)\s+)[A-Za-z0-9._~+/=-]{16,}",
        r#"(?i)((?-u:\b)(?:password|passwd|passphrase)["']?\s{0,3}[:=]\s{0,3}")[^"\n]{4,200}"#,
        r#"(?i)((?-u:\b)(?:password|passwd|passphrase)["']?\s{0,3}[:=]\s{0,3}')[^'\n]{4,200}"#,
    ]
    .map(rule)
    .into()
});

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| rule(r"((?-u:\b)[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]*:)[^\s/@]+@"));

/// A name that promises a secret. What follows can still be a plain word.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r#"(?i)((?-u:\b)(?:password|passcode|passphrase)\s+(?:is|was)\s+["']?)([^\s"',;]{4,100})"#,
        r#"((?-u:\b)[A-Z][A-Z0-9_]*(?:PASS|SECRET|TOKEN|KEY|CREDENTIALS?)[A-Z0-9_]*\s{0,3}=\s{0,3}["']?)([^\s"'`]{4,200})"#,
        r#"(?i)((?:api[_-]?key|apikey|secret(?:[_-]?key)?|access[_-]?key|client[_-]?secret|auth[_-]?token|access[_-]?token|refresh[_-]?token|token|password|passwd|pwd)["']?\s{0,3}[:=]\s{0,3}["']?)([^\s"'`,;)}\]]{6,200})"#,
    ]
    .map(rule)
    .into()
});

/// Whether a value looks made up to be secret, unlike a word, a number, a
/// path or code that reads it from somewhere.
fn secret_like(value: &str) -> bool {
    static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
        rule(
            r"(?i)^(?:process\.env|os\.environ|env(?-u:\b)|config(?-u:\b)|settings(?-u:\b)|secrets?\.|self\.|this\.|req\.|request\.|getenv|ENV\[|\$|%[0-9A-Za-z_]+%|<|\{)",
        )
    });
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        rule(r"^[A-Za-z_][0-9A-Za-z_]*(?:\.[A-Za-z_][0-9A-Za-z_]*)+;?$|^(?:[A-Za-z]:[\\/]|/|~/|\.\.?[\\/])")
    });
    if value.starts_with("[secret")
        || ELSEWHERE.is_match(value)
        || value.contains('(')
        || CODE.is_match(value)
    {
        return false;
    }
    let has = |kind: fn(&char) -> bool| value.chars().any(|c| kind(&c));
    has(char::is_ascii_digit) && has(char::is_ascii_alphabetic)
        || value.chars().count() >= 16
            && has(char::is_ascii_lowercase)
            && has(char::is_ascii_uppercase)
            && !value.contains(['\'', '’'])
}

pub(super) fn without(text: &str) -> String {
    let mut out = FORMATS.replace_all(text, REMOVED).into_owned();
    let mut put = |rule: &Regex, with: &dyn Fn(&Captures<'_>) -> String| {
        if let Cow::Owned(next) = rule.replace_all(&out, |found: &Captures<'_>| with(found)) {
            out = next;
        }
    };
    for rule in LABELED.iter() {
        put(rule, &|found| format!("{}{REMOVED}", &found[1]));
    }
    put(&ADDRESS, &|found| format!("{}{REMOVED}@", &found[1]));
    for rule in NAMED.iter() {
        put(rule, &|found| {
            if secret_like(&found[2]) {
                format!("{}{REMOVED}", &found[1])
            } else {
                found[0].to_owned()
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_value_goes() {
        for (text, shown) in [
            (
                "Authorization: Bearer abcdefghijklmnop1234",
                "Authorization: Bearer [secret removed]",
            ),
            (
                "git clone https://me:hunter2@example.test/a.git",
                "git clone https://me:[secret removed]@example.test/a.git",
            ),
            ("password: \"two words\"", "password: \"[secret removed]\""),
            ("the password is hunter2", "the password is [secret removed]"),
            ("DB_PASS=hunter2 make", "DB_PASS=[secret removed] make"),
            (
                "api_key = 'abc123def456'",
                "api_key = '[secret removed]'",
            ),
            (
                "curl -u me:pw https://example.test",
                "curl -u me:[secret removed] https://example.test",
            ),
        ] {
            assert_eq!(without(text), shown);
        }
        // Made up, in the shape of real ones.
        let key = ["sk", "madeupmadeupmadeup"].join("-");
        assert_eq!(without(&format!("use {key} now")), "use [secret removed] now");
        let block = "-----BEGIN RSA PRIVATE KEY-----\nEXAMPLE\n-----END RSA PRIVATE KEY-----\nafter";
        assert_eq!(without(block), "[secret removed]\nafter");
        let open = "a\n-----BEGIN PRIVATE KEY-----\nEXAMPLE";
        assert_eq!(without(open), "a\n[secret removed]");
    }

    #[test]
    fn plain_words_and_code_stay() {
        for text in [
            "password: required",
            "token = process.env.API_TOKEN",
            "TOKEN=$MY_TOKEN ./run",
            "const token = req.headers.authorization",
            "secret_key: settings.SECRET",
            "api_key: ./keys/dev.txt",
            "The password is wrong",
            "test result: ok. 12 passed",
            "https://example.test/a:b/c@d",
        ] {
            assert_eq!(without(text), text);
        }
    }

    #[test]
    fn a_long_output_is_done_quickly() {
        let text = "warning: token count is é 12\n".repeat(14_000);
        let started = std::time::Instant::now();
        assert_eq!(without(&text), text);
        // Generous, because tests run next to other builds.
        assert!(started.elapsed().as_secs() < 5);
    }
}
