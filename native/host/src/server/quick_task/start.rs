//! One step from a task to an agent that works on it: open the agent, leave
//! its words, link the task. The words wait until the agent takes them, so a
//! sign-in or a question about the folder never loses them.
use super::{Host, task_title};
use crate::cli::{Journal, prompt};
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;
use togle_session::{
    AgentStart, AgentStarted, FromDevice, GroupChange, Reply, Session, TITLE_LENGTH, Task,
    collab::Party, quote::fits_reply,
};

const PICTURES: usize = 4;

impl Host {
    /// `sender` is the session whose agent asks for it. Without one a person
    /// does.
    pub(in crate::server) fn start_agent_task(
        &mut self,
        start: AgentStart,
        sender: Option<Party>,
    ) -> Result<Reply> {
        self.start_agent_for(Vec::new(), start, sender)
    }

    /// The same for paired devices. They need their right until the agent has
    /// its words.
    pub(in crate::server) fn start_agent_for(
        &mut self,
        devices: Vec<FromDevice>,
        start: AgentStart,
        sender: Option<Party>,
    ) -> Result<Reply> {
        let title = check(&start)?;
        let provider = start.provider;
        ensure!(start.folder.is_absolute(), "Name the folder in full.");
        ensure!(start.folder.is_dir(), "That folder is not there.");
        if let Some(id) = start.task {
            self.open_task(id)?;
        }
        let program = crate::local::executable(provider)
            .with_context(|| format!("{} is not installed on this computer.", provider.label()))?;
        let id = match start.profile {
            Some(id) => id,
            None => {
                self.local_setup()?
                    .profiles
                    .into_iter()
                    .find(|profile| profile.provider == provider)
                    .with_context(|| format!("Add a {} account in Togle first.", provider.label()))?
                    .id
            }
        };
        let profile = crate::local::profile(provider, &id)?;
        let Reply::Started(row) = self.launch_agent(profile, program, start.folder, start.asks)?
        else {
            anyhow::bail!("Could not open the agent.");
        };
        let cli = self.cli.get(&row.id).context("The agent changed.")?;
        // The agent is open. From here on nothing may look like a start that
        // failed, or the person starts it a second time.
        let problem = first_words(cli, devices, start.text, &start.pictures, sender)
            .err()
            .map(|error| error.to_string());
        let task = match start.task {
            _ if problem.is_some() => None,
            Some(id) => self.join_task(id, &row, title.clone()).ok(),
            None => self
                .link_new_task(row.clone(), title.clone(), start.account)
                .ok(),
        };
        Ok(Reply::AgentStarted(Box::new(AgentStarted {
            session: row,
            title,
            task,
            problem,
        })))
    }

    fn open_task(&self, id: u64) -> Result<Task> {
        self.workspace
            .tasks()
            .into_iter()
            .find(|task| task.id == id && !task.done)
            .context("This task is no longer open. Look at it in Tasks.")
    }

    fn join_task(&mut self, id: u64, row: &Session, title: String) -> Result<Task> {
        let task = self.open_task(id)?;
        let task =
            self.workspace
                .link_session(id, task.version, task.links_version, row.id, true)?;
        if let Ok(groups) = self.groups.read() {
            let version = groups.version;
            let change = GroupChange::Title {
                session: row.id,
                name: title,
            };
            let _ = self
                .groups
                .change(version, change, std::slice::from_ref(row));
        }
        Ok(task)
    }
}

/// Returns the title of the session. Says what is wrong before any program
/// starts.
fn check(start: &AgentStart) -> Result<String> {
    ensure!(
        !start.text.trim().is_empty() || !start.pictures.is_empty(),
        "Say what the task is."
    );
    ensure!(
        fits_reply(&start.text),
        "That task is too long. Put it in a file and say where it is."
    );
    prompt::validate_reply(&start.text)?;
    ensure!(
        start.pictures.len() <= PICTURES,
        "Attach up to four images per message"
    );
    let title: String = start
        .title
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|letter| !letter.is_control())
        .take(TITLE_LENGTH)
        .collect();
    Ok(if title.is_empty() {
        task_title(&start.text)
    } else {
        title
    })
}

/// `sender` is the session whose agent started this one.
fn first_words(
    cli: &Journal,
    devices: Vec<FromDevice>,
    text: String,
    pictures: &[PathBuf],
    sender: Option<Party>,
) -> Result<()> {
    if pictures.is_empty() {
        return cli.begin(devices, text, None, sender);
    }
    let version = cli.chat().draft.version;
    let mut draft = cli.draft(text.clone(), None, version)?;
    for picture in pictures {
        draft = cli.attach_image(picture, draft.version)?;
    }
    cli.begin(devices, text, Some(draft.version), sender)
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Provider;

    fn start(text: &str) -> AgentStart {
        AgentStart {
            provider: Provider::Claude,
            profile: None,
            folder: "project".into(),
            text: text.into(),
            title: None,
            pictures: Vec::new(),
            task: None,
            asks: false,
            account: None,
        }
    }

    #[test]
    fn a_task_is_checked_before_an_agent_opens() {
        for (text, problem) in [
            (" \n", "Say what the task is."),
            ("/clear", "Use Terminal for commands and control keys"),
            (
                &"a".repeat(4001),
                "That task is too long. Put it in a file and say where it is.",
            ),
        ] {
            assert_eq!(check(&start(text)).unwrap_err().to_string(), problem);
        }
        let mut pictures = start("");
        pictures.pictures = vec!["a.png".into(); 4];
        assert_eq!(check(&pictures).unwrap(), "Review image");
        pictures.pictures.push("b.png".into());
        assert!(check(&pictures).is_err());
    }

    #[test]
    fn a_given_title_stays_one_short_line() {
        let mut named = start("Fix the test\nIt fails on Windows.");
        assert_eq!(check(&named).unwrap(), "Fix the test");
        named.title = Some("  Weekly\n report\u{7} ".into());
        assert_eq!(check(&named).unwrap(), "Weekly report");
        named.title = Some("é".repeat(300));
        assert_eq!(check(&named).unwrap().chars().count(), TITLE_LENGTH);
        named.title = Some(" ".into());
        assert_eq!(check(&named).unwrap(), "Fix the test");
    }
}
