use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Answer, Answers, Density, dialog,
    page::{ButtonStyle, SmallStyle, Words, small_button},
};
use togle_session::{Action, Reply, UpdateBlocker, UpdateTerminal};

#[derive(serde::Deserialize)]
struct StagedUpdate {
    pending: String,
    reason: String,
}

struct HostVersion {
    revision: String,
    protocol: u16,
    update_review: bool,
}

struct CloseTerminal {
    host: [u8; 16],
    target: UpdateTerminal,
    title: String,
    folder: Option<std::path::PathBuf>,
}

#[derive(Default)]
pub(crate) struct HostUpdate {
    record_path: Option<std::path::PathBuf>,
    version: Option<HostVersion>,
    staged: Option<StagedUpdate>,
    checked: Option<Instant>,
    reviewed: Option<Instant>,
    review: Option<([u8; 16], Vec<UpdateBlocker>)>,
    open_sessions: Vec<UpdateBlocker>,
    confirm: Option<CloseTerminal>,
    notice: Option<String>,
}

impl HostUpdate {
    pub(crate) fn new(record: Option<std::path::PathBuf>) -> Self {
        Self {
            record_path: record.or_else(|| {
                std::env::var_os("TOGLE_NATIVE_HOST_UPDATE_RECORD").map(std::path::PathBuf::from)
            }),
            ..Self::default()
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self {
            record_path: self.record_path.take(),
            ..Self::default()
        };
    }

    fn check_record(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.record_path else {
            return;
        };
        let interval = Duration::from_secs(2);
        ctx.request_repaint_after(interval);
        if self.checked.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.checked = Some(Instant::now());
        let staged: Option<StagedUpdate> = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|update: &StagedUpdate| !update.reason.is_empty());
        if self.staged.as_ref().map(|update| &update.pending)
            != staged.as_ref().map(|update| &update.pending)
        {
            self.version = None;
            self.confirm = None;
            self.notice = None;
            self.reviewed = None;
            self.review = None;
            self.open_sessions.clear();
        }
        self.staged = staged;
    }

    fn take_confirmed(&mut self, ctx: &egui::Context) -> Option<CloseTerminal> {
        // The update can be withdrawn or superseded between two frames.
        // Recheck before using a confirmation made for an earlier release.
        self.checked = None;
        self.check_record(ctx);
        self.confirm.take()
    }

    /// An update never takes focus from a terminal. Don't ask the host for
    /// session details until the person actually opens Settings.
    pub(crate) fn indicator(&mut self, ui: &mut egui::Ui) -> bool {
        self.check_record(ui.ctx());
        let Some(update) = &self.staged else {
            return false;
        };
        let label = if update.pending.is_empty() {
            "Check terminal update"
        } else {
            "Terminal update ready"
        };
        let pressed = small_button(ui, Density::Desktop, label, SmallStyle::Plain, true)
            .on_hover_text("Review the update in Settings. Open terminals stay connected.")
            .clicked();
        ui.add_space(6.);
        pressed
    }

    fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.check_record(ctx);
        if self.staged.is_none()
            || self
                .reviewed
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.reviewed = Some(Instant::now());
        if self.version.is_none()
            && let Ok(Reply::HostInfo {
                revision,
                protocol,
                update_review,
                ..
            }) = client.call(Action::HostInfo)
        {
            self.version = Some(HostVersion {
                revision,
                protocol,
                update_review,
            });
        }
        self.review = None;
        self.open_sessions.clear();
        let Some(update) = self
            .staged
            .as_ref()
            .filter(|update| !update.pending.is_empty())
        else {
            return;
        };
        if self
            .version
            .as_ref()
            .is_some_and(|version| version.update_review)
        {
            if let Ok(Reply::HostUpdateReview { host, blockers }) =
                client.call(Action::ReviewHostUpdate)
            {
                self.review = Some((host, blockers));
            }
        } else if update.reason == "Host has active sessions"
            && let Ok(Reply::Sessions(sessions)) = client.call(Action::List)
        {
            self.open_sessions = sessions
                .into_iter()
                .filter(|session| !session.ended)
                .map(|session| UpdateBlocker {
                    title: session
                        .label
                        .unwrap_or_else(|| format!("Session {}", session.id)),
                    folder: Some(session.folder),
                    terminal: None,
                    reason: None,
                })
                .collect();
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, client: &mut Client) {
        self.refresh(ui.ctx(), client);
        let Some(update) = &self.staged else {
            return;
        };
        let title = if update.pending.is_empty() {
            "Check terminal update"
        } else {
            "Terminal update ready"
        };
        let heading = ui.heading(title);
        if let Some(version) = &self.version {
            let short = &version.revision[..version.revision.floor_char_boundary(12)];
            let next = &update.pending[..update.pending.floor_char_boundary(12)];
            heading.on_hover_text(format!(
                "Host {short} · Protocol {}\nUpdate {next}",
                version.protocol
            ));
        }
        if !update.pending.is_empty() && update.reason == "Host has active sessions" {
            Words::Note.show(
                ui,
                Density::Desktop,
                "Keep working. Togle can finish the update after your sessions close.",
            );
        } else {
            ui.small(&update.reason[..update.reason.floor_char_boundary(200)]);
        }
        let (host, blockers) = self
            .review
            .as_ref()
            .map_or((None, self.open_sessions.as_slice()), |(host, blockers)| {
                (Some(*host), blockers.as_slice())
            });
        if !blockers.is_empty() {
            // Older hosts cannot check for unsent input and pending questions
            // when closing. Only expose review there, never a destructive action.
            let host = host.filter(|_| client.supports_session_safe_updates());
            egui::ScrollArea::vertical()
                .id_salt("host-update-work")
                .max_height(175.0)
                .show(ui, |ui| {
                    for blocker in blockers {
                        let row = egui::vec2(ui.available_width(), 46.);
                        ui.allocate_ui_with_layout(
                            row,
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if let (Some(host), Some(target)) = (host, blocker.terminal)
                                    && ui.button("Close terminal…").clicked()
                                {
                                    self.confirm = Some(CloseTerminal {
                                        host,
                                        target,
                                        title: blocker.title.clone(),
                                        folder: blocker.folder.clone(),
                                    });
                                }
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(&blocker.title).truncate())
                                        .on_hover_text(&blocker.title);
                                    let folder = blocker
                                        .folder
                                        .as_ref()
                                        .map(|path| path.display().to_string());
                                    if let Some(note) = blocker.reason.as_ref().or(folder.as_ref())
                                    {
                                        let hover = match (&blocker.reason, &folder) {
                                            (Some(reason), Some(folder)) => {
                                                format!("{reason}\n{folder}")
                                            }
                                            _ => note.clone(),
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(note).small().weak(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(hover);
                                    }
                                });
                            },
                        );
                    }
                });
        }
        if let Some(notice) = &self.notice {
            ui.label(notice);
        }
        self.confirm_close(ui.ctx(), client);
        ui.add_space(8.);
        ui.separator();
    }

    fn confirm_close(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(confirm) = &self.confirm else {
            return;
        };
        let available = client.supports_session_safe_updates()
            && self.review.as_ref().is_some_and(|(host, blockers)| {
                *host == confirm.host
                    && blockers
                        .iter()
                        .any(|item| item.terminal == Some(confirm.target))
            });
        let density = Density::Desktop;
        let id = egui::Id::new("close-terminal-for-update");
        let response = dialog(ctx, id, density, |ui| {
            Words::Title.show(ui, density, "Close terminal?");
            Words::Body.show(ui, density, &confirm.title);
            if let Some(folder) = &confirm.folder {
                Words::Small.show(ui, density, folder.display().to_string());
            }
            let loss = "This ends the process and can lose unsaved terminal state. Other sessions stay open.";
            Words::Note.show(ui, density, loss);
            if !available {
                let gone = "This terminal is no longer available to close.";
                Words::Note.show(ui, density, gone);
            }
            let answers = Answers::new("Close terminal", ButtonStyle::Danger);
            answers.enabled(available).show(ui, density)
        });
        let cancel = response.inner == Some(Answer::Cancel);
        let close = response.inner == Some(Answer::Confirm);
        if cancel || response.should_close() {
            self.confirm = None;
        } else if close
            && available
            && let Some(confirm) = self.take_confirmed(ctx)
        {
            self.notice = match client.call(Action::StopUpdateTerminal {
                host: confirm.host,
                target: confirm.target,
            }) {
                Ok(Reply::Ok) => None,
                Ok(Reply::Error(message)) => Some(message),
                _ => Some("Could not confirm the terminal closed. Review the current work.".into()),
            };
            self.checked = None;
            self.reviewed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_reviewed_release_can_use_a_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("revision.json");
        let ctx = egui::Context::default();
        let record = |pending: &str| {
            let json = serde_json::json!({"pending":pending, "reason":"Host has active sessions"});
            std::fs::write(&path, json.to_string()).unwrap();
        };
        let target = UpdateTerminal {
            session: 42,
            pid: 9,
        };
        for next in [Some("A"), Some("B"), None] {
            record("A");
            let mut update = HostUpdate::new(Some(path.clone()));
            update.check_record(&ctx);
            update.version = Some(HostVersion {
                revision: "old".into(),
                protocol: 1,
                update_review: true,
            });
            update.review = Some((
                [1; 16],
                vec![UpdateBlocker {
                    title: "Shell".into(),
                    folder: None,
                    terminal: Some(target),
                    reason: None,
                }],
            ));
            update.confirm = Some(CloseTerminal {
                host: [1; 16],
                target,
                title: "Shell".into(),
                folder: None,
            });
            match next {
                Some(id) => record(id),
                None => std::fs::remove_file(&path).unwrap(),
            }
            assert_eq!(update.take_confirmed(&ctx).is_some(), next == Some("A"));
            assert!(update.take_confirmed(&ctx).is_none());
            assert_eq!(update.review.is_some(), next == Some("A"));
            assert_eq!(update.version.is_some(), next == Some("A"));
        }
    }
}
