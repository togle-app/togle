//! Task shortcuts follow the user's choice. Direct Agent, Task, and Geni
//! controls always keep their explicit destinations.
use super::{Launcher, Page};
use anyhow::{Result, bail};
use eframe::egui;
use std::path::Path;
use togle_native_terminal::theme;
use togle_session::{Action, Reply, Task};
#[cfg(any(windows, target_os = "linux", test))]
use togle_session::{Attention, AttentionId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    Chat,
    #[default]
    Terminal,
}

impl View {
    fn read(path: &Path) -> Self {
        match std::fs::read_to_string(path).as_deref().map(str::trim) {
            Ok("chat") => Self::Chat,
            _ => Self::Terminal,
        }
    }

    fn save(self, path: &Path) -> std::io::Result<()> {
        theme::save_desktop_setting(
            path,
            match self {
                Self::Chat => "chat",
                Self::Terminal => "terminal",
            },
        )
    }
}

fn preference_file() -> Option<std::path::PathBuf> {
    togle_native_host::dev_home()
        .ok()
        .map(|path| path.join("desktop-task-shortcuts"))
}

#[derive(Default)]
pub(super) struct Shortcuts {
    view: View,
    save_error: bool,
    #[cfg(any(windows, target_os = "linux"))]
    notice: Notice,
}

impl Shortcuts {
    pub(super) fn load() -> Self {
        Self {
            view: preference_file()
                .as_deref()
                .map(View::read)
                .unwrap_or_default(),
            ..Self::default()
        }
    }

    pub(super) fn settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Task shortcuts open in");
            for (view, label) in [(View::Chat, "Chat"), (View::Terminal, "Terminal")] {
                if ui.selectable_label(self.view == view, label).clicked() && self.view != view {
                    self.save_error =
                        !preference_file().is_some_and(|path| view.save(&path).is_ok());
                    if !self.save_error {
                        self.view = view;
                    }
                }
            }
        });
        ui.weak("Open task shortcuts in Chat under Tasks or in Terminal under Agents.");
        if self.save_error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Could not save the task shortcut setting.",
            );
        }
    }
}

// Windows and Linux publish a single grouped notification on an increase
// in unread count. A same-count substitution must never retarget a click.
#[cfg(any(windows, target_os = "linux", test))]
#[derive(Default)]
struct Notice {
    unread: usize,
    target: Option<AttentionId>,
}

#[cfg(any(windows, target_os = "linux", test))]
impl Notice {
    fn observe(&mut self, alerts: &[Attention]) -> Option<AttentionId> {
        let mut unseen = alerts.iter().filter(|alert| alert.unread);
        let single = unseen.next().map(|alert| alert.id);
        let count = usize::from(single.is_some()) + unseen.count();
        if count == 1 && self.unread == 0 {
            self.target = single;
        } else if count != 1 || self.target != single {
            self.target = None;
        }
        self.unread = count;
        self.target
    }
}

fn linked_task(tasks: &[Task], session: u64, expected: Option<u64>) -> Option<u64> {
    let mut matches = tasks.iter().filter(|task| {
        !task.done
            && match expected {
                Some(id) => task.id == id && task.sessions == [session],
                None => task.sessions.contains(&session),
            }
    });
    let found = matches.next()?;
    matches.next().is_none().then_some(found.id)
}

impl Launcher {
    fn open_task_chat(&mut self, session: u64, expected: Option<u64>) -> Result<()> {
        let Reply::Tasks(tasks) = self.client.call(Action::Tasks)? else {
            bail!("Could not refresh tasks.")
        };
        let Some(id) = linked_task(&tasks, session, expected) else {
            bail!("Check the task link in Agents.")
        };
        self.suspend_local();
        self.tasks.open_agent_task(tasks, id, session);
        self.page = Page::Tasks;
        Ok(())
    }

    pub(super) fn open_delivered_remote(
        &mut self,
        device: String,
        task: String,
        receipt: crate::quick_task::PairedReceipt,
    ) {
        use crate::quick_task::PairedReceipt;
        self.suspend_local();
        self.error = None;
        match receipt {
            PairedReceipt::Linked { id, scope } if self.shortcuts.view == View::Chat => {
                self.tasks.open_created_shared(device, scope, id, task);
                self.page = Page::Tasks;
            }
            other => {
                self.paired.reveal(&mut self.client, device, task);
                if other == PairedReceipt::Missing {
                    self.error=Some("Message queued. The paired computer did not confirm the task link. Check Tasks before sending again.".into());
                }
            }
        }
    }

