//! What a person has to see before they decide something for an agent: all of
//! it as the agent wrote it. Today, the phone, paired computers and Geni's
//! reviews offer a yes only for what passes these rules. The session of the
//! agent always takes one. It shows a name for every sign that nobody sees.
use crate::{
    Prompt, Question, SecretText,
    collab::{in_sight, signs, silent},
    credentials::contains_secret,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

pub const COMMAND: usize = 8_000;
pub const FOLDER: usize = 1_000;
pub const FILES: usize = 20;
pub const FILE: usize = 400;
pub const TOOL: usize = 256;
/// Why a command can do harm.
pub const DANGER: usize = 1_000;
pub const QUESTION: usize = 1_000;
pub const OPTIONS: usize = 10;
pub const OPTION: usize = 200;
/// It stands where a password was.
pub const MASKED: &str = "••••";
/// Stands over a request in its session that holds signs that nobody sees.
pub const HIDES: &str =
    "This contains characters that nobody can see. Each one shows here with its code.";

/// Why a person can't decide it from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unseen {
    Long,
    /// It holds something like a password.
    Private,
    /// It holds signs that nobody sees.
    Hidden,
    /// More waits than one review lists.
    More,
    /// An earlier version does not say whether it shows everything.
    Older,
    /// Only the agent's own terminal shows it. A newer computer can have
    /// another reason.
    #[serde(other)]
    Here,
}

impl Unseen {
    pub fn words(self) -> &'static str {
        match self {
            Self::Long => "This is too long to show here in full. Open the session to read it.",
            Self::Private => {
                "This may contain a password or a key, so Togle hides a part. Open the session to read it."
            }
            Self::Hidden => {
                "This contains characters that nobody can see. Check it in the session."
            }
            Self::More => "More requests wait than fit here. Open the session to read all of them.",
            Self::Older => {
                "The computer of this agent has an earlier version of Togle, which may show only a part. Update Togle there or open the session."
            }
            Self::Here => "Only the session shows this request in full. Open it to decide.",
        }
    }
}

fn fits(text: &str, most: usize, lines: bool, clear: bool) -> Result<(), Unseen> {
    if text.trim().is_empty() {
        return Err(Unseen::Here);
    }
    if text.encode_utf16().count() > most {
        return Err(Unseen::Long);
    }
    if !clear || !lines && text.contains(['\t', '\n']) {
        return Err(Unseen::Hidden);
    }
    if text.contains(MASKED) || contains_secret(text) {
        return Err(Unseen::Private);
    }
    Ok(())
}

/// A command, a folder or a file. Nothing in it is hidden, masked or private.
/// Without `lines` it has to stand on one line.
pub fn exact(text: &str, most: usize, lines: bool) -> Result<(), Unseen> {
    fits(text, most, lines, clear(text))
}

/// Words of an agent. Emoji and some scripts need signs that show nothing
/// alone.
pub fn words(text: &str, most: usize, lines: bool) -> Result<(), Unseen> {
    fits(text, most, lines, in_sight(&text.replace('\t', " ")))
}

/// What an agent wants to do, on whichever device it shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked<'a> {
    pub command: &'a str,
    pub folder: &'a str,
    /// The files that would change. A command names none.
    pub files: &'a [String],
    /// The tool of a connected app. The command then holds what it gets.
    pub connector: Option<&'a str>,
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    /// What sets it apart from an ordinary command.
    pub note: Option<&'a str>,
}

impl<'a> Asked<'a> {
    pub fn of(prompt: &'a Prompt) -> Option<Self> {
        let Prompt::Command {
            command,
            folder,
            details,
            ..
        } = prompt
        else {
            return None;
        };
        Some(Self {
            command,
            folder,
            files: &details.files,
            connector: details.connector.as_deref(),
            danger: details.danger.as_deref(),
            note: details.note.as_deref(),
        })
    }

