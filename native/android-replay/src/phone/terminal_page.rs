//! The page of a terminal on another device. It is there with the tap, with
//! the last screen that this phone has of the terminal. It connects once the
//! device says that the terminal may open.
use super::{
    DeviceTask, Operation, Phone, ProjectPage, ResumeView,
    agents::CHANGED,
    clipboard,
    live_terminal::{Around, Below, LiveTerminal, ViewAction},
    look,
    navigation::Tab,
    task_list::SessionLink,
    team::Go,
};
use eframe::egui::{Context, Ui};
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{computers::Place, session::Press},
    ui::thread::thread_page,
};

/// How soon a page looks again for the answer that it waits for.
const LOOKS: Duration = Duration::from_millis(50);
const UNAVAILABLE: &str = "The linked agent is unavailable. Refresh Tasks and try again.";
const CLOSED: &str = "This phone can’t open that agent. On the agent’s computer, give it access under Settings → Devices & access.";

fn is_terminal(view: &ResumeView) -> bool {
    matches!(view, ResumeView::Terminal { .. })
}

impl Phone {
    /// The terminal on the screen, for the way back to it.
    pub(super) fn terminal_view(&self) -> Option<ResumeView> {
        let terminal = self.terminal.as_ref().filter(|_| self.terminal_visible)?;
        let (host, task) = terminal.session();
        if self.active.as_ref() != Some(&host) {
            return None;
        }
        Some(ResumeView::Terminal {
            return_to_chat: self.contact.is_with(&host, &task.key),
            task: task.key,
            pane: terminal.selected_pane(),
        })
    }

    fn over_tasks(&self) -> bool {
        self.project == Some(ProjectPage::Tasks)
    }

    fn below_terminal(&self) -> Below {
        match self.project {
            Some(ProjectPage::Tasks) => Below::Page(ProjectPage::Tasks),
            _ if self.contact.is_open() => Below::Conversation,
            Some(page) => Below::Page(page),
            None => Below::Agents,
        }
    }

    /// Someone comes back to the app, and to the terminal that was open.
    pub(super) fn returns_to_terminal(&self) -> bool {
        let views = [&self.resume_view, &self.view_request];
        views.into_iter().flatten().any(is_terminal)
    }

    /// The page is there, and its terminal still has to open.
    pub(super) fn awaits_terminal(&self) -> bool {
        self.terminal.as_ref().is_some_and(LiveTerminal::waits)
    }

    /// Chat can keep the terminal open behind it. The worker wakes this
    /// page on a status change or withdrawal, even when the grid is hidden.
    pub(super) fn check_hidden_terminal(&mut self) {
        let Some(terminal) = self.terminal.as_mut().filter(|_| !self.terminal_visible) else {
            return;
        };
        let ended = terminal.receive_hidden();
        if let Some(status) = terminal.take_status() {
            let (host, task) = terminal.session();
            self.record_terminal_status(&host, &task.key, status);
        }
        if ended {
            self.put_terminal_away();
        }
    }

    fn record_terminal_status(
        &mut self,
        host: &str,
        key: &str,
        status: togle_session::AgentStatus,
    ) {
        self.agents.terminal_status(host, key, status);
        // The current Chat reads the active device's own copy of the row.
        if self.active.as_deref() == Some(host)
            && !self.agents.is_silent(host)
            && let Some(row) = self
                .tasks
                .iter_mut()
                .find(|row| row.key == key && row.remote_terminal)
        {
            row.observe_status(status);
        }
    }

    /// Ends the stream and keeps its last screen. A device has one stream at a
    /// time, so whoever needs it next waits for the end of this one.
    pub(super) fn put_terminal_away(&mut self) {
        self.terminal_visible = false;
        if let Some(terminal) = self.terminal.take() {
            self.leaving.extend(terminal.put_away());
        }
    }

    /// Shows the page before its device answers.
    pub(super) fn await_terminal(
        &mut self,
        ctx: &Context,
        host: &str,
        task: &DeviceTask,
        pane: Option<String>,
    ) {
        let here = self.terminal.as_mut();
        let mut here = here.filter(|page| page.is(host, &task.key));
        if !here.as_ref().is_some_and(|page| page.waits()) {
            if let Some(page) = &mut here
                && self.terminal_visible
                && page.selected_pane() == pane
            {
                page.stay();
            }
            self.put_terminal_away();
            let screens = self.agents.screens.clone();
            let (host, task) = (host.to_owned(), task.clone());
            let page = LiveTerminal::new(screens, ctx.clone(), host, task, pane);
            self.terminal = Some(page);
        }
        self.show_terminal_page(ctx);
    }

