use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Answer, Answers, Density, dialog,
    page::{ButtonStyle, Words},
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
    pub(crate) record_path: Option<std::path::PathBuf>,
    version: Option<HostVersion>,
    staged: Option<StagedUpdate>,
    checked: Option<Instant>,
    review: Option<([u8; 16], Vec<UpdateBlocker>)>,
    open_sessions: Vec<UpdateBlocker>,
    confirm: Option<CloseTerminal>,
    notice: Option<String>,
}

impl HostUpdate {
    pub(crate) fn reset(&mut self) {
        *self = Self {
            record_path: self.record_path.take(),
            ..Self::default()
        };
    }

    fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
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
        let Some(path) = self.record_path.clone().or_else(|| {
            std::env::var_os("TOGLE_NATIVE_HOST_UPDATE_RECORD").map(std::path::PathBuf::from)
        }) else {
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
            self.confirm = None;
            self.notice = None;
        }
        self.staged = staged;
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
                })
                .collect();
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, client: &mut Client) {
        self.refresh(ui.ctx(), client);
        if let Some(version) = &self.version {
            let short = &version.revision[..version.revision.floor_char_boundary(12)];
            ui.small(format!("Host {short} · Protocol {}", version.protocol));
        }
        let Some(update) = &self.staged else {
            return;
        };
        if update.pending.is_empty() {
            ui.label("Host update needs attention");
        } else {
            let short = &update.pending[..update.pending.floor_char_boundary(12)];
            ui.label(format!("Host update {short} staged"));
        }
        ui.small(&update.reason[..update.reason.floor_char_boundary(200)]);
        let (host, blockers) = self
            .review
            .as_ref()
            .map_or((None, self.open_sessions.as_slice()), |(host, blockers)| {
                (Some(*host), blockers.as_slice())
            });
        if !blockers.is_empty() {
            if host.is_none() {
                ui.small("Open sessions");
            }
            egui::ScrollArea::vertical()
                .id_salt("host-update-work")
                .max_height(175.0)
                .show(ui, |ui| {
                    for blocker in blockers {
                        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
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
                                    if let Some(folder) = &blocker.folder {
                                        let location = folder.display().to_string();
                                        ui.add(
                                            egui::Label::new(egui::RichText::new(&location).weak())
                                                .truncate(),
                                        )
                                        .on_hover_text(location);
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
    }

    fn confirm_close(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(confirm) = &self.confirm else {
            return;
        };
        let available = self.review.as_ref().is_some_and(|(host, blockers)| {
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
            let loss = "Running commands and unsent input in this terminal will be lost.";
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
        } else if close && let Some(confirm) = self.confirm.take() {
            self.notice = match client.call(Action::StopUpdateTerminal {
                host: confirm.host,
                target: confirm.target,
            }) {
                Ok(Reply::Ok) => None,
                Ok(Reply::Error(message)) => Some(message),
                _ => Some("Could not confirm the terminal closed. Review the current work.".into()),
            };
            self.checked = None;
        }
    }
}
