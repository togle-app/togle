//! The page of one Geni session: its chat or its terminal, the linked sessions
//! beside them and the terminal of one of those.
use super::Launcher;
use crate::{
    devices::PairedSelection,
    launcher::computers::Place,
    session_header::{self, Around},
};
use eframe::egui::{self, Context, Frame, Id, Key, Modifiers, SidePanel, TopBottomPanel};
use togle_native_terminal::{
    lend,
    pages::session::{self, Leads, Press},
    pages::team::{
        self as shown, TeamAction,
        reading::{self, CHOOSE_AGAIN, EVERYONE, allowed, asks_for_work, closed, key_of, selected},
    },
    theme::palette,
    ui::agent_caption,
    view,
};
use togle_session::team as wire;

/// Where someone left the page of a Geni session.
#[derive(Default)]
pub(super) struct Kept {
    /// Laid over another page, it shows its terminal and not its chat.
    pub terminal: bool,
    /// As the page itself, it shows its chat and not its terminal. The two
    /// are chosen apart: there it is a session with a chat beside its
    /// terminal, and over another page a chat that has a terminal.
    pub chat: bool,
    draft: String,
    /// Who the next question is for. None is every linked agent.
    scope: Option<wire::Key>,
    /// The linked sessions show.
    pub list: bool,
    inspect: Option<String>,
    origin: bool,
    /// The linked session whose terminal shows.
    pub member: Option<wire::Key>,
    /// The page showed this Geni session before the linked terminal opened,
    /// and gets it back afterwards.
    pub from_page: bool,
    /// The session whose terminal could not be opened, so it is asked for
    /// once.
    failed: Option<u64>,
    pub(super) before: reading::Before,
}

impl Kept {
    /// Puts back a question that did not go out.
    pub(super) fn restore(&mut self, draft: String) {
        if self.draft.trim().is_empty() {
            self.draft = draft;
        } else if !draft.is_empty() {
            // Someone writes the next one already.
            self.draft = format!("{draft}\n{}", self.draft);
        }
    }

    fn shows_terminal(&self, over: bool) -> bool {
        if over { self.terminal } else { !self.chat }
    }

    fn show_terminal(&mut self, over: bool, terminal: bool) {
        if over {
            self.terminal = terminal;
        } else {
            self.chat = !terminal;
        }
    }
}

impl Launcher {
    fn chat(&self, view: &wire::View, kept: &Kept) -> shown::Chat {
        let left = reading::Left {
            list: kept.list,
            inspect: kept.inspect.as_deref(),
            origin: kept.origin,
        };
        let mut chat = reading::chat(view, &left, &|key| {
            self.tasks
                .linked(key.host.as_deref(), key.session)
                .is_some()
        });
        kept.before.show(view, &mut chat);
        if let Some(words) = self.leading.says(view.lead.session) {
            words.clone_into(&mut chat.summary);
        }
        // An agent that became a Geni session still has its task.
        let at = self.leading.at.as_deref();
        if view.lead.purpose.trim().is_empty()
            && view.origin.is_some()
            && let Some((_, title)) = self.tasks.linked(at, view.lead.session)
        {
            chat.purpose = title;
        }
        chat
    }

    fn bar(&self, view: &wire::View, kept: &Kept, back: Option<&str>, ctx: &Context) -> shown::Bar {
        let lead = view.lead.session;
        let task = self.tasks.linked(self.leading.at.as_deref(), lead);
        let around = self.beside_session(ctx);
        let way = back
            .map(|back| shown::Way::Back(back.trim_start_matches("Back to ").to_owned()))
            .or_else(|| view::narrow(ctx).then(|| shown::Way::Back("list".to_owned())))
            .or(around.list.map(shown::Way::Sidebar));
        shown::Bar {
            way,
            name: view.lead.name.clone(),
            view: if self.focused() || kept.shows_terminal(self.over().is_some()) {
                shown::View::Terminal
            } else {
                shown::View::Chat
            },
            linked: view.members.len(),
            open: kept.list,
            task: match task {
                Some(_) => shown::Task::Linked(true),
                None => shown::Task::None(true),
            },
            focus: around.focus,
            closes: self.over().is_some(),
            // Over another page it takes the room of Ask Geni.
            home: self.over().is_none().then(|| shown::Home {
                server: match &self.leading.at {
                    Some(device) => self.paired.is_server(device),
                    None => false,
                },
                computer: view.computer.clone(),
                account: agent_caption(view.lead.provider, view.lead.account.as_deref()),
                state: shown::reading::state_of(view.lead.status),
                phone: false,
            }),
        }
    }

