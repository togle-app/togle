use crate::launcher::refresh::{Errand, Watch};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::settings::{Button, End, Line, Row},
    ui::Symbol,
    view::Look,
};
use togle_session::{Action, Reply, UpdateBlocker, UpdateTerminal};

/// What someone does about a terminal that an update waits for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// Asks before it closes.
    Review(CloseTerminal),
    Keep,
    Close,
}

#[derive(serde::Deserialize)]
struct StagedUpdate {
    pending: String,
    reason: String,
}

struct HostVersion {
    revision: String,
    update_review: bool,
    /// The copy of the data from before this version.
    earlier_data: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CloseTerminal {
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
    /// Asks for the version until it is known.
    asks: Watch,
    reads: Watch,
    review: Option<([u8; 16], Vec<UpdateBlocker>)>,
    open_sessions: Vec<UpdateBlocker>,
    confirm: Option<CloseTerminal>,
    /// The terminal that the host still closes.
    closing: Option<(Errand, CloseTerminal)>,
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
            self.asks.again();
            self.reads.again();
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

    /// What the sidebar says about an update that waits. It never takes focus
    /// from a terminal. Don't ask the host for session details until the
    /// person actually opens Settings.
    pub(crate) fn news(&mut self, ctx: &egui::Context) -> Option<&'static str> {
        self.check_record(ctx);
        let update = self.staged.as_ref()?;
        Some(if update.pending.is_empty() {
            "Check the update"
        } else {
            "Update ready"
        })
    }

