//! Only an explicit send or review tap can send a request or open a master.
//! The paired desktop answers every submitted question.
use super::super::agents::Agents;
use super::{Command, DeviceGeniScope, Panel, Request, TOUCH, margins};
use assistant::{AvailableCommands, Menu, OpenPage, SettingsHost, SettingsLink, Shortcut, Skills};
use eframe::egui::{Frame, Id, Margin, TopBottomPanel, Ui};
use togle_native_terminal::ui::{MessageAction, MessageComposer, assistant, take_back};
use togle_session::{Service, geni_workspace::Target, schedules::chat::Others};

/// What the person did in the composer or its list.
enum Entry {
    Send,
    Stop,
    Open(Target, String),
}

enum Picked {
    Schedule(String),
    Work(assistant::work::Pick),
}

pub(super) struct PendingSend {
    schedule: Option<String>,
    host: String,
    scope: DeviceGeniScope,
    text: String,
}

impl Panel {
    /// One press can wait for a read already on the wire. It belongs only
    /// to this foreground desktop, verified grant, model and exact draft.
    fn send_ready(
        &mut self,
        desktop: &str,
        scope: &DeviceGeniScope,
        pressed: bool,
        working: bool,
    ) -> bool {
        if self.draft.needs_review() {
            self.pending_send = None;
            return false;
        }
        if pressed {
            self.pending_review = None;
            self.pending_send = Some(PendingSend {
                schedule: self.messages.schedule_ticket().map(str::to_owned),
                host: desktop.to_owned(),
                scope: scope.clone(),
                text: self.draft.text.clone(),
            });
        }
        if self.pending_send.as_ref().is_some_and(|pending| {
            pending.schedule.as_deref() != self.messages.schedule_ticket()
                || pending.text != self.draft.text
                || pending.host != desktop
                || pending.scope != *scope
                || self.notice_host() != Some(desktop)
                || self.live_scope.as_ref() != Some(scope)
        }) {
            self.pending_send = None;
        }
        !working && self.pending_send.take().is_some()
    }

    fn page_shown(&self, page: OpenPage) -> bool {
        match page {
            OpenPage::Settings => self.assistant.shown(),
            OpenPage::Skills => self.skills.shown(),
            OpenPage::Models => self.models.shown(),
            OpenPage::Checks => self.checks.shown(),
            OpenPage::Goals => self.goals.shown(),
            OpenPage::Work => self.work.shown(),
            OpenPage::Setup => self.setup.shown(),
        }
    }

    /// A page of the assistant covers the conversation.
    pub(super) fn covered(&self) -> bool {
        OpenPage::ALL.into_iter().any(|page| self.page_shown(page))
    }

    pub(super) fn connected(
        &mut self,
        ui: &mut Ui,
        agents: &Agents,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        let mut pages = std::mem::take(&mut self.pages);
        pages.update(|page| self.page_shown(page));
        let top = pages.top();
        self.pages = pages;
        if let Some(page) = top {
            ui.reset_style();
            return self.page(ui, page, agents, desktop, scope, working);
        }
        if self.draft.needs_review() {
            margins(ui, |ui| {
                ui.reset_style();
                self.draft.review(ui, TOUCH, true);
            });
            return None;
        }
        self.chat(ui, agents, desktop, scope, working)
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        page: OpenPage,
        agents: &Agents,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        let host = agents.host(desktop).name;
        match page {
            // The caller draws it, because it needs every computer.
            OpenPage::Setup => None,
            OpenPage::Settings => self.settings(ui, host, desktop, scope, working),
            OpenPage::Work => self.work_page(ui, host, desktop, scope, working),
            OpenPage::Checks => {
                self.checks.show(ui, TOUCH, host, None);
                self.check_request(desktop, scope, working)
            }
            OpenPage::Models => {
                self.models.show(ui, TOUCH, host);
                self.model_request(desktop, scope, working)
            }
            OpenPage::Skills => {
                self.skills.show(ui, TOUCH, host);
                self.skill_request(desktop, scope, working)
            }
            OpenPage::Goals => {
                if !working
                    && self.allowed(desktop, &scope)
                    && let Some(link) = self.goals.take_location()
                {
                    self.pending_review = None;
                    return Some(Command::Master(desktop.to_owned(), link));
                }
                let names = (self.assistant.name(), host);
                if let Some(id) = self.goals.show(ui, TOUCH, names) {
                    self.pending_review = Some(id);
                }
                if self.pending_review.is_some() {
                    return self.review_ready(agents, desktop, working);
                }
                self.goal_request(desktop, scope, working, true)
            }
        }
    }