    pub(super) fn show_session_page(&mut self, ctx: &Context, lead: u64, back: Option<&str>) {
        let Some(mut view) = self.leading.view.clone() else {
            return self.show_no_session(ctx);
        };
        let at = self.leading.at.as_deref();
        if let Some(paused) = self.leading.pausing(at, lead) {
            view.lead.paused = paused;
        }
        let key = (self.leading.at.clone(), lead);
        let mut kept = self.leading.kept.remove(&key).unwrap_or_default();
        if let Some((_, turns, more)) = self.leading.earlier.take_if(|(at, ..)| *at == key) {
            kept.before.receive(turns, more);
        }
        let gone = |key: &wire::Key| !view.members.iter().any(|one| one.agent.key == *key);
        if kept.member.as_ref().is_some_and(gone) {
            kept.member = None;
        }
        lend::taken(
            self,
            kept,
            |window, kept| {
                // The focus mode is one of its terminal.
                let actions = if window.focused() {
                    window.show_lead_terminal(ctx, &view, kept, back)
                } else if let Some(member) = kept.member.clone() {
                    window.show_member(ctx, &view, &member, kept.from_page)
                } else if kept.shows_terminal(window.over().is_some()) {
                    window.show_lead_terminal(ctx, &view, kept, back)
                } else {
                    window.show_lead_chat(ctx, &view, kept, back)
                };
                for action in actions {
                    window.follow_team(ctx, &view, kept, action);
                }
            },
            |window, kept| {
                window.leading.kept.insert(key, kept);
            },
        );
    }

    /// Where the Geni session on the page is.
    fn lead_place(&self, lead: u64) -> Place {
        match &self.leading.at {
            Some(device) => Place::Paired {
                device: device.clone(),
                key: lead.to_string(),
            },
            None => Place::Local(lead),
        }
    }

    /// Brings the terminal of the Geni session to the front.
    pub(super) fn front_lead(&mut self, ctx: &Context, lead: u64) -> Result<(), String> {
        let Some(device) = self.leading.at.clone() else {
            self.paired.show_local();
            return self.enter(ctx, lead).map_err(|error| error.to_string());
        };
        let selection = PairedSelection::of(device, lead.to_string());
        self.paired.enter(ctx, &mut self.client, selection);
        if self.paired.in_use() {
            self.suspend_local();
        }
        Ok(())
    }

    pub(super) fn show_no_session(&mut self, ctx: &Context) {
        let p = palette(&ctx.style().visuals);
        let asked = self
            .leading
            .waits_for(|then| matches!(then, super::Then::View(..)));
        let (title, words) = if asked {
            ("Geni session", "Waiting for its computer.")
        } else {
            (
                "Session unavailable",
                "Reopen the session and check linked agents.",
            )
        };
        let seen = room(ctx, self.leading.dock, |ui| {
            let rect = ui.max_rect();
            let back = view::btn(p, view::Look::Soft, "Back").on(());
            let page = view::col()
                .gap(10.)
                .pad(24.)
                .fill(p.paper)
                .kids([view::h2(p, title)])
                .kid(view::para(words))
                .kid(view::flex().kid(back));
            view::show(ui, rect, page)
        });
        if !seen.actions.is_empty() {
            self.leading.open = None;
            self.close_over(ctx);
        }
    }