    /// Whether a person can judge it from its words.
    pub fn whole(&self) -> Result<(), Unseen> {
        exact(self.folder, FOLDER, false)?;
        if self.files.is_empty() {
            exact(self.command, COMMAND, true)?;
        } else if self.files.len() > FILES {
            return Err(Unseen::Long);
        }
        for file in self.files {
            exact(file, FILE, false)?;
        }
        if let Some(tool) = self.connector {
            exact(tool, TOOL, false)?;
            let sends = self
                .command
                .strip_prefix(tool)
                .and_then(|rest| rest.strip_prefix('\n'))
                .and_then(|sends| serde_json::from_str::<serde_json::Value>(sends).ok());
            if !sends.is_some_and(|sends| sends.is_object()) {
                return Err(Unseen::Here);
            }
        }
        for words in [self.danger, self.note].into_iter().flatten() {
            exact(words, DANGER, false)?;
        }
        Ok(())
    }
}

/// Whether a person can judge this command or this change of files, and the
/// agent takes both answers.
pub fn command(prompt: &Prompt) -> Result<(), Unseen> {
    let Prompt::Command {
        approve: true,
        deny: true,
        details,
        ..
    } = prompt
    else {
        return Err(Unseen::Here);
    };
    if details.here_only {
        return Err(Unseen::Here);
    }
    Asked::of(prompt).ok_or(Unseen::Here)?.whole()
}

/// What a device can do about a request that it can't show whole. The token
/// takes a no and never a yes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Refusal {
    pub request: String,
    pub why: Unseen,
    pub token: SecretText,
}

impl Refusal {
    pub fn valid(&self) -> bool {
        let id = &self.request;
        (1..=200).contains(&id.len())
            && !id.chars().any(silent)
            && self.token.0.len() == 43
            && self
                .token
                .0
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }
}

/// A command, a folder or a file with a name in the place of each sign that
/// nobody sees.
pub fn shown(text: &str) -> Cow<'_, str> {
    if clear(text) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(named(text.chars().map(|ch| (ch, seen(ch)))))
}

/// Whether a person sees every sign of this command, folder or file.
pub fn clear(text: &str) -> bool {
    text.chars().all(seen)
}

fn seen(ch: char) -> bool {
    matches!(ch, '\t' | '\n') || !silent(ch)
}

/// The same for words of an agent. Their emoji stay as they are.
pub fn shown_words(text: &str) -> Cow<'_, str> {
    let signs = || signs(text).map(|(ch, seen)| (ch, seen || ch == '\t'));
    if signs().all(|(_, seen)| seen) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(named(signs()))
}

fn named(signs: impl Iterator<Item = (char, bool)>) -> String {
    let mut signs = signs.peekable();
    let mut shown = String::new();
    while let Some((ch, seen)) = signs.next() {
        if seen {
            shown.push(ch);
            continue;
        }
        let mut row = 1_usize;
        while signs.next_if_eq(&(ch, false)).is_some() {
            row += 1;
        }
        shown.push_str(&name(ch, row));
    }
    shown
}

/// "[U+200B zero width space ×3]"
fn name(ch: char, row: usize) -> String {
    let words = match ch {
        '\u{8}' => "backspace",
        '\r' => "carriage return",
        '\u{1b}' => "escape",
        '\u{ad}' => "soft hyphen",
        '\u{61c}' => "Arabic letter mark",
        '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' => "blank letter",
        '\u{180b}'..='\u{180d}'
        | '\u{180f}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{e0100}'..='\u{e01ef}' => "variation selector",
        '\u{200b}' => "zero width space",
        '\u{200c}' => "zero width non-joiner",
        '\u{200d}' => "zero width joiner",
        '\u{200e}' => "left-to-right mark",
        '\u{200f}' => "right-to-left mark",
        '\u{2028}' => "line separator",
        '\u{2029}' => "paragraph separator",
        '\u{202a}' => "left-to-right embedding",
        '\u{202b}' => "right-to-left embedding",
        '\u{202c}' => "end of direction",
        '\u{202d}' => "left-to-right override",
        '\u{202e}' => "right-to-left override",
        '\u{2060}' => "word joiner",
        '\u{2066}' => "left-to-right isolate",
        '\u{2067}' => "right-to-left isolate",
        '\u{2068}' => "first strong isolate",
        '\u{2069}' => "end of isolate",
        '\u{2800}' => "blank braille sign",
        '\u{feff}' => "byte order mark",
        '\u{e0020}'..='\u{e007e}' => "tag",
        ch if ch.is_control() => "control character",
        _ => "hidden character",
    };
    let code = u32::from(ch);
    let mut name = format!("[U+{code:04X} {words}");
    // An agent reads a tag as the letter that it stands for.
    if words == "tag"
        && let Some(letter) = char::from_u32(code - 0xe0000)
    {
        name.push(' ');
        name.push(letter);
    }
    if row > 1 {
        name.push_str(&format!(" ×{row}"));
    }
    name.push(']');
    name
}