    fn settings(
        &mut self,
        ui: &mut Ui,
        host: &str,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        let allowed = self.allowed(desktop, &scope);
        let mut links = Vec::new();
        if self.skills.available() {
            links.push(SettingsLink::Skills);
        }
        links.push(SettingsLink::Calendars);
        let settings = SettingsHost {
            name: host,
            model: self.model.as_deref(),
            state: "Connected",
            links: &links,
            notice: None,
        };
        // A tap during an access check waits. It is never lost.
        let messages = &mut self.messages;
        match self.assistant.show(ui, TOUCH, allowed, settings, messages) {
            Some(SettingsLink::Skills) => self.skills.open(),
            Some(SettingsLink::Calendars) => self.setup.open(Service::Calendar, ""),
            _ => {}
        }
        if !allowed || working {
            return None;
        }
        let request = if let Some(change) = self.assistant.take_rename() {
            Request::RenameAssistant { scope, change }
        } else if let Some(command) = self.assistant.memory.take_request() {
            Request::Memory { scope, command }
        } else {
            let command = self.messages.take_request()?;
            Request::History { scope, command }
        };
        Some(Command::Request(desktop.to_owned(), request))
    }

    /// This computer still answers for the access that it confirmed.
    pub(super) fn allowed(&self, desktop: &str, scope: &DeviceGeniScope) -> bool {
        self.notice_host() == Some(desktop)
            && self.live_scope.as_ref() == Some(scope)
            && self.skill_scope.as_ref() == Some(scope)
    }

    fn chat(
        &mut self,
        ui: &mut Ui,
        agents: &Agents,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        let free = !working || self.flight == super::Flight::Refresh || agents.reading();
        let entry = self.compose(ui, free);
        let mut sent = false;
        match entry {
            Some(Entry::Send) => sent = true,
            Some(Entry::Stop) => self.stopping = self.ticket.clone(),
            Some(Entry::Open(target, request)) => {
                self.open_target(scope, target, &request);
                return None;
            }
            None => {}
        }
        let waiting = self.waiting(agents);
        let notice = self.notices(ui, agents, desktop, working, &scope, &waiting);
        let review_goal = margins(ui, |ui| {
            ui.reset_style();
            self.goals.home(ui, TOUCH, self.ticket.is_none() && free)
        });
        let host = agents.host(desktop).name;
        match self.conversation(ui, desktop, host, waiting.len(), free) {
            Some(Picked::Schedule(label)) => {
                self.draft.text = label;
                sent = true;
            }
            Some(Picked::Work(pick)) => {
                if self.allowed(desktop, &scope) {
                    self.pick_work(scope, pick);
                }
                return None;
            }
            None => {}
        }
        if self.send_ready(desktop, &scope, sent, working || self.skills.busy()) {
            let mut others = self.hosts.iter().filter(|(id, _)| id != desktop);
            let others = Others {
                any: others.clone().next().is_some(),
                preferred: others.any(|(id, _)| {
                    self.schedule_grant.is_none()
                        || (!agents.is_server(desktop) && agents.is_server(id))
                }),
            };
            return self.submit(desktop, scope, others);
        }
        if let Some(id) = review_goal {
            self.pending_send = None;
            self.pending_review = Some(id);
        }
        if let Some(Command::Review(_, id)) = notice {
            self.pending_send = None;
            self.pending_review = Some(id);
        }
        if self.pending_review.is_some() {
            return self.review_ready(agents, desktop, working);
        }
        if self.stopping != self.ticket {
            self.stopping = None;
        }
        if !working && let Some(ticket) = self.stopping.take() {
            self.error = None;
            let request = Request::Cancel { scope, ticket };
            return Some(Command::Request(desktop.to_owned(), request));
        }
        if let Some(command) = self.skill_request(desktop, scope.clone(), working) {
            return Some(command);
        }
        if notice.is_some() || sent || self.ticket.is_some() {
            return notice;
        }
        // A finger on the screen comes before any background read.
        let touched = ui.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if !working
            && !touched
            && let Some(command) = self.messages.take_request()
        {
            let request = Request::History { scope, command };
            return Some(Command::Request(desktop.to_owned(), request));
        }
        if let Some(request) =
            self.goal_request(desktop, scope.clone(), working, !self.shortcuts && !touched)
        {
            return Some(request);
        }
        if self.shortcuts || touched || self.pending_send.is_some() {
            return None;
        }
        self.work_request(desktop, scope, working)
    }