    fn show_lead_chat(
        &mut self,
        ctx: &Context,
        view: &wire::View,
        kept: &mut Kept,
        back: Option<&str>,
    ) -> Vec<TeamAction> {
        let p = palette(&ctx.style().visuals);
        let chat = self.chat(view, kept);
        let bar = self.bar(view, kept, back, ctx);
        let chosen = selected(view, &kept.scope);
        let asks = allowed(view) && !chosen.is_empty();
        let messages = view.writes && chosen.iter().any(|one| closed(view, one).is_none());
        let work = asks_for_work(&kept.draft);
        let to = match &kept.scope {
            Some(_) => chosen.first().map(|one| one.agent.title.clone()),
            None => Some(EVERYONE.to_owned()),
        }
        .unwrap_or_else(|| CHOOSE_AGAIN.to_owned());
        let alone = view.members.is_empty();
        let id = Id::new(("team-composer", view.lead.session));
        let focused = ctx.memory(|memory| memory.has_focus(id));
        // Enter sends the question, and Shift with Enter starts a new line.
        let entered = focused
            && !kept.draft.trim().is_empty()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let mut seen = room(ctx, self.leading.dock, |ui| {
            let rect = ui.max_rect();
            let room = shown::Room::new(ui.ctx(), rect.width());
            let composer = shown::Composer {
                id,
                focused,
                asks,
                messages,
                work,
                to,
                one: kept.scope.is_some(),
                alone,
                text: &mut kept.draft,
            };
            let body = shown::Body::Chat(Box::new(chat), composer);
            view::show(
                ui,
                rect,
                shown::session(
                    p,
                    shown::Session {
                        bar,
                        waits: None,
                        body,
                    },
                    room,
                ),
            )
        });
        let names: Vec<_> = std::iter::once(EVERYONE.to_owned())
            .chain(
                view.members
                    .iter()
                    .map(|one| format!("{} · {}", one.agent.title, one.agent.computer)),
            )
            .collect();
        let at = match &kept.scope {
            Some(key) => view
                .members
                .iter()
                .position(|one| one.agent.key == *key)
                .map(|at| at + 1),
            None => Some(0),
        };
        if let Some(index) = view::pick(seen.answer(shown::TO), &names, at) {
            let member = index
                .checked_sub(1)
                .and_then(|index| view.members.get(index));
            kept.scope = member.map(|one| one.agent.key.clone());
        }
        if entered {
            seen.actions.push(TeamAction::Ask);
        }
        seen.actions
    }