    /// Asks the host what the Updates page shows. Only an open page does that.
    pub(crate) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.settle(client);
        self.check_record(ctx);
        let recent = Duration::from_secs(2);
        if self.version.is_none()
            && let Some(Ok(Reply::HostInfo {
                revision,
                update_review,
                earlier_data,
                ..
            })) = self.asks.look(client, recent, || Action::HostInfo)
        {
            self.version = Some(HostVersion {
                revision,
                update_review,
                earlier_data,
            });
        }
        let staged = self.staged.as_ref();
        let staged = staged.filter(|update| !update.pending.is_empty());
        let version = self.version.as_ref();
        let action = match staged {
            Some(_) if version.is_some_and(|version| version.update_review) => {
                Action::ReviewHostUpdate
            }
            Some(update) if update.reason == "Host has active sessions" => Action::List,
            _ => {
                self.reads.again();
                self.review = None;
                self.open_sessions.clear();
                return;
            }
        };
        if self.closing.is_some() {
            // What the host lists before it is done is old.
            return;
        }
        // The page keeps what it shows until the next answer is there.
        let Some(reply) = self.reads.read(client, recent, || action) else {
            return;
        };
        self.review = None;
        self.open_sessions.clear();
        match reply {
            Ok(Reply::HostUpdateReview { host, blockers }) => {
                self.review = Some((host, blockers));
            }
            Ok(Reply::Sessions(sessions)) => {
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
                    .collect()
            }
            _ => {}
        }
    }

    /// The version that runs, the one that waits and what it waits for.
    pub(crate) fn lines<K>(&self, safe: bool, of: impl Fn(Step) -> K) -> Vec<Line<'static, K>> {
        let short = |text: &str, most| text[..text.floor_char_boundary(most)].to_owned();
        let mut row = Row::new("Togle Native Dev");
        if let Some(version) = &self.version {
            let revision = short(&version.revision, 12);
            row = row.note(format!("Version {revision}"));
        }
        let copy = self.version.as_ref().and_then(|version| {
            let place = version.earlier_data.as_ref()?.display().to_string();
            Some(Row::new("Copy of your data from before this update").note(place))
        });
        let copy = copy.map(Line::from);
        let Some(update) = &self.staged else {
            let row = row.end(End::Symbol(Symbol::CheckCircle)).into();
            return std::iter::once(row).chain(copy).collect();
        };
        let waits = match short(&update.pending, 12) {
            next if next.is_empty() => Row::new("Check the update"),
            next => Row::new(format!("Update {next} ready")),
        };
        let sessions = !update.pending.is_empty() && update.reason == "Host has active sessions";
        let waits = if sessions {
            waits.note("Keep working. Togle can finish the update after your sessions close.")
        } else {
            waits.trouble(short(&update.reason, 200))
        };
        let mut lines: Vec<_> = std::iter::once(row.into()).chain(copy).collect();
        lines.push(waits.into());
        let (host, blockers) = self
            .review
            .as_ref()
            .map_or((None, &self.open_sessions), |(host, blockers)| {
                (Some(*host), blockers)
            });
        // Older hosts cannot check for unsent input and pending questions
        // when closing. They only show what waits.
        let host = host.filter(|_| safe && self.closing.is_none());
        for blocker in blockers {
            let folder = blocker.folder.as_ref();
            let folder = folder.map(|folder| folder.display().to_string());
            let notes: Vec<_> = blocker.reason.iter().chain(&folder).cloned().collect();
            let mut row = Row::new(&blocker.title).note(notes.join(" · "));
            if let (Some(host), Some(target)) = (host, blocker.terminal) {
                let close = Step::Review(CloseTerminal {
                    host,
                    target,
                    title: blocker.title.clone(),
                    folder: blocker.folder.clone(),
                });
                row = row.button(
                    Button::new(Look::Text, "Close terminal…", of(close))
                        .label(format!("Close terminal {}", blocker.title)),
                );
            }
            lines.push(row.into());
        }
        lines.extend(self.question(safe).map(|(terminal, available)| {
            let loss = "This ends the process and can lose unsaved terminal state. Other sessions stay open.";
            let mut words = vec![
                Line::Strong("Close terminal?".into()),
                Line::Text(terminal),
                Line::Small(loss.into()),
            ];
            if !available {
                let gone = "This terminal is no longer available to close.";
                words.push(Line::Problem(gone.into()));
            }
            words.push(Line::Buttons(vec![
                Button::new(Look::Plain, "Cancel", of(Step::Keep)),
                Button::new(Look::Danger, "Close terminal", of(Step::Close)).when(available),
            ]));
            Line::Review(words)
        }));
        lines.extend(self.closing.as_ref().map(|(_, terminal)| {
            let words = format!("Closing {}…", terminal.named());
            Line::Small(words)
        }));
        lines.extend(self.notice.clone().map(Line::Problem));
        lines
    }

    /// The terminal that someone wants to close, and whether it is still
    /// there.
    fn question(&self, safe: bool) -> Option<(String, bool)> {
        let confirm = self.confirm.as_ref()?;
        let available = safe
            && self.review.as_ref().is_some_and(|(host, blockers)| {
                let mut blockers = blockers.iter();
                *host == confirm.host && blockers.any(|item| item.terminal == Some(confirm.target))
            });
        Some((confirm.named(), available))
    }

    pub(crate) fn act(&mut self, ctx: &egui::Context, client: &mut Client, step: Step) {
        match step {
            Step::Review(terminal) => self.confirm = Some(terminal),
            Step::Keep => self.confirm = None,
            Step::Close => {
                let safe = client.supports_session_safe_updates();
                let available = self.question(safe).is_some_and(|(_, available)| available);
                let Some(confirm) = available.then(|| self.take_confirmed(ctx)).flatten() else {
                    return;
                };
                self.close(client, confirm);
            }
        }
    }

    /// Sends the terminal that someone confirmed, once.
    fn close(&mut self, client: &mut Client, terminal: CloseTerminal) {
        if self.closing.is_some() {
            return;
        }
        let (host, target) = (terminal.host, terminal.target);
        let sent = Errand::start(client, Action::StopUpdateTerminal { host, target });
        self.notice = None;
        self.closing = Some((sent, terminal));
        self.settle(client);
    }

    fn settle(&mut self, client: &Client) {
        let sent = self.closing.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        self.closing = None;
        self.notice = match reply {
            Ok(Reply::Ok) => None,
            Ok(Reply::Error(message)) => Some(message),
            _ => Some("Could not confirm the terminal closed. Review the current work.".into()),
        };
        self.checked = None;
        self.reads.again();
    }
}

impl CloseTerminal {
    fn named(&self) -> String {
        match &self.folder {
            Some(folder) => format!("{} in {}", self.title, folder.display()),
            None => self.title.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_closes_once_and_a_refusal_says_why() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("Someone types in it.".into())));
        let (mut client, _window) = host.client();
        let mut update = HostUpdate::default();
        let terminal = CloseTerminal {
            host: [1; 16],
            target: UpdateTerminal {
                session: 42,
                pid: 9,
            },
            title: "Shell".into(),
            folder: None,
        };
        for _ in 0..3 {
            update.close(&mut client, terminal.clone());
            assert!(update.closing.is_some() && update.notice.is_none());
        }
        host.hold(false);
        Held::until(|| {
            update.settle(&client);
            update.closing.is_none().then_some(())
        });
        assert_eq!(update.notice.as_deref(), Some("Someone types in it."));
        assert_eq!(host.asked(), ["StopUpdateTerminal"]);
    }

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
                update_review: true,
                earlier_data: None,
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