    /// The composer and, while it completes a shortcut, the list above it.
    fn compose(&mut self, ui: &mut Ui, free: bool) -> Option<Entry> {
        let editor = self.draft.editor();
        let name = self.assistant.name().to_owned();
        let responding = self.ticket.is_some();
        let was_open = self.shortcuts;
        let listed = self.shortcuts && !responding;
        let side = assistant::sides(ui, TOUCH)[1] as i8;
        let margin = Margin {
            left: side,
            right: side,
            top: if listed { 0 } else { 8 },
            bottom: 14,
        };
        // Anchor the editor before the lists. They must never push it below
        // the keyboard or the navigation bar.
        let response = TopBottomPanel::bottom(editor.with("entry"))
            .frame(Frame::NONE.inner_margin(margin))
            .show_separator_line(false)
            .default_height(72.)
            .min_height(0.)
            .show_inside(ui, |ui| {
                MessageComposer::Assistant {
                    name: &name,
                    shortcuts: listed,
                    responding,
                    available: free,
                }
                .show(ui, TOUCH, editor, &mut self.draft.text)
            })
            .inner;
        if response.changed {
            self.error = None;
            self.pending_review = None;
            self.pending_send = None;
            self.pending_page = None;
            self.skills.edited(&self.draft.text);
            self.shortcuts = Skills::completes(&self.draft.text);
            if self.shortcuts != was_open {
                ui.ctx().request_repaint();
            }
        }
        let mut entry = None;
        match response.action {
            Some(MessageAction::ToggleShortcuts) => {
                self.pending_send = None;
                if self.shortcuts && Skills::completes(&self.draft.text) {
                    self.draft.text.clear();
                }
                self.shortcuts = !self.shortcuts;
                self.skills.edited(&self.draft.text);
                ui.ctx().request_repaint();
            }
            Some(MessageAction::Send) => entry = Some(Entry::Send),
            Some(MessageAction::Stop) => entry = Some(Entry::Stop),
            _ => {}
        }
        if self.shortcuts && !was_open {
            self.skills.refresh();
        }
        if listed && self.shortcuts && entry.is_none() {
            let menu = Menu {
                density: TOUCH,
                editor,
                name: &name,
                commands: AvailableCommands {
                    goals: self.goals.available(),
                    models: self.models.available(),
                    settings: self.assistant.available(),
                    memory: self.assistant.memory.available(),
                    checks: self.check_grant.is_some(),
                },
            };
            let chosen = menu.show(ui, &mut self.skills, &mut self.draft.text, response.rect);
            let chosen = chosen.or_else(|| take_back(ui.ctx()).then_some(Shortcut::Close));
            if let Some(chosen) = chosen {
                self.shortcuts = false;
                self.pending_send = None;
                self.pending_review = None;
                self.error = None;
                entry = match chosen {
                    Shortcut::Open(target, request) => Some(Entry::Open(target, request)),
                    Shortcut::Ask => Some(Entry::Send),
                    Shortcut::Close => None,
                };
                ui.ctx().request_repaint();
            }
        }
        if matches!(entry, Some(Entry::Send)) {
            self.shortcuts = false;
            ui.memory_mut(|memory| memory.surrender_focus(editor));
            ui.ctx().request_repaint();
        }
        entry
    }

