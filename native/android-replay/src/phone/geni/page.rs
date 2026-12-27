//! Ask Geni on the phone, drawn as the design has it: the computer that
//! answers, the conversation, and what the page asks before something is lost.
use super::{
    super::agents::{Agents, Found},
    Command, Panel, Request,
    conversation::Decision,
    host::Availability,
};
use eframe::egui::{Context, Id, Ui, UiBuilder, text_edit::TextEditState};
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{
        geni::{
            Above, Answer, Ask, Body, Button, Choice, Compose, End, Geni, GeniAction, Head, Lead,
            Mark, Notice, Notices, Part, Review, Room, Row, Send, Step, Talk, Turn, geni, notice,
            phone_welcome, plain, rows as lines, updates,
        },
        route,
        session::alert,
    },
    theme::{Palette, palette},
    ui::{
        AgentMark, GeniMark, Symbol,
        assistant::{
            ASLEEP, Known, OpenPage, Past, runs_on,
            work::{self, Pick, Work},
        },
        take_back, title_without_provider,
    },
    view::{self, El, Look, btn},
};
use togle_session::geni_work::{self, Outcome, Show};

/// Without shared history, the computer keeps this many exchanges for this
/// long after the last answer. The page shows no more than that.
const KEPT: usize = 6;
const LASTS: Duration = Duration::from_secs(20 * 60);

/// What a press in an answer or in a question of the page does.
#[derive(Clone)]
pub(super) enum Act {
    Pick(Pick),
    /// Answers the question about a schedule.
    Answer(String),
    /// Chooses the agent of a schedule, by its place.
    Worker(usize),
    /// Says yes to a review that stands in its answer.
    Approve(Box<geni_work::Review>),
    Decline(String),
    Decide(Decision),
    /// The computers in the settings of this phone.
    Devices,
    /// The settings of Geni.
    Settings,
    /// Takes the line about the last action away.
    Dismiss,
    /// Another computer answers, by its place.
    Computer(usize),
    /// Asks every computer again whether this phone may ask it.
    Again,
    /// Shows the words of an unsent draft.
    Review,
    /// Goes on with it here.
    Take,
    Discard,
    /// Opens a session that an answer lists.
    Session(Found),
}

/// A tool of an account that a computer shares with this phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::phone) struct Connection {
    pub symbol: Symbol,
    /// "Work · Email"
    pub title: String,
    /// "Studio PC · Ready"
    pub detail: String,
}

/// What lies around the page.
#[derive(Clone, Copy, Default)]
pub(in crate::phone) struct Around {
    /// The private checklist of this phone lies below the page.
    pub private: bool,
    /// The list of decisions lies over it.
    pub decisions: bool,
}

/// With less room than this the keyboard is open. The box then comes before
/// the lines around it.
const LOW: f32 = 360.;

/// Below this even the line with the computer leaves. The box names it.
const TIGHT: f32 = 260.;

/// What takes the room below the heading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    /// Whether to leave an unsent question behind.
    Switch,
    /// The computers, while none is chosen.
    Choose,
    /// The chosen computer doesn't answer this phone.
    Away,
    /// A page of its own, such as the settings.
    Open(OpenPage),
    /// A draft from before the access changed.
    Unsent,
    /// Whether to clear the conversation.
    Clear,
    Talk,
}

type Parts<'a> = Vec<Part<'a, Act>>;

/// What the answers are drawn from.
#[derive(Clone, Copy)]
struct Near<'n> {
    p: &'static Palette,
    agents: &'n Agents,
    host: &'n str,
    /// A press can go out now.
    free: bool,
    /// Nothing stands in the box.
    blank: bool,
}

pub(super) fn act<'a>(
    p: &'static Palette,
    look: Look,
    words: &str,
    act: Act,
) -> El<'a, GeniAction<Act>> {
    btn(p, look, words).on(GeniAction::Do(act))
}

impl Panel {
    fn scene(&self, chosen: bool, open: Option<OpenPage>) -> Scene {
        match open {
            _ if self.switching.is_some() => Scene::Switch,
            _ if !chosen => Scene::Choose,
            _ if !self.verified || self.live_scope.is_none() => Scene::Away,
            Some(page) => Scene::Open(page),
            None if self.draft.needs_review() => Scene::Unsent,
            None if self.clearing.is_some() => Scene::Clear,
            None => Scene::Talk,
        }
    }