    /// Opens a terminal that its device lists now.
    pub(super) fn open_terminal(
        &mut self,
        ctx: &Context,
        host: String,
        task: DeviceTask,
        pane: Option<String>,
    ) {
        let open = self.terminal.as_mut();
        if let Some(terminal) = open.filter(|terminal| terminal.matches(&host, &task.key)) {
            terminal.update_summary(task, pane);
            self.show_terminal_page(ctx);
            return;
        }
        self.await_terminal(ctx, &host, &task, pane);
        let connection = self.connection.take();
        let before = std::mem::take(&mut self.leaving);
        if let Some(terminal) = &mut self.terminal {
            terminal.start(self.store.clone(), task, connection, before);
        }
    }

    fn show_terminal_page(&mut self, ctx: &Context) {
        self.picture = None;
        if !self.terminal_visible {
            self.terminal_visible = true;
            // The page of before is not drawn once more.
            ctx.request_discard("Open terminal");
        }
        ctx.request_repaint();
    }

    pub(super) fn leave_terminal(&mut self) {
        self.terminal_visible = false;
        let Some(terminal) = &mut self.terminal else {
            return;
        };
        let (host, task) = terminal.session();
        let pane = terminal.selected_pane();
        self.agents.remember_pane(&host, &task, pane);
        if !terminal.waits() {
            terminal.hide();
            return;
        }
        // What it waited for does not bring it back.
        self.agents.leave();
        self.open_after_chat = None;
        self.view_request.take_if(|view| is_terminal(view));
        if self.resume_view.as_ref().is_some_and(is_terminal) {
            let open = self.contact.of();
            self.resume_view = match (self.below_terminal(), open) {
                (Below::Conversation, Some((_, task))) => Some(ResumeView::Chat(task.to_owned())),
                (Below::Page(_), _) => None,
                _ => Some(ResumeView::Agents),
            };
        }
        self.put_terminal_away();
    }

    /// The app was away, and every stream ended. The page stays as it was
    /// while its device says whether the terminal may open again.
    pub(super) fn rest_terminal(&mut self, ctx: &Context) {
        ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        let returns = self.resume_view.as_ref().is_some_and(is_terminal);
        let Some(terminal) = self.terminal.as_ref().filter(|_| returns) else {
            self.terminal_visible = false;
            return;
        };
        let (host, task) = terminal.session();
        let pane = terminal.selected_pane();
        self.await_terminal(ctx, &host, &task, pane);
    }

    /// The way back to the terminal failed. Its page says so, and offers to
    /// connect again.
    pub(super) fn return_failed(&mut self, view: Option<&ResumeView>, problem: String) -> bool {
        let waits = view.is_some_and(is_terminal) && self.awaits_terminal();
        let Some(terminal) = self.terminal.as_mut().filter(|_| waits) else {
            return false;
        };
        terminal.failed(problem);
        true
    }

    /// Nothing opens the terminal any more that a page waits for.
    pub(super) fn settle_terminal(&mut self) {
        let opens = self.agents.chose() || self.open_after_chat.is_some();
        if !self.awaits_terminal() || opens || self.returns_to_terminal() {
            return;
        }
        self.put_terminal_away();
        // The other pages show the problem themselves.
        if self.over_tasks()
            && let Some(problem) = self.agents.take_problem()
        {
            let changed = problem == CHANGED;
            let problem = if changed { UNAVAILABLE.into() } else { problem };
            self.task_feeds.error = Some(problem);
        }
    }

    /// Opens the agent of a task. Its terminal stands over the page of
    /// before, and its conversation is a page of Sessions.
    pub(super) fn open_task_agent(&mut self, ctx: &Context, link: SessionLink) -> bool {
        self.task_feeds.error = None;
        if !self.agents.open_task_agent(link.host, link.session) {
            self.task_feeds.error = Some(UNAVAILABLE.into());
            return false;
        }
        self.new_session = None;
        self.geni.close();
        self.leave_chat();
        if self.agents.chosen_terminal().is_none() {
            self.project = None;
        }
        self.open_chosen(ctx);
        ctx.request_repaint();
        true
    }

    /// Opens a session that an answer of Geni lists. A conversation is a page
    /// of Sessions.
    pub(super) fn open_listed(&mut self, ctx: &Context, device: String, key: &str) {
        if !self.agents.open_session(device, key) {
            self.geni.refuse(CLOSED.into());
            return;
        }
        self.error = None;
        self.new_session = None;
        self.geni.close();
        self.leave_chat();
        if self.agents.chosen_terminal().is_none() {
            self.project = None;
        }
        self.open_chosen(ctx);
        ctx.request_repaint();
    }