    /// The terminal of the Geni session, with its bar and its linked sessions
    /// around it.
    fn show_lead_terminal(
        &mut self,
        ctx: &Context,
        view: &wire::View,
        kept: &mut Kept,
        back: Option<&str>,
    ) -> Vec<TeamAction> {
        let p = palette(&ctx.style().visuals);
        let lead = view.lead.session;
        let in_front = match &self.leading.at {
            Some(device) => self.paired.matches_selection(device, &lead.to_string()),
            None => self.desk.shown() == Some(lead) && !self.paired.in_use(),
        };
        if !in_front && kept.failed != Some(lead) {
            let place = self.lead_place(lead);
            self.keeping_over(ctx, place, false, |window, ctx| {
                match window.front_lead(ctx, lead) {
                    Ok(()) => kept.failed = None,
                    Err(error) => {
                        kept.failed = Some(lead);
                        window.error = Some(error);
                    }
                }
            });
        }
        let mut actions = Vec::new();
        self.read_agent(ctx);
        // On its own page it has the header of every session, with more in it.
        let whole = self.over().is_none();
        let mut drawn = false;
        if whole && in_front {
            let leads = Leads {
                view: shown::View::Terminal,
                linked: view.members.len(),
                open: kept.list,
            };
            let beside = self.beside_session(ctx);
            let around = Around {
                leads: Some((&view.lead.name, leads)),
                back: back.or(beside.back),
                ..beside
            };
            let press;
            (drawn, press) = self.agent_header(ctx, around);
            actions.extend(press.and_then(shown::pressed));
        }
        if !drawn {
            let bar = self.bar(view, kept, back, ctx);
            let top = TopBottomPanel::top("team-bar")
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                    let room = shown::Room::new(ui.ctx(), ui.available_width());
                    view::show_flow(ui, shown::top(p, &bar, room))
                });
            actions.extend(top.inner.actions);
        }
        if kept.list && !self.focused() {
            let mut chat = self.chat(view, kept);
            // The terminal below already shows what an agent does now.
            chat.read_button = false;
            let narrow = view::narrow(ctx) || ctx.available_rect().width() < 780.;
            let draw = |ui: &mut egui::Ui| {
                let rect = ui.max_rect();
                let room = shown::Room::new(ui.ctx(), rect.width());
                view::show(ui, rect, shown::column(p, &chat, room)).actions
            };
            if narrow {
                let most = ctx.available_rect().height() * 0.48;
                let panel = TopBottomPanel::top("team-linked-above")
                    .resizable(false)
                    .exact_height(most)
                    .frame(Frame::NONE);
                actions.extend(panel.show(ctx, draw).inner);
            } else {
                let width = (ctx.available_rect().width() * 0.26).clamp(244., 300.);
                let panel = SidePanel::right("team-linked-beside")
                    .resizable(false)
                    .exact_width(width)
                    .frame(Frame::NONE);
                actions.extend(panel.show(ctx, draw).inner);
            }
        }
        // A paired computer's commands are reviewed in its own session page.
        if self.leading.at.is_none() && self.command_alert(ctx, lead) {
            actions.push(TeamAction::ReviewCommand);
        }
        if !whole {
            self.agent_header(ctx, Around::default());
        }
        self.agent_terminal(ctx);
        actions
    }

    /// The terminal of one linked session, with the way back.
    fn show_member(
        &mut self,
        ctx: &Context,
        view: &wire::View,
        key: &wire::Key,
        from_page: bool,
    ) -> Vec<TeamAction> {
        self.read_agent(ctx);
        let member = view.members.iter().find(|one| one.agent.key == *key);
        let name = member.map_or("the Geni session", |_| view.lead.name.as_str());
        let closes = self.over().is_some() && !from_page;
        let around = Around {
            under: Some((name, closes)),
            ..Around::default()
        };
        let (drawn, mut press) = self.agent_header(ctx, around);
        if !drawn {
            // Its terminal is not there yet, and the way back is.
            press = session_header::panel(ctx, |ui| {
                let p = palette(ui.visuals());
                let strip = session::way_back(p, name, closes, |press| press);
                view::show_flow(ui, strip).actions.pop()
            });
        }
        if key.host.is_none() && self.command_alert(ctx, key.session) {
            self.review_command(ctx, Place::Local(key.session));
        }
        self.agent_terminal(ctx);
        press.and_then(shown::pressed).into_iter().collect()
    }

    /// Opens the terminal of a linked session in the place of the page. True
    /// if the page itself showed the Geni session before.
    fn enter_member(&mut self, ctx: &Context, lead: u64, key: &wire::Key) -> bool {
        let place = self.lead_place(lead);
        let own = self.over().is_none() && self.leads_here().as_ref() == Some(&place);
        self.keeping_over(ctx, place, true, |window, ctx| match &key.host {
            None => {
                window.paired.show_local();
                window.error = window
                    .enter(ctx, key.session)
                    .err()
                    .map(|error| error.to_string());
            }
            Some(device) => {
                let selection = PairedSelection::of(device.clone(), key.session.to_string());
                window.paired.enter(ctx, &mut window.client, selection);
                if window.paired.in_use() {
                    window.suspend_local();
                }
            }
        });
        own
    }

    fn change_lead(&mut self, ctx: &Context, request: wire::Request, done: &'static str) {
        let device = self.leading.at.clone();
        if self.leading.repeats(device.as_deref(), &request) {
            return;
        }
        self.tell(ctx, device, request, super::Then::Change(done));
    }

    fn pause_lead(&mut self, ctx: &Context, view: &wire::View, paused: bool) {
        let lead = (self.leading.at.clone(), view.lead.session);
        if self.leading.pausing(lead.0.as_deref(), lead.1).is_some() {
            self.leading.say("Wait for the last change to arrive.");
            return;
        }
        let request = wire::Request::Pause {
            lead: lead.1,
            revision: view.lead.revision,
            paused,
        };
        let device = lead.0.clone();
        self.tell(ctx, device, request, super::Then::Paused { lead, paused });
    }

    /// False when the question did not go out, so its words stay.
    fn put_question(
        &mut self,
        view: &wire::View,
        text: String,
        only: Option<wire::Key>,
        answer: bool,
    ) -> bool {
        let request = wire::Request::Ask {
            lead: view.lead.session,
            text: text.clone(),
            only,
            answer,
        };
        let device = self.leading.at.clone();
        let lead = (device.clone(), view.lead.session);
        if self.leading.repeats(device.as_deref(), &request) {
            return false;
        }
        match super::far::send(&mut self.client, device.as_deref(), request, true) {
            super::far::Sent::Now(said) => {
                self.leading.again();
                match said {
                    Ok(_) => true,
                    Err(error) => {
                        self.leading.say(error);
                        false
                    }
                }
            }
            super::far::Sent::Later(call) => {
                // Only what someone wrote belongs in the field.
                let draft = if answer { text } else { String::new() };
                let then = super::Then::Question { lead, draft };
                self.leading.waiting.push(super::Waiting { call, then });
                true
            }
        }
    }

    fn follow_team(
        &mut self,
        ctx: &Context,
        view: &wire::View,
        kept: &mut Kept,
        action: TeamAction,
    ) {
        ctx.request_repaint();
        let lead = view.lead.session;
        let title = |key: &wire::Key| {
            let member = view.members.iter().find(|one| one.agent.key == *key);
            member.map_or_else(|| "this session".to_owned(), |one| one.agent.title.clone())
        };
        match action {
            TeamAction::Back => {
                if kept.member.take().is_some() {
                    if std::mem::take(&mut kept.from_page) {
                        self.error = self.front_lead(ctx, lead).err();
                    }
                } else {
                    if self.over().is_some() {
                        self.close_over(ctx);
                    } else {
                        self.turn_to(ctx, crate::launcher::Page::Sessions);
                        self.desk.put_back();
                    }
                }
            }
            TeamAction::Close => {
                kept.member = None;
                kept.from_page = false;
                self.close_over(ctx);
            }
            TeamAction::View(to) => {
                let terminal = to == shown::View::Terminal;
                kept.show_terminal(self.over().is_some(), terminal);
                kept.list = false;
                kept.failed = None;
            }
            TeamAction::History => {
                kept.show_terminal(self.over().is_some(), true);
                kept.list = false;
            }
            TeamAction::Linked => kept.list = !kept.list,
            TeamAction::OpenTask => {
                let at = self.leading.at.as_deref();
                if let Some((task, _)) = self.tasks.linked(at, lead) {
                    self.go_to_task(ctx, task);
                }
            }
            TeamAction::Manage => self.manage_lead(ctx, lead),
            TeamAction::Pause | TeamAction::Resume => {
                self.pause_lead(ctx, view, action == TeamAction::Pause);
            }
            TeamAction::Origin => kept.origin = !kept.origin,
            TeamAction::Earlier => {
                self.read_earlier(ctx, lead, kept.before.next(view));
            }
            TeamAction::Inspect(key) => {
                kept.inspect = (kept.inspect.as_ref() != Some(&key)).then_some(key);
            }
            TeamAction::MemberTask(key) => {
                if let Some(key) = key_of(&key)
                    && let Some((task, _)) = self.tasks.linked(key.host.as_deref(), key.session)
                {
                    self.go_to_task(ctx, task);
                }
            }
            TeamAction::Read(key) => {
                if let Some(key) = key_of(&key) {
                    let words = format!("Check {}", title(&key));
                    self.put_question(view, words, Some(key), false);
                }
            }
            TeamAction::Check => {
                let words = match &kept.scope {
                    Some(key) => format!("Check {}", title(key)),
                    None => "What is the latest from each agent?".to_owned(),
                };
                self.put_question(view, words, kept.scope.clone(), false);
            }
            TeamAction::Ask => {
                let text = kept.draft.trim().to_owned();
                let chosen = selected(view, &kept.scope);
                if text.is_empty() || !allowed(view) || chosen.is_empty() {
                    return;
                }
                if asks_for_work(&text) {
                    if view.writes && chosen.iter().any(|one| closed(view, one).is_none()) {
                        self.review_messages(ctx, lead, kept.scope.clone(), None, text, true);
                    }
                } else if self.put_question(view, text, kept.scope.clone(), true) {
                    kept.draft.clear();
                }
            }
            TeamAction::Assign | TeamAction::Review => {
                let text = kept.draft.trim().to_owned();
                self.review_messages(ctx, lead, kept.scope.clone(), None, text, true);
            }
            TeamAction::Message(key) => {
                let Some(key) = key_of(&key) else { return };
                // A draft for another agent never moves to this one.
                let own = kept.scope.as_ref().is_none_or(|scope| *scope == key);
                let text = if own {
                    kept.draft.trim().to_owned()
                } else {
                    String::new()
                };
                self.review_messages(ctx, lead, Some(key), None, text, own);
            }
            TeamAction::HandOff(key) => {
                if let Some(key) = key_of(&key) {
                    self.review_messages(ctx, lead, None, Some(key), String::new(), false);
                }
            }
            TeamAction::Dismiss(turn, key) => {
                if let Some(key) = key_of(&key) {
                    self.change_lead(ctx, wire::Request::Dismiss { lead, turn, key }, "");
                }
            }
            TeamAction::Terminal(key) => {
                if let Some(key) = key_of(&key) {
                    kept.from_page = self.enter_member(ctx, lead, &key);
                    kept.member = Some(key);
                }
            }
            TeamAction::LinkTask => self.link_task(ctx, self.lead_place(lead)),
            TeamAction::TaskLink => self.manage_task_link(ctx, self.lead_place(lead)),
            TeamAction::Sidebar => self.press_beside(ctx, Press::List),
            TeamAction::Focus => self.press_beside(ctx, Press::Focus),
            TeamAction::Geni => {}
            TeamAction::Plan => {}
            TeamAction::ReviewCommand => self.review_command(ctx, self.lead_place(lead)),
        }
    }

    /// Clears the words that went out, unless someone wrote more meanwhile.
    pub(super) fn sent_draft(&mut self, lead: (Option<String>, u64), text: &str) {
        if let Some(kept) = self.leading.kept.get_mut(&lead)
            && kept.draft.trim() == text
        {
            kept.draft.clear();
        }
    }
}

/// The room of the chat: the page, or the place of Ask Geni behind a line.
fn room<R>(ctx: &Context, dock: Option<f32>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let Some(width) = dock else {
        return view::page(ctx, add);
    };
    SidePanel::right("team-session-beside")
        .exact_width(width)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            let place = ui.max_rect();
            let inner = place.with_min_x(place.left() + 1.);
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            body.set_clip_rect(inner.intersect(ui.clip_rect()));
            let result = add(&mut body);
            let line = place.with_max_x(place.left() + 1.);
            let p = view::colors(ui);
            ui.painter().rect_filled(line, 0, p.line);
            result
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_and_the_sheet_keep_their_own_view() {
        let mut kept = Kept::default();
        assert!(kept.shows_terminal(false), "A session opens its terminal.");
        assert!(!kept.shows_terminal(true), "Open Geni opens its chat.");
        kept.show_terminal(false, false);
        assert!(!kept.shows_terminal(false));
        kept.show_terminal(true, true);
        assert!(!kept.shows_terminal(false) && kept.shows_terminal(true));
    }
}