    /// Draws the page, and says what someone or the page itself needs next.
    pub(super) fn contents(
        &mut self,
        ui: &mut Ui,
        agents: &Agents,
        working: bool,
        around: Around,
    ) -> Option<Command> {
        self.let_go(Instant::now());
        let ctx = ui.ctx().clone();
        self.move_cursor(&ctx);
        let selected = self.selected();
        let mut pages = std::mem::take(&mut self.pages);
        pages.update(|page| self.page_shown(page));
        let top = pages.top();
        self.pages = pages;
        let scene = self.scene(selected.is_some(), top);
        if scene == Scene::Talk {
            self.suggest();
        }
        if matches!(scene, Scene::Switch | Scene::Clear) && take_back(&ctx) {
            self.decide(Decision::Keep);
            ctx.request_repaint();
        }

        let p = view::colors(ui);
        let rect = ui.available_rect_before_wrap();
        let room = Room {
            width: rect.width(),
            height: rect.height(),
            window: ctx.content_rect().height(),
            narrow: true,
        };
        let free = !working || self.flight == super::Flight::Refresh || agents.reading();
        let host = selected.as_ref().map_or("", |(_, name)| name.as_str());
        let last = self.last_turn();
        // The panel keeps the draft while the page works on this copy, because
        // a frame that fails never gives it back.
        let before = self.draft.text.clone();
        let mut draft = before.clone();
        let body = match scene {
            Scene::Switch => Body::Ask(self.switch_page(p, host)),
            Scene::Clear => Body::Ask(self.clear_page(p, host)),
            Scene::Choose => Body::Ask(self.chooser(p, agents, working, !before.is_empty())),
            Scene::Unsent => Body::Ask(self.unsent(p, None)),
            Scene::Open(_) => Body::Own(view::block().id("own").grow()),
            Scene::Away => {
                let server = (selected.as_ref()).is_some_and(|(id, _)| agents.is_server(id));
                Body::Ask(self.away_page(ui, p, (host, server), room.width, &mut draft))
            }
            Scene::Talk => {
                let low = room.height < LOW;
                let mut above = Vec::new();
                if !low {
                    above.push(self.history_line(host));
                }
                if around.private {
                    above.push(Above::Private);
                }
                let (decisions, unseen) = self.decisions;
                Body::Talk(Talk {
                    above,
                    trail: Vec::new(),
                    welcome: phone_welcome(),
                    earlier: None,
                    older: self.messages.has_earlier(),
                    turns: self.turns(Near {
                        p,
                        agents,
                        host,
                        free,
                        blank: before.is_empty(),
                    }),
                    reveal: last.is_some() && last != self.revealed,
                    notes: self.notes(p),
                    notices: (!low).then_some(Notices { decisions, unseen }),
                    compose: self.compose(ui, host, room.width, &mut draft),
                })
            }
        };
        let page = Geni {
            name: self.name().to_owned(),
            manage: false,
            mark: GeniMark::Online { turning: true },
            // Every other page says itself what computer it is about.
            head: match scene {
                Scene::Open(_) => Head::Plain,
                Scene::Talk if room.height < TIGHT => Head::Plain,
                _ => self.head(agents, selected.as_ref()),
            },
            body,
        };
        let seen = view::show(ui, rect, geni(p, page, room));
        ui.advance_cursor_after_rect(rect);
        self.draft.text = draft;
        self.revealed = last;
        if self.draft.text != before {
            self.edited();
        }

        let names: Vec<_> = self.hosts.iter().map(|(_, name)| name.as_str()).collect();
        let chosen = selected.as_ref().map(|(id, _)| id.as_str());
        let chosen = self
            .hosts
            .iter()
            .position(|(id, _)| Some(id.as_str()) == chosen);
        if let Some(at) = view::pick(seen.answer("computer"), &names, chosen) {
            self.switch_to(at);
            ctx.request_repaint();
        }
        let mut command = None;
        let mut sent = false;
        let own = seen.place("own");
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                GeniAction::Send => sent = true,
                action => command = self.press(&ctx, action, &mut sent).or(command),
            }
        }
        if command.is_none()
            && let Some((desktop, _)) = &selected
        {
            command = self.server_request(desktop, working);
        }
        if let (Some(place), Scene::Open(open)) = (own, scene) {
            let own = UiBuilder::new().max_rect(place);
            let asked = ui.scope_builder(own, |ui| {
                self.own_page(ui, open, agents, selected.as_ref(), working)
            });
            let command = command.or(asked.inner);
            return command.or_else(|| self.leads());
        }
        if scene == Scene::Clear && command.is_none() && !working {
            // A question about the conversation needs the current one.
            let (desktop, _) = selected?;
            let scope = self.live_scope.clone()?;
            let command = self.messages.take_request()?;
            let request = Request::History { scope, command };
            return Some(Command::Request(desktop, request));
        }
        if scene != Scene::Talk {
            return command;
        }
        let (desktop, name) = selected?;
        self.dialogs(&ctx, agents, &desktop, &name);
        let command = command.or_else(|| self.leads());
        if command.is_some() {
            return command;
        }
        let scope = self.live_scope.clone()?;
        let command =
            self.follow_chat(ui, agents, &desktop, scope, working, sent, around.decisions);
        // The words that went out now can be a command that leads elsewhere.
        command.or_else(|| self.leads())
    }

    /// The cursor stays where someone writes when a question came before it.
    fn move_cursor(&mut self, ctx: &Context) {
        let letters = std::mem::take(&mut self.inserted);
        let editor = self.draft.editor();
        if letters > 0
            && let Some(mut state) = TextEditState::load(ctx, editor)
            && let Some(mut range) = state.cursor.char_range()
        {
            range.primary.index += letters;
            range.secondary.index += letters;
            state.cursor.set_char_range(Some(range));
            state.store(ctx, editor);
        }
    }

    /// The other place that a command opens.
    fn leads(&mut self) -> Option<Command> {
        if std::mem::take(&mut self.settings) {
            return Some(Command::Settings { devices: false });
        }
        if let Some(activity) = self.overview.take() {
            return Some(Command::Overview { activity });
        }
        self.planning.take().map(Command::PlanGoal)
    }

    /// What came of a press, when something else has to follow it.
    fn press(
        &mut self,
        ctx: &eframe::egui::Context,
        action: GeniAction<Act>,
        sent: &mut bool,
    ) -> Option<Command> {
        match action {
            GeniAction::Close => return Some(Command::Close),
            GeniAction::Older => self.messages.want_earlier(),
            GeniAction::Sessions => return Some(Command::Sessions),
            GeniAction::Settings => return Some(Command::Settings { devices: false }),
            GeniAction::Decisions => return Some(Command::Overview { activity: false }),
            GeniAction::Activity => return Some(Command::Overview { activity: true }),
            GeniAction::Tools => return Some(Command::Tools),
            GeniAction::Clear => self.clearing = Some(self.messages.seen()),
            GeniAction::Stop => self.stopping = self.ticket.clone(),
            GeniAction::Unfold(at) => {
                let key = self.messages.past().nth(at).map(|past| past.key);
                self.unfolded.extend(key);
            }
            GeniAction::Copy(at) => {
                if let Some(past) = self.messages.past().nth(at) {
                    ctx.copy_text(past.answer.to_owned());
                }
            }
            GeniAction::Suggest(at) => *sent |= self.take_suggestion(at),
            GeniAction::Do(act) => return self.do_act(act, sent),
            _ => {}
        }
        None
    }

    fn do_act(&mut self, act: Act, sent: &mut bool) -> Option<Command> {
        match act {
            Act::Pick(Pick::Scheduled) => return Some(Command::ViewSchedule),
            Act::Pick(Pick::OpenTask(task)) => return Some(Command::OpenTask(task)),
            Act::Pick(Pick::StopTodos) => self.stop_todos(),
            Act::Pick(pick) => {
                if let Some(scope) = self.current_scope() {
                    self.pick_work(scope, pick);
                }
            }
            Act::Answer(words) => {
                self.asked = Some(words);
                *sent = true;
            }
            Act::Worker(at) => self.worker = at,
            Act::Approve(review) => self.work.approve(*review),
            Act::Decline(ticket) => {
                self.messages.settle(std::slice::from_ref(&ticket));
                self.work.decline(ticket);
            }
            Act::Decide(decision) => self.decide(decision),
            Act::Devices => return Some(Command::Settings { devices: true }),
            Act::Settings => return Some(Command::Settings { devices: false }),
            Act::Dismiss => {
                self.error = None;
                self.completed = None;
            }
            Act::Computer(at) => self.switch_to(at),
            Act::Again => {
                self.reset_discovery();
                return self.discover();
            }
            Act::Review => self.draft.reveal(),
            Act::Take => {
                self.draft.restore();
                self.skills.edited(&self.draft.text);
            }
            Act::Discard => {
                self.draft.discard();
                self.skills.edited("");
            }
            Act::Session(found) => {
                return Some(Command::Session {
                    device: found.device,
                    key: found.key,
                    geni: found.geni,
                });
            }
        }
        None
    }

    /// The pages that keep their own look in the place below the heading.
    fn own_page(
        &mut self,
        ui: &mut Ui,
        page: OpenPage,
        agents: &Agents,
        selected: Option<&(String, String)>,
        working: bool,
    ) -> Option<Command> {
        ui.reset_style();
        ui.spacing_mut().item_spacing.y = 0.;
        if let Some(text) = &self.error {
            let p = palette(ui.visuals());
            let gone = btn(p, Look::Text, "Dismiss").ink(p.warn).on(());
            let line = view::show_flow(ui, alert(p, Symbol::Alert, text, gone));
            if !line.actions.is_empty() {
                self.error = None;
            }
        }
        let (desktop, _) = selected?;
        let scope = self.live_scope.clone()?;
        self.page(ui, page, agents, desktop, scope, working)
    }

    /// Forgets the exchanges that the computer no longer keeps for this phone.
    pub(super) fn let_go(&mut self, now: Instant) {
        if self.shared_history || self.messages.is_empty() {
            self.spoke = None;
            return;
        }
        self.messages.keep_last(KEPT);
        let last = self.last_turn();
        let since = match &self.spoke {
            Some((turn, since)) if *turn == last => *since,
            _ => now,
        };
        self.spoke = Some((last, since));
        if self.ticket.is_none() && now.duration_since(since) >= LASTS {
            self.messages.clear();
            self.todos = Default::default();
            self.previous = None;
            self.spoke = None;
        }
    }

    /// The last turn, by its place in the conversation and its question.
    fn last_turn(&self) -> Option<(usize, Id)> {
        let count = self.messages.past().len();
        if let Some(prompt) = &self.submitted {
            return Some((count + 1, Id::new(shown(prompt))));
        }
        let last = self.messages.past().next_back()?;
        Some((count, Id::new(last.question)))
    }

    fn head(&self, agents: &Agents, selected: Option<&(String, String)>) -> Head {
        let Some((id, name)) = selected else {
            let (standing, online) = self.nobody();
            return Head::Computer {
                symbol: Symbol::Monitor,
                name: "Choose a computer".to_owned(),
                online,
                standing: standing.to_owned(),
            };
        };
        let standing = match self.status.get(id) {
            _ if self.verified => "Connected",
            None | Some(Availability::Ready) => "Checking…",
            Some(Availability::Offline) => "Offline",
            Some(_) => "Access off",
        };
        Head::Computer {
            symbol: match agents.is_server(id) {
                true => Symbol::Server,
                false => Symbol::Monitor,
            },
            name: name.clone(),
            online: self.verified,
            standing: standing.to_owned(),
        }
    }

    fn history_line(&self, host: &str) -> Above {
        Above::History {
            temporary: !self.shared_history,
            words: match self.shared_history {
                true => format!("Saved history shared with {host}."),
                false => {
                    "Temporary chat · Last 6 exchanges. Clears after 20 minutes without a new reply."
                        .to_owned()
                }
            },
        }
    }

    fn switch_page<'a>(&self, p: &'static Palette, host: &str) -> Ask<'a, Act> {
        let to = self.switching.as_ref().and_then(|to| {
            let mut hosts = self.hosts.iter();
            hosts.find(|(id, _)| id == to).map(|(_, name)| name)
        });
        let from = match host {
            "" => "another computer",
            host => host,
        };
        Ask {
            title: format!("Switch to {}?", to.map_or("this computer", String::as_str)),
            words: vec![format!(
                "Your unsent question belongs to {from}. It will stay here unless you discard it."
            )],
            warning: None,
            own: None,
            wide: None,
            buttons: vec![
                act(
                    p,
                    Look::Outline,
                    "Keep my draft",
                    Act::Decide(Decision::Keep),
                ),
                act(
                    p,
                    Look::Danger,
                    "Discard draft and switch",
                    Act::Decide(Decision::Go),
                ),
            ],
        }
    }

    fn clear_page<'a>(&self, p: &'static Palette, host: &str) -> Ask<'a, Act> {
        let keep = |words: &str| act(p, Look::Outline, words, Act::Decide(Decision::Keep));
        let mut ask = Ask {
            title: "Nothing to clear".to_owned(),
            words: Vec::new(),
            warning: None,
            own: None,
            wide: None,
            buttons: vec![keep("Done")],
        };
        let Some(Some(seen)) = &self.clearing else {
            return ask;
        };
        let changed = self.messages.seen().as_ref() != Some(seen);
        let (title, what, yes) = match self.messages.is_saved() {
            true => (
                "Clear saved conversation?",
                format!("This clears this conversation on {host} and devices sharing its history."),
                "Clear saved chat",
            ),
            false => (
                "Clear temporary chat?",
                format!("This removes the recent phone exchanges on {host}."),
                "Clear temporary chat",
            ),
        };
        ask.title = title.to_owned();
        ask.words = vec![format!(
            "Main Geni · {what} Your drafts and other conversations stay in place."
        )];
        ask.warning = changed
            .then(|| "The conversation changed. Review it again before clearing.".to_owned());
        let clear = act(p, Look::Danger, yes, Act::Decide(Decision::Go));
        ask.buttons = vec![keep("Cancel"), clear.disabled(changed)];
        ask
    }

    /// The chosen computer did not confirm this phone's access. The phone
    /// asks it again by itself, and sends nothing else.
    fn away_page<'a>(
        &self,
        ui: &Ui,
        p: &'static Palette,
        (host, server): (&str, bool),
        width: f32,
        draft: &'a mut String,
    ) -> Ask<'a, Act> {
        let status = self.status_of_chosen();
        let words = match status {
            None | Some(Availability::Ready) => "Checking access…",
            Some(Availability::Offline) => {
                "Reconnect this computer to continue the same conversation."
            }
            Some(Availability::Denied) => {
                "Allow Geni access for this phone on the managing computer."
            }
            Some(Availability::NoConnection) => {
                "The selected CLI is unavailable. Choose a profile in Geni settings."
            }
        };
        let mut words = vec![words.to_owned()];
        let help = status.and_then(|status| status.guidance(server));
        words.extend(help.map(str::to_owned));
        let mut own = None;
        if self.draft.needs_review() {
            words.push("Your draft is still on this phone.".to_owned());
        } else if matches!(status, Some(Availability::Offline)) || !draft.is_empty() {
            let field = Compose {
                id: self.draft.editor(),
                rows: lines(ui, draft, width - 8.),
                focused: ui.memory(|memory| memory.has_focus(self.draft.editor())),
                hint: format!("Draft for {host}…"),
                draft,
                lead: Lead::Nothing,
                meeting: None,
                clears: false,
                talk: None,
                send: Send::Empty,
                note: String::new(),
            };
            own = Some(held(p, field));
        }
        let wide = match status {
            None | Some(Availability::Ready) => None,
            Some(Availability::NoConnection) => Some(("Geni settings", Act::Settings)),
            Some(_) => Some(("Device access", Act::Devices)),
        };
        Ask {
            title: host.to_owned(),
            words,
            warning: None,
            own,
            buttons: Vec::new(),
            wide: wide.map(|(words, to)| act(p, Look::Soft, words, to)),
        }
    }

    fn compose<'a>(&self, ui: &Ui, host: &str, width: f32, draft: &'a mut String) -> Compose<'a> {
        let editor = self.draft.editor();
        Compose {
            id: editor,
            rows: lines(ui, draft, width),
            hint: format!("Ask on {host}…"),
            focused: ui.memory(|memory| memory.has_focus(editor)),
            lead: Lead::Tools,
            meeting: None,
            clears: !self.messages.is_empty(),
            talk: None,
            send: match () {
                () if self.stopping.is_some() || self.scheduling.is_some() => Send::Busy,
                () if self.ticket.is_some() => Send::Stop,
                () if draft.trim().is_empty() => Send::Empty,
                () => Send::Ready,
            },
            draft,
            note: self.model.clone().unwrap_or_default(),
        }
    }

    /// What Geni says between the conversation and the box.
    fn notes<'a>(&self, p: &'static Palette) -> Vec<El<'a, GeniAction<Act>>> {
        let line = |symbol, ink, words: &str, close| Notice {
            symbol,
            ink,
            words: words.to_owned(),
            press: None,
            close,
        };
        let mut notes = Vec::new();
        if self.scheduling.is_some() {
            notes.push(line(Symbol::Clock, p.muted, "Saving the schedule…", None));
        }
        if let Some(words) = &self.completed {
            notes.push(line(Symbol::Check, p.ok, words, Some(Act::Dismiss)));
        }
        if let Some(words) = &self.error {
            notes.push(line(Symbol::Info, p.warn, words, Some(Act::Dismiss)));
        } else if let Some(words) = self.messages.problem() {
            notes.push(line(Symbol::Info, p.warn, words, None));
        }
        notes.into_iter().map(|one| notice(p, one)).collect()
    }

    /// The oldest turn comes first, and the last one stands open.
    fn turns<'a>(&self, near: Near<'_>) -> Vec<Turn<'a, Act>> {
        let count = self.messages.past().len();
        let waits = self.submitted.is_some();
        let mut turns = Vec::with_capacity(count + 1);
        for (index, past) in self.messages.past().enumerate() {
            let last = !waits && index + 1 == count;
            let open = last || self.unfolded.contains(&past.key);
            turns.push(Turn {
                question: Some(past.question.to_owned()),
                copy: open && past.known.is_none() && !past.answer.trim().is_empty(),
                answer: match open {
                    true => Answer::Open(self.told(near, &past, last)),
                    false => Answer::Folded("Show answer".to_owned()),
                },
            });
        }
        if let Some(prompt) = &self.submitted {
            turns.push(Turn {
                question: Some(shown(prompt).to_owned()),
                answer: Answer::Open(self.working()),
                copy: false,
            });
        }
        turns
    }

    fn told<'a>(&self, near: Near<'_>, past: &Past<'_>, last: bool) -> Parts<'a> {
        let Near {
            p,
            agents,
            host,
            free,
            blank,
        } = near;
        let mut parts = Vec::new();
        match past.known {
            Some(Known::Scheduled(Ok(receipt))) => {
                parts.push(Part::Title(receipt.title.clone()));
                parts.push(plain(receipt.line.clone()));
                parts.push(schedules());
            }
            Some(Known::Scheduled(Err(problem))) => parts.push(plain(problem.clone())),
            Some(Known::Tools) => parts.push(Part::Own(self.connections(p))),
            Some(Known::Asleep) => parts.extend(asleep()),
            Some(Known::Updates(asked)) => {
                let found = agents.matching(asked).into_iter();
                parts.extend(updates(found.map(session)));
            }
            _ if past.answer.trim().is_empty() => {}
            _ => parts.push(Part::Prose(past.key, past.answer.to_owned())),
        }
        if let Some((task, stops)) = past.todo {
            let press = |look, words, pick| Part::Button(Button::new(look, words, Act::Pick(pick)));
            parts.extend(task.map(|task| press(Look::Soft, "Open task", Pick::OpenTask(task))));
            if stops {
                parts.push(press(Look::Text, "Stop after this task", Pick::StopTodos));
            }
        }
        if let Some(status) = past.status {
            self.schedule_answer(host, status, last, free, &mut parts);
        }
        if let Some((outcome, fresh)) = past.outcome {
            self.outcome(host, outcome, fresh, free, &mut parts);
            if last && blank && free {
                parts.extend(outcome.replies.iter().map(|words| {
                    Part::Step(Step {
                        words: words.clone(),
                        symbol: Symbol::ArrowRight,
                        size: 14.,
                        press: Act::Pick(Pick::Draft(words.clone())),
                    })
                }));
            }
        }
        parts
    }

    /// What the computer says about a schedule. It takes the answer to the
    /// last question only.
    fn schedule_answer(
        &self,
        host: &str,
        status: &str,
        last: bool,
        free: bool,
        parts: &mut Parts<'_>,
    ) {
        let Some(review) = self.messages.schedule_review().filter(|_| last) else {
            parts.push(Part::Title("Scheduled tasks".to_owned()));
            parts.push(plain(status));
            parts.push(schedules());
            return;
        };
        if review.expired {
            let words = "This schedule review expired. Request a new review.";
            parts.push(plain(status));
            parts.push(Part::Warning(words.to_owned()));
            return;
        }
        let free = free && self.pending_send.is_none() && self.ticket.is_none();
        let chosen = self.worker.min(review.options.len().saturating_sub(1));
        let choices = review.options.iter().enumerate();
        let choices = choices.map(|(index, worker)| Choice {
            words: worker.clone(),
            on: index == chosen,
            press: Act::Worker(index),
        });
        let yes = match review.confirm {
            Some(words) => (words, words.to_owned()),
            None => ("Use this agent", (chosen + 1).to_string()),
        };
        parts.push(Part::Review(Review {
            title: format!("Schedule on {host}"),
            facts: vec![status.to_owned()],
            choices: choices.collect(),
            buttons: vec![
                Button::new(Look::Primary, yes.0, Act::Answer(yes.1)).enabled(free),
                Button::new(Look::Text, "Cancel", Act::Answer("Cancel".to_owned())).enabled(free),
            ],
        }));
    }

    /// The sessions behind an answer, the page that shows more, and what Geni
    /// can do after a yes.
    fn outcome(
        &self,
        host: &str,
        outcome: &Outcome,
        fresh: bool,
        free: bool,
        parts: &mut Parts<'_>,
    ) {
        if !outcome.missing.is_empty() {
            let names = outcome.missing.join(", ");
            parts.push(Part::Small(format!("No reply from {names}")));
        }
        parts.extend(outcome.sources.iter().map(|row| {
            let title = title_without_provider(&row.title, Some(row.agent));
            let target = row.target.clone();
            Part::Row(Row {
                mark: Mark::Tool(AgentMark::from(row.agent)),
                title: title.to_owned(),
                strong: false,
                detail: runs_on(row, title, host),
                end: End::Arrow(14.),
                press: Act::Pick(Pick::Show(Show::Session { target })),
            })
        }));
        if fresh {
            let free = free && self.work.available() && !self.work.writing();
            parts.extend(outcome.reviews.iter().map(|one| self.offer(one, free)));
        } else if !outcome.reviews.is_empty() {
            let words = "This review expired. Ask for a new one.";
            parts.push(Part::Small(words.to_owned()));
        }
        if let Some(show) = &outcome.show
            && let Some(words) = work::link(show)
        {
            let press = Act::Pick(Pick::Show(show.clone()));
            parts.push(Part::Button(Button::new(Look::Soft, words, press)));
        }
    }

    /// A review that the answer shows as a whole takes the yes right there.
    /// Any other one has a page of its own.
    fn offer<'a>(&self, review: &geni_work::Review, free: bool) -> Part<'a, Act> {
        if !Work::plain(review) || review.confirm.is_empty() {
            let press = Act::Pick(Pick::Review(Box::new(review.clone())));
            let button = Button::new(Look::Soft, review.button.clone(), press);
            return Part::Button(button.enabled(free));
        }
        let facts = review.facts.iter().map(|fact| match fact.label.as_str() {
            "" => fact.value.clone(),
            label => format!("{label}: {}", fact.value),
        });
        let mut facts: Vec<_> = facts.collect();
        if !review.runs_on.is_empty() {
            facts.push(format!("Runs on {}", review.runs_on));
        }
        let yes = match self.work.approving() == Some(&review.ticket) {
            true => format!("Waiting for {}…", review.runs_on),
            false => review.confirm.clone(),
        };
        let no = review.cancel.clone().unwrap_or_else(|| "Not now".into());
        let approve = Act::Approve(Box::new(review.clone()));
        Part::Review(Review {
            title: review.title.clone(),
            facts,
            choices: Vec::new(),
            buttons: vec![
                Button::new(Look::Primary, yes, approve).enabled(free),
                Button::new(Look::Text, no, Act::Decline(review.ticket.clone())).enabled(free),
            ],
        })
    }

    /// What Geni does now, below the part of the answer that exists.
    fn working<'a>(&self) -> Parts<'a> {
        let progress = self.progress.as_ref();
        let text = progress.map_or("", |now| now.text.trim());
        let words = match progress.and_then(|now| now.stage.words()) {
            Some(words) => words,
            None if text.is_empty() => "Working",
            None => "Writing",
        };
        let ticket = self.ticket.as_deref().unwrap_or_default();
        let now = Part::Working {
            words: format!("{words}…"),
            phase: view::phase(ticket),
        };
        if text.is_empty() {
            return vec![now];
        }
        let key = Id::new(("preview", ticket));
        vec![Part::Prose(key, text.to_owned()), now]
    }

    /// `<SharedTools>`: the tools that the computers share with this phone.
    fn connections<'a>(&self, p: &'static Palette) -> El<'a, GeniAction<Act>> {
        let title = match self.connections.is_empty() {
            true => "No shared connections",
            false => "Shared connections",
        };
        let rows = self.connections.iter().map(|one| {
            view::row().gap(9.).kids([
                view::icon(one.symbol, 16.),
                view::block()
                    .grow()
                    .min_w(0.)
                    .kid(view::strong(p, one.title.clone()))
                    .kid(view::small(p, one.detail.clone())),
            ])
        });
        let words = "On your desktop, open Settings to connect tools and choose what to share with this phone.";
        route::rows(0.)
            .m((9., 0., 13.))
            .kid(view::h3(p, title))
            .kids(rows)
            .kid(route::note(p, Symbol::Lock, words))
    }
}

