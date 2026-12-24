//! Turns the command of an agent and the words of a task into a program with
//! its arguments. The words go in as one argument, exactly as written, and
//! never through a shell that could read them as commands.
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;
use togle_session::TASK_WORDS;

/// What starts, and what the person still has to type.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Start {
    /// The executable before resolving an npm shim to Node or cmd.exe.
    pub executable: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub words: Option<String>,
}

/// A command line in words. Spaces split it, and double quotes keep a word
/// with spaces together.
pub(super) fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    for letter in line.trim().chars() {
        if letter == '"' {
            quoted = !quoted;
            any = true;
        } else if !quoted && letter.is_whitespace() {
            if any || !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            any = false;
        } else {
            word.push(letter);
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

/// The words without what a terminal takes as keys of its own. Line breaks
/// and tabs stay.
pub(super) fn clean(text: &str) -> String {
    static KEYS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?s)\x1b\[[0-?]*[ -/]*[@-~]|\x1b[\]P^_].*?(?:\x07|\x1b\\)|[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]",
        )
        .expect("valid pattern")
    });
    KEYS.replace_all(text, "").into_owned()
}

/// The same words as one line. In a terminal a line break presses Enter.
pub(crate) fn one_line(text: &str) -> String {
    clean(text)
        .replace('\t', " ")
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words of a command without the place of the task, and without the flag
/// that would lose its value.
fn without_task(words: Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for word in words {
        if !word.contains(TASK_WORDS) {
            kept.push(word);
        } else if word == TASK_WORDS
            && kept
                .last()
                .is_some_and(|flag| flag.starts_with('-') && !flag.contains('='))
        {
            kept.pop();
        }
    }
    kept
}

pub(crate) fn start(name: &str, command: &str, task: &str) -> Result<Start> {
    let mut words = words(command).into_iter();
    let program = words.next().context("Give the command that starts it.")?;
    let found = super::find(&program)
        .with_context(|| format!("{name} is not on this computer: {program} was not found."))?;
    arrange(name, found, words.collect(), task)
}

fn arrange(name: &str, found: PathBuf, rest: Vec<String>, task: &str) -> Result<Start> {
    let task = clean(task).trim().to_owned();
    let executable = found
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    #[cfg(windows)]
    let (program, first, shell) = windows::program(name, found)?;
    #[cfg(unix)]
    let (program, first, shell) = (found, Vec::new(), false);
    let placed = !shell && !task.is_empty() && rest.iter().any(|word| word.contains(TASK_WORDS));
    let rest = if placed {
        rest.into_iter()
            .map(|word| word.replace(TASK_WORDS, &task))
            .collect()
    } else {
        without_task(rest)
    };
    // cmd.exe reads these itself, wherever they stand.
    ensure!(
        !shell
            || rest
                .iter()
                .all(|word| !word.contains(['&', '|', '<', '>', '^', '%', '!', '"'])),
        "{name} starts through a .cmd file, and its command has a character that Windows reads itself. Give the program that the file starts."
    );
    Ok(Start {
        executable,
        program,
        args: first.into_iter().chain(rest).collect(),
        words: (!placed && !task.is_empty()).then(|| task.clone()),
    })
}

#[cfg(windows)]
mod windows {
    use super::{Context, PathBuf, Result, ensure};
    use crate::local::programs;
    use std::path::Path;

    /// The program to start, its first arguments, and whether cmd.exe stands
    /// between Togle and the agent.
    pub(super) fn program(name: &str, found: PathBuf) -> Result<(PathBuf, Vec<String>, bool)> {
        let kind = found
            .extension()
            .map(|kind| kind.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(kind.as_str(), "cmd" | "bat") {
            if let Some((program, first)) = shim(&found) {
                return Ok((program, first, false));
            }
            let shell = std::env::var_os("ComSpec")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .context("Windows did not say where cmd.exe is")?;
            let file = found.to_string_lossy().into_owned();
            // A first word without quotes keeps cmd.exe from removing the
            // quotes around the file.
            let first = ["/d", "/s", "/c", "call", &file].map(String::from).into();
            return Ok((shell, first, true));
        }
        ensure!(
            matches!(kind.as_str(), "exe" | "com"),
            "{name} cannot be started: {} is not a program. Give the command that starts it in a terminal.",
            found
                .file_name()
                .unwrap_or(found.as_os_str())
                .to_string_lossy()
        );
        Ok((found, Vec::new(), false))
    }

    /// What a .cmd made by npm or pnpm starts: Node with the agent's script,
    /// or the agent's own program.
    pub(super) fn shim(file: &Path) -> Option<(PathBuf, Vec<String>)> {
        let text = std::fs::read_to_string(file).ok()?;
        if text.len() > 16_000 {
            return None;
        }
        let folder = file.parent()?;
        let target = text.match_indices("%*").find_map(|(at, _)| {
            let quoted = text[..at].trim_end().strip_suffix('"')?;
            let path = &quoted[quoted.rfind('"')? + 1..];
            let below = ["%dp0%\\", "%~dp0\\", "%~dp0%\\"]
                .iter()
                .find_map(|place| {
                    path.get(..place.len())
                        .filter(|start| start.eq_ignore_ascii_case(place))
                        .map(|_| &path[place.len()..])
                })?;
            (!below.contains('%')).then(|| folder.join(below))
        })?;
        if !target.is_file() {
            return None;
        }
        let kind = target.extension()?.to_string_lossy().to_lowercase();
        match kind.as_str() {
            "exe" => Some((target, Vec::new())),
            "js" | "cjs" | "mjs" => {
                let own = folder.join("node.exe");
                let node = if own.is_file() {
                    own
                } else {
                    programs::find("node", &[])?
                };
                Some((node, vec![target.to_string_lossy().into_owned()]))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn quotes_keep_a_word_with_spaces_together() {
        assert_eq!(
            words(r#" "C:\Program Files\agent\agent.exe"  run "" --name="My agent" "#),
            strings(&[
                r"C:\Program Files\agent\agent.exe",
                "run",
                "",
                "--name=My agent"
            ])
        );
        assert!(words("  ").is_empty());
    }

    #[cfg(windows)]
    const PROGRAM: &str = r"C:\Tools\agent.exe";
    #[cfg(unix)]
    const PROGRAM: &str = "/opt/agent";

    #[test]
    fn a_task_is_one_argument_as_written() {
        let task = "Fix \"it\" && del *\nthen \x1b[31mtest\x1b[0m\x03";
        let start = arrange(
            "Agent",
            PROGRAM.into(),
            strings(&["--message", "{task}", "--note=<{task}>"]),
            task,
        )
        .unwrap();
        let words = "Fix \"it\" && del *\nthen test";
        assert_eq!(start.args[..2], strings(&["--message", words])[..]);
        assert_eq!(start.args[2], format!("--note=<{words}>"));
        assert_eq!(start.words, None);
    }

    #[test]
    fn a_task_without_a_place_waits_to_be_typed() {
        let args = strings(&["chat", "--fast"]);
        let start = arrange("Agent", PROGRAM.into(), args.clone(), " Look around ").unwrap();
        assert_eq!(start.args, args);
        assert_eq!(start.words.as_deref(), Some("Look around"));
        assert_eq!(one_line("one\r\n  two\tthree\n"), "one two three");
    }

    #[test]
    fn a_session_without_a_task_leaves_out_the_flag_of_the_task() {
        let args = strings(&["--yes", "--message", "{task}", "--model=a", "{task}"]);
        let start = arrange("Agent", PROGRAM.into(), args, "").unwrap();
        assert_eq!(start.args, strings(&["--yes", "--model=a"]));
        assert_eq!(start.words, None);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_made_by_npm_starts_its_script_without_cmd() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("node_modules").join("agent");
        std::fs::create_dir_all(&script).unwrap();
        std::fs::write(script.join("index.js"), "").unwrap();
        std::fs::write(folder.path().join("node.exe"), "").unwrap();
        let shim = folder.path().join("agent.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n)\r\nendLocal & \"%_prog%\"  \"%dp0%\\node_modules\\agent\\index.js\" %*\r\n",
        )
        .unwrap();
        let start = arrange("Agent", shim, strings(&["-i", "{task}"]), "a & b").unwrap();
        assert_eq!(start.program, folder.path().join("node.exe"));
        assert!(start.args[0].ends_with("index.js"));
        assert_eq!(start.args[1..], strings(&["-i", "a & b"])[..]);
    }

    #[cfg(windows)]
    #[test]
    fn another_cmd_file_never_gets_the_words_of_a_task() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("my agent.cmd");
        std::fs::write(&file, "@echo off\r\necho %*\r\n").unwrap();
        let rest = strings(&["-i", "{task}", "--fast"]);
        let start = arrange("Agent", file.clone(), rest, "a & b").unwrap();
        assert_eq!(start.words.as_deref(), Some("a & b"));
        let file = file.to_string_lossy().into_owned();
        assert_eq!(
            start.args,
            strings(&["/d", "/s", "/c", "call", &file, "--fast"])
        );
        let rest = strings(&["a&b"]);
        assert!(arrange("Agent", folder.path().join("x.cmd"), rest, "").is_err());
        let text = folder.path().join("notes.txt");
        assert!(arrange("Agent", text, Vec::new(), "").is_err());
    }
}