    /// Opens an agent that Today or Devices names. The page stays below it.
    /// What waits is on the agent's own tab, so the last one doesn't count.
    pub(super) fn open_agent(&mut self, ctx: &Context, place: Place) {
        let Place::Paired { device, key } = place else {
            return;
        };
        self.error = None;
        if !self.agents.open_session(device, &key) {
            self.error = Some(CLOSED.into());
            return;
        }
        self.new_session = None;
        self.geni.close();
        self.leave_chat();
        self.open_chosen(ctx);
        ctx.request_repaint();
    }

    pub(super) fn show_terminal(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let below = self.below_terminal();
        let focused = self.focused();
        let ready = self.pending.is_none() || self.refresh_in_background;
        let Some(terminal) = &mut self.terminal else {
            return;
        };
        let (device, row) = terminal.session();
        // The page of a Geni session is there again once the terminal is left.
        let geni = below == Below::Agents && self.new_session.is_none();
        let geni = geni.then(|| self.team.over(&device, &row.key)).flatten();
        // A linked session belongs to the Geni session below it.
        let own = geni.as_ref().is_none_or(|geni| geni.linked.is_some());
        let around = Around {
            host: self.agents.host(terminal.device()),
            below,
            geni,
            focus: own.then_some(focused),
            task: terminal.task_action(&ctx, self.personal_tasks.as_ref()),
            ready,
        };
        #[cfg(target_os = "android")]
        let clipboard = clipboard::Clipboard(&self.android);
        #[cfg(target_os = "ios")]
        let clipboard = clipboard::Clipboard;
        let pressed = thread_page(ui, |ui| terminal.show(ui, clipboard, &around));
        if terminal.take_restyled()
            && let Err(error) = look::keep(&self.store, &ctx)
        {
            log::warn!("Could not save the look of the terminals: {error}");
        }
        let status = terminal.take_status();
        let free = pressed.is_none() && self.pending.is_none() && self.resume_view.is_none();
        let reads = free && terminal.reads_requests(Instant::now());
        if pressed.is_none() && !terminal.waits() && status.is_none() && !reads {
            return;
        }
        let (host, task) = terminal.session();
        let pane = terminal.selected_pane();
        if let Some(status) = status {
            self.record_terminal_status(&host, &task.key, status);
        }
        match pressed {
            Some(ViewAction::Ended) => {
                self.leave_terminal();
                self.leave_chat();
                self.project.take_if(|page| *page == ProjectPage::Tasks);
                if self.active.as_ref() == Some(&host) {
                    let view = if task.can_read {
                        ResumeView::Chat(task.key)
                    } else {
                        ResumeView::Agents
                    };
                    self.run(Operation::Resume(host, view));
                }
            }
            Some(ViewAction::Task(action)) => self.session_task(&ctx, host, task, action),
            Some(ViewAction::Chat) => {
                self.leave_terminal();
                self.project.take_if(|page| *page == ProjectPage::Tasks);
                self.open_conversation(&host, &task.key);
                ctx.request_repaint();
            }
            Some(ViewAction::Ask { output, name }) => {
                self.leave_terminal();
                self.project.take_if(|page| *page == ProjectPage::Tasks);
                self.ask_about_output(&host, &task.key, output, name);
                ctx.request_repaint();
            }
            Some(ViewAction::Back) => {
                self.leave_terminal();
                ctx.request_repaint();
            }
            Some(ViewAction::Leave(Press::Geni)) => self.select_tab(&ctx, Tab::Geni),
            Some(ViewAction::Leave(Press::Focus)) => self.toggle_focus(&ctx),
            Some(ViewAction::Leave(press)) => {
                self.leave_terminal();
                if let Some(Go::Task(task)) = self.team.after_terminal(press) {
                    self.open_task(&ctx, task);
                }
                ctx.request_repaint();
            }
            Some(ViewAction::Reconnect) => {
                self.open_terminal(&ctx, host, task, pane);
            }
            None if reads => {
                self.run_quietly(Operation::Chat(host, task.key));
                // Coming back to the app opens the terminal again.
                self.view_request = None;
            }
            None if self.awaits_terminal() => {
                ctx.request_repaint_after(LOOKS);
                if self.open_after_chat.is_some() {
                    self.open_waiting_terminal(&ctx);
                } else if !self.returns_to_terminal() {
                    self.open_chosen(&ctx);
                }
            }
            None => {}
        }
    }
}