    pub(super) fn open_created_task(&mut self, id: u64, pid: u32, task: Option<u64>) -> Result<()> {
        let Some(task) = task else {
            let _ = self.show_delivered(id, pid, true);
            bail!(
                "Message queued. Could not save the new task link. Check Agents before sending again."
            );
        };
        if self.shortcuts.view == View::Terminal {
            return self.show_delivered(id, pid, true);
        }
        self.refresh()?;
        if !self
            .sessions
            .iter()
            .any(|row| row.id == id && row.pid == pid && row.agent_item() && row.cli.is_some())
        {
            bail!("The agent changed. Check Tasks for the queued message.");
        }
        self.open_task_chat(id, Some(task))
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn notification(&mut self, ctx: &egui::Context, clicked: bool) {
        let previous = self.shortcuts.notice.target;
        let target = self.shortcuts.notice.observe(self.geni.attention());
        if !clicked {
            return;
        }
        // Ambiguous, stale and unlinked notices still open the full list.
        if let Some(review) = target
            && previous == Some(review)
            && self.reload_blocker(ctx).is_none()
            && self.waiting_task(review).is_ok()
        {
            self.geni.reveal_destination(ctx);
        } else {
            self.geni.open = true;
        }
        ctx.request_repaint();
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn waiting_task(&mut self, review: AttentionId) -> Result<()> {
        self.refresh()?;
        if !self.sessions.iter().any(|row| {
            row.id == review.session && row.agent_item() && row.cli.is_some() && !row.ended
        }) || !matches!(self.client.call(Action::Attention)?,Reply::Attention(alerts) if alerts.iter().filter(|a|a.unread).map(|a|a.id).eq([review]))
        {
            bail!("This request changed.");
        }
        match self.shortcuts.view {
            View::Chat => self.open_task_chat(review.session, None),
            View::Terminal => {
                self.open_geni_review(review)?;
                self.page = Page::Agents;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_default_to_terminal_and_survive_restart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("shortcuts");
        assert_eq!(View::read(&path), View::Terminal);
        for view in [View::Chat, View::Terminal] {
            view.save(&path)?;
            assert_eq!(View::read(&path), view);
        }
        std::fs::write(&path, "broken")?;
        assert_eq!(View::read(&path), View::Terminal);
        Ok(())
    }

    #[test]
    fn a_grouped_or_replaced_notice_never_picks_a_different_master() {
        let mut pending = Notice::default();
        let alert = |session, request| Attention {
            id: AttentionId { session, request },
            label: String::new(),
            provider: None,
            question: false,
            unread: true,
        };
        let one = alert(12, 5);
        assert_eq!(pending.observe(std::slice::from_ref(&one)), Some(one.id));
        assert_eq!(pending.observe(&[alert(12, 6)]), None);
        assert_eq!(pending.observe(&[alert(12, 6)]), None);
        assert_eq!(pending.observe(&[alert(12, 6), alert(91, 7)]), None);
        assert_eq!(pending.observe(&[alert(91, 7)]), None);
        assert_eq!(pending.observe(&[]), None);
        assert_eq!(pending.observe(&[alert(18, 2)]), Some(alert(18, 2).id));
    }

    #[test]
    fn shortcuts_only_reveal_the_exact_link() {
        let task = |id, sessions, done| Task {
            id,
            version: 1,
            title: String::new(),
            notes: String::new(),
            done,
            updated_at: None,
            sessions,
            links_version: Some(1),
        };
        let tasks = [
            task(1, vec![89], true),
            task(2, vec![3, 89], false),
            task(3, vec![89], false),
        ];
        assert_eq!(linked_task(&tasks, 89, None), None);
        assert_eq!(linked_task(&tasks, 3, None), Some(2));
        assert_eq!(linked_task(&tasks, 89, Some(2)), None);
        assert_eq!(linked_task(&tasks, 89, Some(3)), Some(3));
        assert_eq!(linked_task(&tasks, 2, Some(3)), None);
        assert_eq!(linked_task(&tasks, 89, Some(1)), None);
    }
}