    /// A typed tap. An agent review only opens a page.
    fn conversation(
        &self,
        ui: &mut Ui,
        desktop: &str,
        host: &str,
        waiting: usize,
        free: bool,
    ) -> Option<Picked> {
        let quiet = free
            && self.pending_send.is_none()
            && self.ticket.is_none()
            && self.submitted.is_none()
            && self.draft.is_empty();
        let id = Id::new(("phone-geni-messages", desktop));
        assistant::transcript(ui, TOUCH, id, |ui, asked| {
            if self.messages.is_empty() && self.submitted.is_none() {
                assistant::greeting(ui, TOUCH, waiting, Some(host));
            }
            let active = quiet && self.work.available() && !self.work.writing();
            let answer = self.messages.show_with_offers(
                ui,
                TOUCH,
                self.assistant.name(),
                asked,
                host,
                active,
            );
            let schedule = ui
                .scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.;
                    self.messages.schedule_buttons(ui, TOUCH, host, quiet)
                })
                .inner;
            if let Some(prompt) = &self.submitted {
                let text = assistant::display_input(prompt.trim());
                asked.push((assistant::question(ui, TOUCH, text), text));
                assistant::work::answering(ui, TOUCH, self.progress.as_ref());
            }
            let link = if self.ticket.is_none() {
                self.work
                    .links(ui, TOUCH, free && self.pending_send.is_none())
            } else {
                None
            };
            schedule
                .map(Picked::Schedule)
                .or_else(|| answer.or(link).map(Picked::Work))
        })
    }

    fn check_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working || !self.allowed(desktop, &scope) {
            return None;
        }
        let grant = self.check_grant.clone()?;
        let command = self.checks.take_request()?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Checks {
                scope,
                grant,
                command,
            },
        ))
    }

    fn model_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working || !self.allowed(desktop, &scope) {
            return None;
        }
        let command = self.models.take_request()?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Models { scope, command },
        ))
    }

    fn goal_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
        refresh: bool,
    ) -> Option<Command> {
        if working || !self.allowed(desktop, &scope) {
            return None;
        }
        let command = self.goals.take_request(refresh)?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Goal { scope, command },
        ))
    }

    fn skill_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working
            || self.live_scope.as_ref() != Some(&scope)
            || self.skill_scope.as_ref() != Some(&scope)
            || self.chosen.as_deref() != Some(desktop)
            || !self.verified
            || !self.open
        {
            return None;
        }
        let command = self.skills.take_request()?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Skills { scope, command },
        ))
    }

    fn submit(&mut self, desktop: &str, scope: DeviceGeniScope, others: Others) -> Option<Command> {
        if self.ticket.is_some()
            || self.draft.needs_review()
            || self.live_scope.as_ref() != Some(&scope)
            || self.notice_host() != Some(desktop)
        {
            return None;
        }
        let mut prompt = match self.messages.prompt(&self.draft.text, &self.skills) {
            Ok(prompt) => prompt,
            Err(problem) => {
                self.messages.refresh();
                self.error = Some(problem);
                return None;
            }
        };
        prompt.choose_schedule_host = self.choose_schedule_host
            && prompt.skill.is_none()
            && togle_session::schedules::chat::review_hosts(&prompt.text, others);
        prompt.work = self.work.available() && prompt.skill.is_none() && prompt.review.is_none();
        self.error = None;
        self.pending_page = None;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Workspace {
                scope,
                grant: self.schedule_grant.clone(),
                previous: self.previous.clone(),
                prompt,
            },
        ))
    }

    /// The desktop chose a typed destination. Display it only after
    /// checking that it still belongs to the current foreground view.
    pub(super) fn open_requested(&mut self, scope: DeviceGeniScope, target: Target, prompt: &str) {
        if !self.open
            || !self.verified
            || self.live_scope.as_ref() != Some(&scope)
            || !self.draft.is_empty()
            || self.picking
        {
            return;
        }
        self.open_target(scope, target, prompt);
    }

    /// `prompt` is what the person typed or the shortcut they chose. A page
    /// opens only when both name the same thing.
    pub(super) fn open_target(&mut self, scope: DeviceGeniScope, target: Target, prompt: &str) {
        match target {
            Target::Page(page) => {
                if page.matches_schedule(prompt) {
                    self.await_page(scope, page);
                } else {
                    self.error = Some("The schedule draft did not match your request.".into());
                }
            }
            Target::Updates(filter) => {
                if self.goals.available() {
                    self.goals.updates(&filter)
                } else {
                    self.error =
                        Some("Agent updates need Chat and Ask Geni access on this desktop.".into())
                }
            }
            Target::Goal(title) => {
                if self.goals.available() {
                    self.goals.open(&title)
                } else {
                    self.error = Some("Goals need Chat and Ask Geni access on this desktop.".into())
                }
            }
            Target::Checks(interval) => {
                if self.check_grant.is_some() {
                    self.checks.open(interval)
                } else {
                    self.error =
                        Some("Allow To-do checks for this phone in Settings on the desktop.".into())
                }
            }
            Target::Settings | Target::Preferences => {
                if let Err(problem) = self.assistant.open_requested(&target, prompt) {
                    self.error = Some(problem.into());
                    if self.draft.is_empty() {
                        self.draft.text = prompt.to_owned();
                    }
                }
            }
            Target::Models => {
                if !self.models.open() {
                    self.error = Some("Chat models are unavailable on this connection.".into())
                }
            }
            Target::CreateSkill | Target::Skills => {
                if !self.skills.open_requested(target == Target::CreateSkill) {
                    self.error = Some("Skills are unavailable on this connection.".into())
                }
            }
            Target::Service(service) => {
                if togle_session::geni_workspace::commands::service_setup(prompt) == Some(service) {
                    self.setup.open(service, prompt);
                }
            }
            Target::ServerSetup => {
                if togle_session::geni_workspace::commands::vps_setup(prompt) {
                    self.setup.guide();
                }
            }
            Target::Profiles => {
                self.error =
                    Some("Finish setting up this connection on the selected desktop.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    fn panel() -> (Panel, DeviceGeniScope) {
        let scope = DeviceGeniScope {
            grant: "g".into(),
            connection: "c".into(),
        };
        (
            Panel {
                open: true,
                verified: true,
                chosen: Some("pc".into()),
                live_scope: Some(scope.clone()),
                skill_scope: Some(scope.clone()),
                draft: {
                    let mut draft = assistant::PromptDraft::default();
                    draft.text = "/activity".into();
                    draft
                },
                ..Panel::default()
            },
            scope,
        )
    }

    #[test]
    fn the_shortcut_menu_reserves_space_for_the_editor_above_the_keyboard() {
        for (width, height) in [(320., 205.), (360., 292.), (411., 650.)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let ctx = egui::Context::default();
            togle_native_terminal::theme::register_fonts(&ctx);
            let (mut chat, scope) = panel();
            chat.draft.text.clear();
            chat.shortcuts = true;
            let agents = Agents::default();
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(
                            chat.connected(ui, &agents, "pc", scope.clone(), false)
                                .is_none()
                        );
                    });
                });
            }
            let editor = ctx.read_response(chat.draft.editor()).unwrap();
            assert!(
                screen.contains_rect(editor.rect),
                "editor {:?} on {screen:?}",
                editor.rect
            );
            assert!(editor.rect.height() >= 38.);
            assert!(editor.rect.width() > 135.);
        }
    }

    #[test]
    fn a_refresh_sends_one_question_to_the_selected_desktop_without_local_history() {
        let (mut chat, scope) = panel();
        assert!(!chat.send_ready("pc", &scope, true, true));
        assert!(!chat.send_ready("pc", &scope, false, true));
        assert!(chat.send_ready("pc", &scope, false, false));
        assert!(!chat.send_ready("pc", &scope, false, false));
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        assert_eq!(host, "pc");
        assert!(matches!(&request,Request::Workspace{prompt,..} if prompt.text=="/activity"));
        assert!(chat.messages.is_empty());
        chat.received(
            host,
            request,
            super::super::Reply::Started {
                ticket: "turn".into(),
            },
        );
        assert!(chat.draft.is_empty() && chat.messages.is_empty());
        let collect = || Request::Answer {
            ticket: "turn".into(),
            scope: scope.clone(),
        };
        let answer = || super::super::Reply::Workspace {
            data: togle_session::geni_workspace::Answer {
                text: "/agents".into(),
                control: togle_session::geni_workspace::Control::Answer,
                schedule: None,
            },
        };
        chat.received("other".into(), collect(), answer());
        assert!(chat.messages.is_empty());
        chat.received("pc".into(), collect(), answer());
        assert!(!chat.messages.is_empty());
        assert!(chat.pending_page.is_none());
        chat.draft.text = "Only this question".into();
        let Some(Command::Request(_, Request::Workspace { prompt, .. })) =
            chat.submit("pc", scope, Others::default())
        else {
            panic!()
        };
        assert_eq!(prompt.text, "Only this question");
        assert!(!serde_json::to_string(&prompt).unwrap().contains("agents"));
    }

    #[test]
    fn group_scheduler_requests_the_other_host_only_when_supported() {
        for (capable, other, choose) in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            let (mut chat, scope) = panel();
            chat.choose_schedule_host = capable;
            chat.draft.text = "Review builds every weekday at 9 AM".into();
            let others = Others {
                any: other,
                preferred: other,
            };
            let Some(Command::Request(host, Request::Workspace { prompt, .. })) =
                chat.submit("pc", scope, others)
            else {
                panic!()
            };
            assert_eq!(host, "pc");
            assert_eq!(prompt.choose_schedule_host, choose);
            assert_eq!(
                serde_json::to_value(&prompt)
                    .unwrap()
                    .get("choose_schedule_host")
                    .is_some(),
                choose
            );
        }
    }
    #[test]
    fn no_provider_response_means_no_answer_or_action() {
        let (mut chat, scope) = panel();
        chat.draft.text = "Open Tasks".into();
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        assert!(matches!(request, Request::Workspace { .. }));
        chat.received(
            host,
            request,
            super::super::Reply::Started { ticket: "t".into() },
        );
        chat.received(
            "pc".into(),
            Request::Answer {
                scope,
                ticket: "t".into(),
            },
            super::super::Reply::Error {
                message: "Offline".into(),
            },
        );
        assert!(chat.messages.is_empty() && chat.pending_page.is_none());
        assert_eq!(chat.draft.text, "Open Tasks");
        assert_eq!(chat.error.as_deref(), Some("Offline"));
    }

    #[test]
    fn a_stale_reply_checks_the_current_grant_and_never_retries_the_question() {
        let (mut chat, scope) = panel();
        chat.hosts.push(("pc".into(), "Test desktop".into()));
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        chat.received(
            host,
            request,
            super::super::Reply::Started { ticket: "t".into() },
        );
        chat.received(
            "pc".into(),
            Request::Answer {
                scope,
                ticket: "t".into(),
            },
            super::super::Reply::Unavailable,
        );
        assert!(chat.draft.text.is_empty() && chat.draft.needs_review() && !chat.draft.is_empty());
        assert!(chat.submitted.is_none() && chat.ticket.is_none() && chat.previous.is_none());
        assert!(matches!(chat.next(),Some(Command::Request(host,Request::Status)) if host=="pc"));
        chat.received(
            "pc".into(),
            Request::Status,
            super::super::Reply::Unavailable,
        );
        assert!(chat.next().is_none());
        chat.last_check = Some(std::time::Instant::now() - std::time::Duration::from_secs(16));
        assert!(matches!(
            chat.next(),
            Some(Command::Request(_, Request::Status))
        ));
        assert!(chat.draft.text.is_empty() && chat.draft.needs_review() && !chat.draft.is_empty());
    }

    #[test]
    fn an_interrupted_send_never_follows_an_edit_host_grant_or_foreground_change() {
        let changes: [fn(&mut Panel); 6] = [
            |panel| panel.draft.text.push('!'),
            |panel| panel.chosen = Some("different".into()),
            |panel| panel.live_scope.as_mut().unwrap().grant.push('1'),
            |panel| panel.live_scope.as_mut().unwrap().connection.push('1'),
            |panel| panel.close(),
            |panel| panel.suspend(),
        ];
        for change in changes {
            let (mut chat, scope) = panel();
            assert!(!chat.send_ready("pc", &scope, true, true));
            change(&mut chat);
            assert!(!chat.send_ready("pc", &scope, false, false));
            assert!(chat.pending_send.is_none());
            assert!(chat.submitted.is_none());
        }
    }
}
