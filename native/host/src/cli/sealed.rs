//! What an agent waits with, for a review away from its terminal. A seal
//! stands for the whole request, and a decision goes through only while
//! exactly this request still waits.
use super::{
    Journal,
    goals::{clipped, safe},
    requests::APPROVE,
};
use crate::geni::goals::act::Act;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::LazyLock};
use togle_session::{
    ChatRequest, Prompt, Session,
    geni_work::{Open, Whole, danger},
    whole,
};

pub(crate) const CHANGED: &str = "This request changed. Review it again.";
/// For a computer whose version shows only the first words of a request.
pub(crate) const UPDATE: &str = "This request needs a newer version of Togle on the computer where you review it. Update Togle there or open the session.";
const PARTLY: &str =
    "A review can’t show all of this request. Open the session to decide, or refuse it.";
/// An earlier version takes this many answers.
const CHOICES: usize = 8;
const FOLDER: usize = 120;

/// It ends with the process, and so does every review. A seal says nothing
/// about a request that holds a password.
static SECRET: LazyLock<Option<[u8; 32]>> = LazyLock::new(|| {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).is_ok().then_some(secret)
});

fn seal(session: &Session, request: &ChatRequest) -> Option<String> {
    let mut hash = Sha256::new();
    hash.update((*SECRET)?);
    hash.update(serde_json::to_vec(&(session.id, session.pid, request)).ok()?);
    Some(format!("{:x}", hash.finalize()))
}

/// A question with a private answer stays in the agent's own terminal, and
/// so does a form with several questions.
pub(super) fn open(session: &Session, request: &ChatRequest) -> Option<Open> {
    let mut open = match &request.prompt {
        Prompt::Questions { questions } => {
            let [question] = questions.as_slice() else {
                return None;
            };
            if question.secret {
                return None;
            }
            let text = clipped(&question.text, Open::TEXT - 1);
            // A yes to a plan needs its lines too.
            let same = if question.plan {
                text == question.text
            } else {
                text == safe(&question.text, usize::MAX)
            };
            let every =
                same && question.options.len() <= CHOICES && whole::question(question).is_ok();
            let mut choices = question.options.clone();
            match (every, question.plan) {
                (true, _) => {}
                (false, true) => choices.retain(|choice| choice != APPROVE),
                (false, false) => choices.clear(),
            }
            Open {
                id: format!("{}:{}", request.id, question.id),
                question: true,
                text,
                choices,
                free: question.free && (every || question.plan),
                ..Open::default()
            }
        }
        Prompt::Command {
            command,
            folder,
            deny,
            details,
            ..
        } => {
            let known = details.danger.clone();
            let own = || danger(command).filter(|_| details.files.is_empty());
            Open {
                id: request.id.to_string(),
                text: clipped(command, Open::TEXT - 1),
                folder: if whole::exact(folder, FOLDER, false).is_ok() {
                    Some(folder.clone())
                } else {
                    let name = Path::new(folder).file_name();
                    name.and_then(|name| name.to_str())
                        .map(|name| safe(name, FOLDER))
                },
                refuse: *deny,
                warning: known.or_else(|| own().map(str::to_owned)),
                ..Open::default()
            }
        }
    };
    open.seal = Some(seal(session, request)?);
    match Whole::of(&request.prompt) {
        Ok(whole) => open.whole = Some(Box::new(whole)),
        Err(why) => open.unseen = Some(why),
    }
    open.approve = !open.question && open.short();
    Some(open)
}

