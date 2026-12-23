//! The phone asks only the computer that issued the current Geni grant.
//! A late answer or a connection failure never resends a reviewed action.
use super::{Command, DeviceGeniScope, Duration, Panel, Request, TOUCH, Ui};
use togle_native_terminal::ui::assistant::work::{self, Go, Pick};
use togle_session::geni_work::{Request as Read, Response, Show};

impl Panel {
    pub(super) fn work_reply(
        &mut self,
        desktop: &str,
        scope: &DeviceGeniScope,
        request: &Read,
        result: Result<Response, String>,
    ) {
        if !self.work.available()
            || self.live_host() != Some(desktop)
            || self.live_scope.as_ref() != Some(scope)
            || self.skill_scope.as_ref() != Some(scope)
        {
            return;
        }
        if let Read::Watch { ticket } = request {
            if self.ticket.as_ref() == Some(ticket) {
                self.watch_next = false;
                if let Ok(Response::Progress { progress }) = result {
                    self.progress = Some(progress);
                }
            }
            return;
        }
        if !self.work.expects(request) {
            return;
        }
        match result {
            Ok(reply) => self.work.receive(reply),
            Err(problem) => self.work.failed(problem),
        }
        self.messages.settle(&self.work.take_settled());
        let text = self.work.take_told();
        if self.work.take_setting().is_some() {
            // Only the desktop's own window can change its appearance.
            self.error = Some("Change the setting on the computer that runs Geni.".into());
        } else if text.is_some() {
            self.completed = text;
        }
    }

    pub(super) fn work_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working || !self.allowed(desktop, &scope) {
            return None;
        }
        let age = if self.work.shown() {
            Duration::from_secs(4)
        } else {
            Duration::from_secs(20)
        };
        let request = self.work.take_request(age)?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Work { scope, request },
        ))
    }

    pub(super) fn work_page(
        &mut self,
        ui: &mut Ui,
        host: &str,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if !self.allowed(desktop, &scope) {
            return None;
        }
        if !working && let Some(link) = self.work.take_location() {
            return Some(Command::Master(desktop.to_owned(), link));
        }
        let names = (self.assistant.name(), host);
        match self.work.show(ui, TOUCH, names) {
            Some(Go::Session(target)) => self.work.locate(target),
            Some(Go::Show(link)) => {
                self.follow_work(scope, link);
                return None;
            }
            None => {}
        }
        if !working && let Some(command) = self.work.location_request() {
            return Some(Command::Request(
                desktop.to_owned(),
                Request::Goal { scope, command },
            ));
        }
        if !self.work.pending()
            && ui.input(|input| input.pointer.any_down() || input.pointer.any_released())
        {
            return None;
        }
        self.work_request(desktop, scope, working)
    }

    pub(super) fn pick_work(&mut self, scope: DeviceGeniScope, pick: Pick) {
        self.pending_send = None;
        self.pending_page = None;
        self.pending_review = None;
        self.shortcuts = false;
        match pick {
            Pick::Draft(text) if self.draft.is_empty() && !self.draft.needs_review() => {
                self.draft.text = text;
            }
            Pick::Review(review) => self.work.review(*review),
            Pick::Show(link) => self.follow_work(scope, link),
            _ => {}
        }
    }

    fn follow_work(&mut self, scope: DeviceGeniScope, link: Show) {
        if self.work.follow(&link) {
            return;
        }
        if let Some((target, request)) = work::destination(&link) {
            self.open_target(scope, target, &request);
        } else {
            self.error = Some("Open this page on the computer that runs Geni.".into());
        }
    }
}
