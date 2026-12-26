//! What an agent waits with, as Geni's pages and reviews show it. A person
//! can say yes only to something that they see whole.
use super::{Marks, plain};
use crate::{
    Prompt,
    whole::{self, Unseen},
};
use serde::{Deserialize, Serialize};

/// A question or a command that an agent waits with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    pub id: String,
    pub question: bool,
    /// Its first words on one line. An earlier version shows only these, so
    /// `choices`, `free` and `approve` offer nothing that needs more.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// A person can write the answer.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub free: bool,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub approve: bool,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub refuse: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<Box<Whole>>,
    /// Why there is no `whole`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<Unseen>,
    /// Stands for exactly this request. A decision gives it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal: Option<String>,
    /// What the command can destroy. The agent's computer read all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// A request exactly as the agent made it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Whole {
    /// A question, a command with its lines, or one file on each line.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(skip_serializing_if = "crate::is_false")]
    pub free: bool,
    /// `text` names the files that would change.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub files: bool,
    /// The tool of a connected app. `text` then holds what it gets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// Why the agent wants it, in its own words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What sets it apart from an ordinary command, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Whole {
    pub fn of(prompt: &Prompt) -> Result<Self, Unseen> {
        match prompt {
            Prompt::Questions { questions } => {
                let [question] = questions.as_slice() else {
                    return Err(Unseen::Here);
                };
                whole::question(question)?;
                Ok(Self {
                    text: question.text.clone(),
                    choices: question.options.clone(),
                    free: question.free,
                    ..Self::default()
                })
            }
            Prompt::Command {
                command,
                folder,
                details,
                ..
            } => {
                whole::command(prompt)?;
                let files = !details.files.is_empty();
                let reason = details.reason.clone();
                Ok(Self {
                    text: if files {
                        details.files.join("\n")
                    } else {
                        command.clone()
                    },
                    folder: Some(folder.clone()),
                    files,
                    connector: details.connector.clone(),
                    reason: reason.filter(|text| whole::words(text, whole::QUESTION, true).is_ok()),
                    note: details.note.clone(),
                    ..Self::default()
                })
            }
        }
    }

    /// Another computer sent it, so the same rules look at it again.
    fn valid(&self, question: bool) -> bool {
        let one = |text: &Option<String>, most| {
            text.as_deref()
                .is_none_or(|text| whole::exact(text, most, false).is_ok())
        };
        let text = if question {
            whole::words(&self.text, whole::QUESTION, true).is_ok()
        } else if self.files {
            self.text.lines().count() <= whole::FILES
                && self
                    .text
                    .split('\n')
                    .all(|file| whole::exact(file, whole::FILE, false).is_ok())
        } else {
            whole::exact(&self.text, whole::COMMAND, true).is_ok()
        };
        text && question == self.folder.is_none()
            && one(&self.folder, whole::FOLDER)
            && one(&self.connector, whole::TOOL)
            && one(&self.note, whole::DANGER)
            && self.choices.len() <= whole::OPTIONS
            && self
                .choices
                .iter()
                .all(|choice| whole::words(choice, whole::OPTION, false).is_ok())
            && self
                .reason
                .as_deref()
                .is_none_or(|text| whole::words(text, whole::QUESTION, true).is_ok())
    }
}

impl Open {
    pub const TEXT: usize = 600;

    /// Why a person can't say yes to it from here.
    pub fn unseen(&self) -> Option<Unseen> {
        match (&self.whole, &self.seal) {
            (Some(_), Some(_)) => None,
            _ => Some(self.unseen.unwrap_or(Unseen::Older)),
        }
    }

    /// A review can show all of this command, so it can allow it.
    pub fn allows(&self) -> bool {
        !self.question && self.unseen().is_none()
    }

    /// All of it, or its first words.
    pub fn words(&self) -> &str {
        self.whole.as_ref().map_or(&self.text, |whole| &whole.text)
    }

    pub fn place(&self) -> Option<&str> {
        let whole = self
            .whole
            .as_ref()
            .and_then(|whole| whole.folder.as_deref());
        whole.or(self.folder.as_deref())
    }

    /// The answers that a person can choose from here.
    pub fn offers(&self) -> &[String] {
        match (self.unseen(), &self.whole) {
            (None, Some(whole)) => &whole.choices,
            (Some(Unseen::Older), _) => &[],
            _ => &self.choices,
        }
    }

    /// A person can write the answer from here.
    pub fn writes(&self) -> bool {
        self.question
            && match (self.unseen(), &self.whole) {
                (None, Some(whole)) => whole.free,
                (Some(Unseen::Older), _) => false,
                _ => self.free,
            }
    }

    /// What a command can destroy, in words for a person.
    pub fn danger(&self) -> Option<&str> {
        let known = self.warning.as_deref();
        known.or_else(|| danger(&self.text).filter(|_| !self.question && self.seal.is_none()))
    }

    /// An earlier version shows all of it too.
    pub fn short(&self) -> bool {
        self.whole.as_ref().is_some_and(|whole| {
            whole.text == self.text
                && whole.folder == self.folder
                && !whole.files
                && whole.connector.is_none()
                && whole.choices == self.choices
                && whole.free == self.free
        })
    }

    pub(super) fn valid(&self) -> bool {
        let digest = |mark: &str| mark.len() == 64 && mark.bytes().all(|b| b.is_ascii_hexdigit());
        plain(&self.text, Self::TEXT)
            && plain(&self.id, 200)
            && self.folder.as_deref().is_none_or(|name| plain(name, 120))
            && self.choices.len() <= 8
            && self.choices.iter().all(|choice| plain(choice, 200))
            && self.seal.as_deref().is_none_or(digest)
            && self.warning.as_deref().is_none_or(|text| plain(text, 300))
            && self
                .whole
                .as_ref()
                .is_none_or(|whole| whole.valid(self.question))
    }
}