impl Journal {
    /// Whether a review may still do this. The request has to be the one that
    /// it showed, and a yes needs a review that showed all of it.
    pub(crate) fn still_asks(&self, act: &Act) -> Result<(), &'static str> {
        let (id, seal) = match act {
            Act::Decide { request, seal, .. } | Act::Answer { request, seal, .. } => {
                (request, seal)
            }
            Act::Yolo {
                enabled: true,
                seals,
            } => {
                let marks = self.marks();
                let commands: Vec<_> = marks.open.iter().filter(|open| !open.question).collect();
                let shown = commands.iter().map(|open| open.seal.as_ref());
                let same = !marks.more && shown.eq(seals.iter().map(Some));
                if !same {
                    return Err(CHANGED);
                }
                let whole = commands.iter().all(|open| open.allows());
                return whole.then_some(()).ok_or(PARTLY);
            }
            _ => return Ok(()),
        };
        let marks = self.marks();
        let open = marks.open.iter().find(|open| open.id == *id);
        let open = open.ok_or(CHANGED)?;
        if seal.is_some() && *seal != open.seal {
            return Err(CHANGED);
        }
        // An earlier version showed the first words, and offered no more.
        let (yes, free, choices) = if seal.is_some() {
            (open.allows(), open.writes(), open.offers())
        } else {
            (open.approve, open.free, open.choices.as_slice())
        };
        let may = match act {
            Act::Decide { allow: true, .. } => yes,
            Act::Decide { .. } => open.refuse,
            Act::Answer { text, .. } => {
                let text = text.trim();
                choices.iter().any(|choice| choice.trim() == text) || free && text != APPROVE
            }
            _ => true,
        };
        let why = if open.whole.is_some() && seal.is_none() {
            UPDATE
        } else {
            PARTLY
        };
        may.then_some(()).ok_or(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::scripted::{Cli, Mode};
    use serde_json::{Value, json};
    use togle_session::whole::Unseen;

    /// Claude Code asks, and its terminal waits for the hook.
    fn asks(tool: &str, input: Value) -> (Cli, u64) {
        let cli = Cli::new(Mode::Working);
        let id = cli.journal.asks_for(tool, input);
        (cli, id)
    }

    fn command(text: &str) -> (Cli, u64) {
        asks("Bash", json!({"command": text}))
    }

    fn shown(cli: &Cli) -> Open {
        let marks = cli.journal.marks();
        let [open] = marks.open.as_slice() else {
            panic!("One request waits: {:?}", marks.open);
        };
        open.clone()
    }

    fn allow(open: &Open) -> Act {
        Act::Decide {
            request: open.id.clone(),
            allow: true,
            seal: open.seal.clone(),
        }
    }

    fn refuse(open: &Open) -> Act {
        Act::Decide {
            request: open.id.clone(),
            allow: false,
            seal: open.seal.clone(),
        }
    }

    #[test]
    fn nobody_allows_a_command_that_a_review_cannot_show() {
        let end = "; rm -rf /work/shop";
        let long = format!("{}{end}", "echo a && ".repeat(900));
        for (text, why) in [
            (long.as_str(), Unseen::Long),
            ("deploy --token abcdef0123456789abcdef", Unseen::Private),
            ("rm -rf a\u{2066}b", Unseen::Hidden),
            ("rm -rf a\u{fe0f}b", Unseen::Hidden),
        ] {
            let (cli, _) = command(text);
            let open = shown(&cli);
            assert_eq!(open.unseen(), Some(why), "{text}");
            assert!(!open.allows() && !open.approve && open.refuse);
            assert_eq!(cli.journal.still_asks(&allow(&open)), Err(PARTLY));
            // A computer with an earlier version knows no seal.
            let older = Act::Decide {
                request: open.id.clone(),
                allow: true,
                seal: None,
            };
            assert_eq!(cli.journal.still_asks(&older), Err(PARTLY));
            assert_eq!(cli.journal.still_asks(&refuse(&open)), Ok(()));
        }
        // What stands behind the first words still gives the warning.
        let (cli, _) = command(&long);
        let open = shown(&cli);
        assert!(!open.text.contains("rm -rf") && open.text.ends_with('…'));
        assert!(
            open.danger()
                .is_some_and(|why| why.contains("deletes files"))
        );
    }

    #[test]
    fn a_review_shows_a_command_with_its_lines_and_its_folder() {
        let text = format!("{}\n  rm -rf  build", "echo a\n".repeat(200));
        let (cli, _) = command(&text);
        let open = shown(&cli);
        assert_eq!(open.words(), text);
        assert_eq!(
            open.place(),
            Some(cli.journal.session.folder.display().to_string().as_str())
        );
        assert_eq!(cli.journal.still_asks(&allow(&open)), Ok(()));
        // An earlier version showed the first words of it on one line.
        assert!(!open.approve);
        let older = Act::Decide {
            request: open.id.clone(),
            allow: true,
            seal: None,
        };
        assert_eq!(cli.journal.still_asks(&older), Err(UPDATE));
        let (cli, _) = command("cargo test");
        assert!(shown(&cli).allows());
    }

    #[test]
    fn a_decision_belongs_to_the_request_that_the_review_showed() {
        let (cli, _) = command("cargo test");
        let open = shown(&cli);
        let (other, _) = command("rm -rf /work/shop");
        let new = shown(&other);
        assert_ne!(open.seal, new.seal);
        // The same number, but another command.
        let act = Act::Decide {
            request: new.id.clone(),
            allow: true,
            seal: open.seal.clone(),
        };
        assert_eq!(other.journal.still_asks(&act), Err(CHANGED));
        let gone = Act::Decide {
            request: "99".into(),
            allow: true,
            seal: open.seal,
        };
        assert_eq!(cli.journal.still_asks(&gone), Err(CHANGED));
    }

    #[test]
    fn a_plan_that_does_not_fit_gets_changes_but_no_yes() {
        let answer = |open: &Open, text: &str, sealed: bool| Act::Answer {
            request: open.id.clone(),
            text: text.into(),
            seal: open.seal.clone().filter(|_| sealed),
        };
        let long = format!("# Steps\n{}\nDelete the shop.", "- Read\n".repeat(300));
        let (cli, _) = asks("ExitPlanMode", json!({"plan": long}));
        let open = shown(&cli);
        assert_eq!(open.unseen(), Some(Unseen::Long));
        assert_eq!(open.offers(), ["Keep planning"]);
        for sealed in [true, false] {
            for (text, may) in [
                ("Approve the plan", false),
                (" Approve the plan ", false),
                ("Keep planning", true),
                ("Leave the shop alone", true),
            ] {
                let act = answer(&open, text, sealed);
                assert_eq!(cli.journal.still_asks(&act).is_ok(), may, "{text}");
            }
        }
        // It fits, but an earlier version cuts it.
        let middle = format!("# Steps\n{}Delete the shop.", "- Read\n".repeat(100));
        let (cli, _) = asks("ExitPlanMode", json!({"plan": middle}));
        let open = shown(&cli);
        assert_eq!(open.words(), middle);
        let yes = |sealed| {
            let act = answer(&open, "Approve the plan", sealed);
            cli.journal.still_asks(&act)
        };
        assert_eq!((yes(true), yes(false)), (Ok(()), Err(UPDATE)));
    }

    /// It can come up between the check of a review and its yes.
    #[test]
    fn a_command_that_comes_after_the_check_stays_for_a_person() {
        let (cli, first) = command("cargo test");
        let seen = cli.journal.waiting();
        assert_eq!((seen.len(), seen[0].request), (1, first));
        assert!(seen[0].mark.is_some());
        let late = cli.journal.asks_for("Bash", json!({"command": "ls"}));
        let version = cli.journal.chat().yolo.version;
        cli.journal.enable_yolo(version, &seen).unwrap();
        let left: Vec<_> = cli
            .journal
            .chat()
            .pending
            .iter()
            .map(|one| one.id)
            .collect();
        assert_eq!(left, [late]);
    }

    #[test]
    fn yolo_needs_a_review_that_showed_every_waiting_command() {
        let yolo = |marks: &togle_session::geni_work::Marks| Act::Yolo {
            enabled: true,
            seals: marks
                .open
                .iter()
                .filter_map(|open| open.seal.clone())
                .collect(),
        };
        let (cli, _) = command("cargo test");
        let act = yolo(&cli.journal.marks());
        assert_eq!(cli.journal.still_asks(&act), Ok(()));
        cli.journal
            .asks_for("Bash", json!({"command": "rm -rf /work"}));
        assert_eq!(cli.journal.still_asks(&act), Err(CHANGED));
        let act = yolo(&cli.journal.marks());
        assert_eq!(cli.journal.still_asks(&act), Ok(()));
        cli.journal
            .asks_for("Bash", json!({"command": "ls a\u{200b}b"}));
        let act = yolo(&cli.journal.marks());
        assert_eq!(cli.journal.still_asks(&act), Err(PARTLY));
        for _ in 0..3 {
            cli.journal.asks_for("Bash", json!({"command": "ls"}));
        }
        assert!(cli.journal.marks().more);
    }
}