/// The button that leads to the list of schedules.
fn schedules<'a>() -> Part<'a, Act> {
    let press = Act::Pick(Pick::Scheduled);
    Part::Button(Button::new(Look::Soft, "View schedule", press))
}

/// A session that an answer lists.
fn session(found: Found) -> Row<Act> {
    let symbol = match found.geni {
        true => Symbol::GeniSpark,
        false => Symbol::Terminal,
    };
    Row {
        mark: Mark::Icon(symbol),
        title: found.title.clone(),
        strong: false,
        detail: found.detail.clone(),
        end: End::Arrow(14.),
        press: Act::Session(found),
    }
}

/// Explains a limit. It starts nothing and asks no agent.
fn asleep<'a>() -> Parts<'a> {
    let schedules = Act::Pick(Pick::Scheduled);
    vec![
        plain(format!(
            "A computer can’t check anything while it sleeps. {}",
            ASLEEP[0]
        )),
        plain(ASLEEP[1]),
        Part::Buttons(vec![
            Button::new(Look::Soft, "View schedules", schedules),
            Button::new(Look::Text, "View devices", Act::Devices),
        ]),
    ]
}

/// The question as the conversation shows it.
fn shown(sent: &str) -> &str {
    togle_native_terminal::ui::assistant::display_input(sent.trim())
}

/// `.g-input` without its buttons: a draft that waits for its computer.
fn held<'a>(p: &'static Palette, field: Compose<'a>) -> El<'a, GeniAction<Act>> {
    let edge = if field.focused { p.accent } else { p.border };
    let tall = field.rows.clamp(3, 7) as f32 * 20.72;
    let words = view::textarea(p, field.id, field.draft, &field.hint, 14.)
        .h(field.rows.max(3) as f32 * 20.72)
        .wide();
    let writing = view::block()
        .id("writing")
        .pad(5.)
        .no_shrink()
        .h(tall + 10.)
        .when(field.rows > 7, El::scroll)
        .kid(words);
    view::block()
        .border(1., edge)
        .radius(15.)
        .pad((7., 9., 9., 9.))
        .fill(p.paper)
        .no_shrink()
        .kid(writing)
        .kid(view::small(
            p,
            "Draft only. Review and send after reconnecting.",
        ))
}