impl Marks {
    /// Long commands of many agents don't fit into one report. A command
    /// without room stays in its session.
    pub fn fit(&mut self, room: &mut usize) {
        for open in self.open.iter_mut().filter(|open| !open.question) {
            let Some(whole) = &open.whole else { continue };
            let size = whole.text.len();
            if let Some(rest) = room.checked_sub(size) {
                *room = rest;
                continue;
            }
            open.whole = None;
            open.unseen = Some(Unseen::Long);
            open.approve = false;
        }
    }
}

/// Commands that deserve a second look before anyone allows them.
pub fn danger(command: &str) -> Option<&'static str> {
    let text = command.to_lowercase();
    let words = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    let pair = |first: &str, second: &str| {
        words
            .windows(2)
            .any(|pair| pair[0] == first && pair[1] == second)
    };
    if has(&["drop", "truncate"]) && has(&["table", "database", "schema", "index"])
        || pair("delete", "from")
        || pair("migrate", "reset")
        || pair("db", "reset")
    {
        return Some("This command changes a database. Confirm the target first.");
    }
    if has(&["rm", "rmdir", "del", "unlink", "shred", "remove-item"])
        || pair("git", "clean")
        || has(&["mkfs", "format-volume"])
    {
        return Some("This command deletes files.");
    }
    if text.contains("push --force") || text.contains("push -f") || pair("reset", "--hard") {
        return Some("This command can discard work in Git.");
    }
    if has(&["sudo", "runas"]) {
        return Some("This command runs with administrator rights.");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RequestDetails;

    #[test]
    fn dangerous_commands_are_named_and_ordinary_ones_pass() {
        for (command, words) in [
            ("rm -rf dist", "deletes files"),
            ("Remove-Item -Recurse build", "deletes files"),
            ("git clean -fdx", "deletes files"),
            ("psql -c 'DROP TABLE orders'", "database"),
            ("prisma migrate reset", "database"),
            ("git push --force origin main", "Git"),
            ("git reset --hard HEAD~1", "Git"),
            ("sudo systemctl restart app", "administrator"),
        ] {
            let found = danger(command).unwrap_or_else(|| panic!("{command}"));
            assert!(found.contains(words), "{command}: {found}");
        }
        for command in ["cargo test", "npm run format", "git status", "ls -la"] {
            assert_eq!(danger(command), None, "{command}");
        }
    }

    fn asks(command: &str) -> Prompt {
        Prompt::Command {
            command: command.into(),
            folder: "/work/shop".into(),
            approve: true,
            deny: true,
            details: RequestDetails::default(),
        }
    }

    fn open(command: &str) -> Open {
        Open {
            id: "2".into(),
            text: "rm -rf".into(),
            refuse: true,
            whole: Some(Box::new(Whole::of(&asks(command)).unwrap())),
            seal: Some("a".repeat(64)),
            ..Open::default()
        }
    }

    #[test]
    fn a_whole_command_keeps_its_lines_and_its_folder() {
        let shown = open("rm -rf build\n  cargo  test");
        assert!(shown.allows() && shown.valid());
        assert_eq!(shown.words(), "rm -rf build\n  cargo  test");
        assert_eq!(shown.place(), Some("/work/shop"));
        // An earlier version would show something else.
        assert!(!shown.short());
        let long = Whole::of(&asks(&"x".repeat(whole::COMMAND + 1)));
        assert_eq!(long.unwrap_err(), Unseen::Long);
    }

    #[test]
    fn a_request_of_an_earlier_version_offers_no_yes() {
        let older: Open = serde_json::from_value(serde_json::json!({
            "id": "2", "question": false, "text": "rm -rf dist", "folder": "shop",
            "approve": true, "refuse": true
        }))
        .unwrap();
        assert!(older.valid() && !older.allows() && older.refuse);
        assert_eq!(older.unseen(), Some(Unseen::Older));
        assert_eq!(older.danger(), Some("This command deletes files."));
        let plan: Open = serde_json::from_value(serde_json::json!({
            "id": "3:0", "question": true, "text": "1. Read the code.", "free": true,
            "choices": ["Approve the plan", "Keep planning"]
        }))
        .unwrap();
        assert!(plan.offers().is_empty() && !plan.writes());
    }

    #[test]
    fn another_computer_cannot_pass_a_hidden_sign_or_a_part_as_the_whole() {
        for change in [
            |whole: &mut Whole| whole.text = "rm \u{202e}txt".into(),
            |whole: &mut Whole| whole.text = "x".repeat(whole::COMMAND + 1),
            |whole: &mut Whole| whole.folder = None,
            |whole: &mut Whole| whole.folder = Some("a\nb".into()),
            |whole: &mut Whole| whole.choices = vec![String::new()],
        ] {
            let mut shown = open("ls");
            change(shown.whole.as_mut().unwrap());
            assert!(!shown.valid(), "{shown:?}");
        }
    }

    #[test]
    fn a_command_without_room_in_a_report_stays_in_its_session() {
        let mut marks = Marks {
            open: vec![open(&"a".repeat(90)), open(&"b".repeat(90)), open("ls")],
            ..Marks::default()
        };
        let mut room = 100;
        marks.fit(&mut room);
        let seen: Vec<_> = marks.open.iter().map(Open::unseen).collect();
        assert_eq!(seen, [None, Some(Unseen::Long), None]);
        assert!(
            marks
                .open
                .iter()
                .all(|open| open.refuse && open.seal.is_some())
        );
    }
}