/// Whether a request holds signs that nobody sees. Its session names each one
/// and warns with [`HIDES`].
pub fn hides(prompt: &Prompt) -> bool {
    let words = |text: &str| matches!(shown_words(text), Cow::Owned(_));
    match prompt {
        Prompt::Questions { questions } => questions.iter().any(|question| {
            words(&question.text) || question.options.iter().any(|option| words(option))
        }),
        Prompt::Command {
            command,
            folder,
            details,
            ..
        } => {
            !clear(command)
                || !clear(folder)
                || !details.files.iter().all(|file| clear(file))
                || details.reason.as_deref().is_some_and(words)
        }
    }
}

/// Whether a person can read this question, or this plan, with every answer
/// that it offers.
pub fn question(question: &Question) -> Result<(), Unseen> {
    if question.secret {
        return Err(Unseen::Here);
    }
    words(&question.text, QUESTION, true)?;
    if question.options.len() > OPTIONS {
        return Err(Unseen::Long);
    }
    for option in &question.options {
        words(option, OPTION, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RequestDetails;

    fn asks(command: &str, details: RequestDetails) -> Prompt {
        Prompt::Command {
            command: command.into(),
            folder: "/work/shop".into(),
            approve: true,
            deny: true,
            details,
        }
    }

    #[test]
    fn a_command_shows_whole_or_says_why_not() {
        let plain = RequestDetails::default;
        let read = |text: &str| command(&asks(text, plain()));
        assert_eq!(read("cargo test\n\tcargo  build"), Ok(()));
        assert_eq!(read(&"x".repeat(COMMAND)), Ok(()));
        assert_eq!(read(&"x".repeat(COMMAND + 1)), Err(Unseen::Long));
        assert_eq!(
            read("deploy --token abcdef0123456789abcdef"),
            Err(Unseen::Private)
        );
        assert_eq!(read("export KEY=••••"), Err(Unseen::Private));
        assert_eq!(read(" \n"), Err(Unseen::Here));
        let here = RequestDetails {
            here_only: true,
            ..plain()
        };
        assert_eq!(command(&asks("NewTool\n{}", here)), Err(Unseen::Here));
        let files = |file: &str, count: usize| RequestDetails {
            files: vec![file.into(); count],
            ..plain()
        };
        assert_eq!(command(&asks("a", files("a.rs", FILES))), Ok(()));
        assert_eq!(
            command(&asks("a", files("a.rs", FILES + 1))),
            Err(Unseen::Long)
        );
        assert_eq!(
            command(&asks("a", files("a\nb.rs", 1))),
            Err(Unseen::Hidden)
        );
    }

    /// The same list for a command, a message between sessions, a phone and a
    /// paired computer.
    #[test]
    fn no_command_holds_a_sign_that_nobody_sees() {
        for sign in [
            '\u{0}',
            '\u{8}',
            '\r',
            '\u{1b}',
            '\u{85}',
            '\u{ad}',
            '\u{34f}',
            '\u{61c}',
            '\u{115f}',
            '\u{17b4}',
            '\u{180b}',
            '\u{180e}',
            '\u{200b}',
            '\u{200d}',
            '\u{2028}',
            '\u{202e}',
            '\u{2066}',
            '\u{2800}',
            '\u{3164}',
            '\u{fe00}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{ffa0}',
            '\u{fffa}',
            '\u{1bca0}',
            '\u{1d173}',
            '\u{e0041}',
            '\u{e0101}',
        ] {
            let text = format!("rm a{sign}b");
            assert_eq!(exact(&text, 100, true), Err(Unseen::Hidden), "{sign:?}");
        }
        assert_eq!(exact("echo Grüße 界 💡", 100, true), Ok(()));
    }

    #[test]
    fn a_session_names_every_sign_that_nobody_sees() {
        for (text, seen) in [
            ("rm -r build\n\tls 💡", "rm -r build\n\tls 💡"),
            ("echo a\u{202e}b", "echo a[U+202E right-to-left override]b"),
            (
                "ls\u{200b}\u{200b}\u{200b}",
                "ls[U+200B zero width space ×3]",
            ),
            ("ls\u{e0072}\u{e006d}", "ls[U+E0072 tag r][U+E006D tag m]"),
            (
                "a\rb\u{7}",
                "a[U+000D carriage return]b[U+0007 control character]",
            ),
            ("x\u{fe0f}", "x[U+FE0F variation selector]"),
        ] {
            assert_eq!(shown(text), seen);
            // What a person reads now holds nothing that they can't see.
            assert_eq!(shown(&shown(text)), shown(text));
        }
        assert_eq!(shown_words("⚠️ Which one?\tThis"), "⚠️ Which one?\tThis");
        assert_eq!(
            shown_words("Yes\u{2066}"),
            "Yes[U+2066 left-to-right isolate]"
        );

        let plain = RequestDetails::default;
        assert!(!hides(&asks("cargo test", plain())));
        assert!(hides(&asks("cargo test\u{200b}", plain())));
        for details in [
            RequestDetails {
                files: vec!["a\u{202e}.rs".into()],
                ..plain()
            },
            RequestDetails {
                reason: Some("It is safe.\u{e0041}".into()),
                ..plain()
            },
        ] {
            assert!(hides(&asks("cargo test", details)));
        }
        let plan = Question {
            id: "0".into(),
            text: "The plan".into(),
            options: vec!["Approve the plan\u{200b}".into()],
            free: true,
            secret: false,
            plan: true,
        };
        assert!(hides(&Prompt::Questions {
            questions: vec![plan]
        }));
    }

    #[test]
    fn a_refusal_needs_the_token_of_its_request() {
        let refusal = |request: &str, token: &str| Refusal {
            request: request.into(),
            why: Unseen::Hidden,
            token: SecretText(token.into()),
        };
        let token = "T".repeat(43);
        assert!(refusal("7", &token).valid());
        for request in ["", "7\n", "7\u{200b}"] {
            assert!(!refusal(request, &token).valid());
        }
        assert!(!refusal("7", "short").valid());
        let sent = serde_json::to_value(refusal("7", &token)).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({"request": "7", "why": "hidden", "token": token})
        );
    }

    #[test]
    fn a_question_keeps_its_emoji_and_shows_every_answer() {
        let ask = |text: &str, options: &[&str]| {
            question(&Question {
                id: "0".into(),
                text: text.into(),
                options: options.iter().map(|&option| option.into()).collect(),
                free: true,
                secret: false,
                plan: false,
            })
        };
        assert_eq!(
            ask("⚠️ Which color?\n\tRead this", &["🏷️ Red", "Blue"]),
            Ok(())
        );
        assert_eq!(ask("Which\u{202e} color?", &[]), Err(Unseen::Hidden));
        assert_eq!(ask(&"x".repeat(QUESTION + 1), &[]), Err(Unseen::Long));
        assert_eq!(ask("Which color?", &["a"; OPTIONS + 1]), Err(Unseen::Long));
        assert_eq!(
            ask("Which color?", &[&"x".repeat(OPTION + 1)]),
            Err(Unseen::Long)
        );
    }

    #[test]
    fn a_reason_of_a_newer_computer_still_sends_people_to_the_session() {
        let read = |text: &str| serde_json::from_str::<Unseen>(text).unwrap();
        assert_eq!(read("\"long\""), Unseen::Long);
        assert_eq!(read("\"something_new\""), Unseen::Here);
    }
}
