//! A command as a person reads it, without the shell that Codex wraps around
//! it. The patterns are those of process-tree.ts.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the shell patterns are constant")
}

static POWERSHELL: LazyLock<Regex> = LazyLock::new(|| {
    rule(
        r#"(?is)^\s*(?:"[^"]*(?:powershell|pwsh)(?:\.exe)?"|\S*(?:powershell|pwsh)(?:\.exe)?)\s+(?:-\w+\s+(?:Bypass|Unrestricted|RemoteSigned|Hidden|Normal|Minimized)\s+|-(?:NoProfile|NonInteractive|NoLogo|NoExit|NoProfileLoadTime)\s+)*-(?:Command|c)\s+(.*)$"#,
    )
});
static SHELL: LazyLock<Regex> = LazyLock::new(|| {
    rule(
        r#"(?is)^\s*(?:"[^"]*[\\/]?(?:ba|z|da|k|fi)?sh(?:\.exe)?"|\S*[\\/]?(?:ba|z|da|k|fi)?sh(?:\.exe)?)\s+(?:-[a-z]+\s+)*?-[a-z]*c[a-z]*\s+(.*)$"#,
    )
});
static CMD: LazyLock<Regex> = LazyLock::new(|| {
    rule(r#"(?is)^\s*(?:"[^"]*cmd(?:\.exe)?"|\S*cmd(?:\.exe)?)\s+(?:/[a-z]\s+)*?/[ck]\s+(.*)$"#)
});

fn unquoted(rest: &str, doubled: bool) -> String {
    let body = rest.trim();
    for quote in ['\'', '"'] {
        let inside = body
            .strip_prefix(quote)
            .and_then(|body| body.strip_suffix(quote));
        if let Some(inside) = inside {
            return if doubled && quote == '\'' {
                inside.replace("''", "'")
            } else {
                inside.replace(&format!("\\{quote}"), &quote.to_string())
            };
        }
    }
    body.to_owned()
}

fn unwrapped(command: &str) -> String {
    for (rule, doubled) in [(&POWERSHELL, true), (&SHELL, false), (&CMD, false)] {
        if let Some(found) = rule.captures(command) {
            return unquoted(&found[1], doubled);
        }
    }
    command.trim().to_owned()
}

/// A command in one text or in its words.
pub(super) fn script(command: &Value) -> String {
    if let Some(command) = command.as_str() {
        return unwrapped(command);
    }
    let words = command.as_array().into_iter().flatten();
    let words: Vec<_> = words.filter_map(Value::as_str).collect();
    if let [shell, options @ .., script] = words.as_slice()
        && !options.is_empty()
    {
        // The script is one word here. Only its shell has to be known.
        let start = format!("\"{shell}\" {} x", options.join(" "));
        let known = |rule: &Regex| rule.captures(&start).is_some_and(|found| &found[1] == "x");
        if [&POWERSHELL, &SHELL, &CMD].into_iter().any(|rule| known(rule)) {
            return script.trim().to_owned();
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shell_around_a_script_goes() {
        for (command, shown) in [
            (
                json!("\"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -Command 'echo ''hi'''"),
                "echo 'hi'",
            ),
            (json!("bash -lc \"ls -la\""), "ls -la"),
            (json!("/bin/zsh -c 'git status'"), "git status"),
            (json!("cmd /c dir"), "dir"),
            (json!("cargo test"), "cargo test"),
            (
                json!(["C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", "-Command", "echo hello"]),
                "echo hello",
            ),
            (json!(["bash", "-lc", "echo 'a b' && ls"]), "echo 'a b' && ls"),
            (json!(["git", "status", "--short"]), "git status --short"),
            (json!(["ls"]), "ls"),
            (json!(null), ""),
        ] {
            assert_eq!(script(&command), shown);
        }
    }
}
