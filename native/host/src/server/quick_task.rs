//! Link only a new Quick Task. Opening a bare CLI, replying, adding a shell
//! and assigning an existing task all use their own unchanged paths.
#[cfg(feature = "reach-setup")]
pub(super) mod paired;
mod start;
use super::Host;
use anyhow::{Context, Result, ensure};
use std::path::PathBuf;
use togle_session::{GroupChange, Reply};

impl Host {
    pub(super) fn queue_agent_task(
        &mut self,
        session: u64,
        pid: u32,
        text: String,
        image: Option<PathBuf>,
    ) -> Result<Reply> {
        let row = self.new_task_master(session, pid)?;
        let cli = self.cli.get(&session).context("The agent changed.")?;
        let title = task_title(&text);
        if let Some(path) = image {
            #[cfg(feature = "reach-setup")]
            {
                let image = crate::codex::images::selected(&path)?;
                cli.send_image(text, image.name().to_owned(), &image.bytes)?;
            }
            #[cfg(not(feature = "reach-setup"))]
            {
                let _ = path;
                anyhow::bail!("Build the desktop host with image support");
            }
        } else {
            cli.send(text, None, None)?;
        }
        // Once accepted, a storage error must never invite a duplicate send.
        Ok(self
            .link_new_task(row, title)
            .map(Reply::Task)
            .unwrap_or(Reply::Queued))
    }

    /// Gives a new agent and its task the first words of its message as their name.
    #[cfg(feature = "geni-api")]
    pub(super) fn name_new_task(&mut self, row: togle_session::Session, words: &str) {
        let _ = self.link_new_task(row, task_title(words));
    }

    fn new_task_master(&self, session: u64, pid: u32) -> Result<togle_session::Session> {
        self.ensure_job_idle(session)?;
        let cli = self
            .cli
            .get(&session)
            .context("The selected agent is unavailable.")?;
        let row = cli.live();
        ensure!(
            row.id == session
                && row.pid == pid
                && row.agent_item()
                && row.cli.is_some()
                && !row.ended,
            "The selected agent changed. Review it in Agents."
        );
        ensure!(
            self.workspace.task_for_agent(session).is_none(),
            "This session already has a task. Check its conversation before sending again."
        );
        let chat = cli.chat();
        ensure!(
            !chat.earlier && chat.queued.is_empty() && chat.messages.iter().all(|row| !row.user),
            "This agent already received a message. Check its conversation before sending again."
        );
        Ok(row)
    }

    fn link_new_task(
        &mut self,
        row: togle_session::Session,
        title: String,
    ) -> Result<togle_session::Task> {
        let session = row.id;
        let task = self.workspace.add_agent_task(session, title.clone())?;
        if let Ok(groups) = self.groups.read()
            && !groups.titles.contains_key(&session)
        {
            let version = groups.version;
            let _ = self.groups.change(
                version,
                GroupChange::Title {
                    session,
                    name: title,
                },
                &[row],
            );
        }
        Ok(task)
    }
}

fn task_title(text: &str) -> String {
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return "Review image".into();
    };
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if crate::credentials::contains_secret(&line)
        || line.contains(['\\', '/'])
        || line.chars().any(char::is_control)
    {
        return "Agent task".into();
    }
    let mut title = line.chars().take(100).collect::<String>();
    if line.len() > title.len() {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_titles_use_the_first_safe_line_only() {
        assert_eq!(
            task_title("  \nReview\tthe list\nPrivate details"),
            "Review the list"
        );
        assert_eq!(task_title(""), "Review image");
        for input in [
            "password=example",
            "Scan C:\\work\\private",
            "See /home/other",
            "API_KEY: example",
        ] {
            assert_eq!(task_title(input), "Agent task");
        }
        assert_eq!(task_title(&"é".repeat(135)).chars().count(), 101);
    }
}
