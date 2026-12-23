//! Geni controls stay bound to the window's own connection. Only a reviewed
//! ticket is submitted, and only an explicit tap can leave the panel.
use super::{
    Action, Client, Density, Destination, Duration, Geni, Instant, Reply, assistant, egui, theme,
};
use assistant::work::{self, Go, Pick};
use togle_session::geni_work::{Place, Request, Response, Setting, Show};

impl Geni {
    pub(super) fn watch_progress(&mut self, client: &mut Client, folder: &str) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        if !self.open
            || !pending.watch
            || pending
                .watch_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(350))
        {
            return;
        }
        let Some(context) = pending.context.clone() else {
            return;
        };
        pending.watch_at = Some(Instant::now());
        let request = Request::Watch {
            ticket: pending.ticket.to_string(),
        };
        if let Ok(Reply::GeniWork(Response::Progress { progress })) =
            client.call(Action::GeniWork {
                context,
                folder: folder.into(),
                request,
            })
        {
            pending.progress = Some(progress);
        }
    }

    pub(super) fn poll_work(&mut self, ctx: &egui::Context, client: &mut Client, folder: &str) {
        let Some(context) = self.sorting_connection().map(str::to_owned) else {
            return;
        };
        if self.work.shown()
            && self.page_tab().is_some()
            && let Some(command) = self.work.location_request()
        {
            let result = match client.call(Action::GeniGoal {
                context: Some(context),
                command: command.clone(),
            }) {
                Ok(Reply::GeniGoal(reply)) => Ok(reply),
                Ok(Reply::Error(problem)) => Err(problem),
                _ => Err("Could not check that agent. Open the session list again.".into()),
            };
            self.work.located(&command, result);
            ctx.request_repaint_after(Duration::from_millis(300));
            return;
        }
        if self.pending.is_some() && !self.work.pending() {
            return;
        }
        let age = if self.work.shown() {
            Duration::from_secs(4)
        } else {
            Duration::from_secs(20)
        };
        let Some(request) = self.work.take_request(age) else {
            return;
        };
        match client.call(Action::GeniWork {
            context,
            folder: folder.into(),
            request,
        }) {
            Ok(Reply::GeniWork(reply)) => self.work.receive(reply),
            Ok(Reply::Error(problem)) => self.work.failed(problem),
            _ => self
                .work
                .failed("Connection interrupted. Check the session before trying again.".into()),
        }
        self.messages.settle(&self.work.take_settled());
        if let Some(text) = self.work.take_told() {
            self.completed = Some(text);
        }
        if let Some(setting) = self.work.take_setting()
            && !save_setting(ctx, setting)
        {
            self.completed = None;
            self.prompt_error = Some("Could not save the theme. Try again in Appearance.".into());
        }
        if self.work.pending() {
            ctx.request_repaint_after(Duration::from_millis(600));
        }
    }

    pub(super) fn show_work(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        host: &str,
    ) -> Option<Destination> {
        if let Some(link) = self.work.take_location() {
            return Some(Destination::Master(link));
        }
        let names = (self.assistant.name(), host);
        let pressed = self.work.show(ui, Density::Desktop, names);
        if self.work.ready_to_send() || pressed.is_some() || !self.work.shown() {
            ui.ctx().request_repaint();
        }
        match pressed? {
            Go::Session(target) => self.work.locate(target),
            Go::Show(link) => return self.follow_work(client, link),
        }
        None
    }

    pub(super) fn pick_work(&mut self, client: &mut Client, pick: Pick) -> Option<Destination> {
        if !self.open || !self.connected() || !self.work.available() || self.work.writing() {
            return None;
        }
        match pick {
            Pick::Draft(text) => {
                if self.draft.is_empty() && !self.draft.needs_review() {
                    self.draft.text = text;
                    self.take_focus = true;
                }
            }
            Pick::Review(review) if self.renew(assistant::OpenPage::Work) => {
                self.work.review(*review)
            }
            Pick::Show(show) if self.renew(assistant::OpenPage::Work) => {
                return self.follow_work(client, show);
            }
            _ => {}
        }
        None
    }

    /// Alerts name a host insight, never an instruction taken from its label.
    pub(super) fn open_insight(&mut self, client: &mut Client, id: &str) -> Option<Destination> {
        if !self.open
            || !self.connected()
            || !self.work.available()
            || self.work.writing()
            || !self.renew(assistant::OpenPage::Work)
        {
            return None;
        }
        match self.work.insight(id)? {
            Go::Session(target) => {
                // The page owns the lookup and can show a stale target error.
                self.work.session(target.clone());
                self.work.locate(target);
                None
            }
            Go::Show(show) => self.follow_work(client, show),
        }
    }

    fn follow_work(&mut self, client: &mut Client, show: Show) -> Option<Destination> {
        if self.work.follow(&show) {
            return None;
        }
        match &show {
            Show::Meeting { id } => {
                if matches!(client.call(Action::Meeting { id: *id }), Ok(Reply::Meeting(row)) if row.id == *id)
                {
                    return Some(Destination::Meeting(*id));
                }
                self.prompt_error = Some("This meeting is no longer available.".into());
                return None;
            }
            Show::Open {
                place: Place::NewMeeting,
                draft,
            } => {
                let title = draft
                    .as_deref()
                    .filter(|value| Show::drafted(Place::NewMeeting, value).is_some())
                    .unwrap_or_default();
                return Some(Destination::NewMeeting(title.trim().to_owned()));
            }
            Show::Open {
                place: Place::Calendars,
                ..
            } => return Some(Destination::Calendars),
            Show::Open {
                place: Place::Usage,
                ..
            } => return Some(Destination::Usage),
            _ => {}
        }
        if let Some((target, request)) = work::destination(&show) {
            return self.open_target(client, target, &request);
        }
        match show {
            Show::Open {
                place: Place::Connections | Place::AppUpdates,
                ..
            } => Some(Destination::AiConnection),
            Show::Open {
                place: Place::Devices | Place::Workers,
                ..
            } => Some(Destination::Devices),
            Show::Open {
                place:
                    place
                    @ (Place::Preferences | Place::Appearance | Place::AgentSettings | Place::Keys),
                ..
            } => Some(Destination::Preferences(place)),
            _ => {
                self.prompt_error = Some("This page is unavailable on this computer.".into());
                None
            }
        }
    }
}

fn save_setting(ctx: &egui::Context, setting: Setting) -> bool {
    let preference = match (setting.field.as_str(), setting.value.as_str()) {
        ("theme", "light") => egui::ThemePreference::Light,
        ("theme", "dark") => egui::ThemePreference::Dark,
        ("theme", "system") => egui::ThemePreference::System,
        _ => return false,
    };
    let Ok(root) = togle_native_host::dev_home() else {
        return false;
    };
    if theme::save_desktop_setting(&root.join("desktop-appearance"), &setting.value).is_err() {
        return false;
    }
    ctx.set_theme(preference);
    true
}
