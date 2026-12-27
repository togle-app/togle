//! The panel: which computer answers, the conversation, and the box to write
//! in. The page draws it from plain data and says what someone pressed.
use super::{
    Client, Destination, Geni,
    assistant::{self, GoalStep, Known, work::Pick},
    commands::Origin,
    facts::{Around, Beside, Opened, Thing},
};
use crate::{
    devices::PairedSessions,
    tasks::{PanelHead, TaskTab, TaskTarget},
};
use eframe::egui::{self, Context, Id, Key, Modifiers, Rect, Ui};
use std::{collections::HashSet, time::Duration};
use togle_native_terminal::{
    lend,
    pages::accounts::{Area, AreaPress},
    pages::geni::{
        self as page, Above, Body, Compose, GeniAction, Head, Lead, Meeting, Notices, Reading,
        Room, Send, Speech, Talk, Unsent, unsent,
    },
    pages::setup::SetupAction,
    theme::Palette,
    ui::{SessionNames, assistant::Notice, typing},
    view,
};
use togle_session::{
    AttentionId, GeniConnection, GeniScreen, LocalSetup, ScheduledJobs, geni_manage,
    geni_work::Review,
};

mod alerts;
mod areas;
mod asks;
mod context;
mod live;
mod local;
mod notes;
mod plans;
mod talk;
use alerts::Alert;
pub(super) use asks::Asks;
use asks::{Decision, away};
use context::{Offers, Where};
pub(crate) use live::Space;

/// What "Try a two-agent goal" plans.
const SAMPLE_GOAL: &str = "Improve checkout on small screens and check for clipped labels.";

fn desktop_name(paired: &str) -> &str {
    #[cfg(windows)]
    if matches!(paired, "this computer" | "Togle Dev Desktop") {
        static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        if let Some(name) = NAME.get_or_init(|| {
            std::env::var("COMPUTERNAME")
                .ok()
                .filter(|name| !name.trim().is_empty() && !name.chars().any(char::is_control))
        }) {
            return name;
        }
    }
    paired
}

/// What the window knows about the agents and computers around Geni.
pub struct Surroundings<'a> {
    pub names: &'a SessionNames,
    pub folder: &'a str,
    pub paired: &'a PairedSessions,
    pub setup: &'a LocalSetup,
    /// What starts by the clock here. None until the host named it.
    pub jobs: Option<&'a ScheduledJobs>,
    pub around: &'a Around,
}

impl<'a> Surroundings<'a> {
    /// What this computer is called.
    pub(super) fn host(&self) -> &'a str {
        desktop_name(self.paired.computer())
    }
}

/// How the panel shows the conversation now.
#[derive(Default)]
pub(super) struct Sight {
    /// Older answers that someone opened again.
    unfolded: HashSet<Id>,
    /// The turn that the conversation last scrolled to, and its place.
    revealed: Option<(usize, Id)>,
    /// The ticket of a schedule review and the worker that someone marked in
    /// it. The next review starts with its own first one.
    worker: Option<(String, String)>,
    /// The questions are about everything, although a page has something open.
    everything: bool,
    /// The keyboard was in the panel when the last frame ended.
    focused: bool,
    live: live::Live,
}

/// What an answer or a line above the box can do.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Act {
    /// Asks this, as if someone had written it.
    Say(String),
    /// Asks this and answers it from what the window knows.
    Know(String, Known),
    /// Opens the conversation about a letter or an event and asks this there.
    About(Thing, String),
    /// An answer to the schedule review.
    Answer(String),
    Worker(String),
    Pick(Pick),
    Approve(Box<Review>),
    Decline(String),
    Go(Box<Destination>),
    Screen(GeniScreen),
    Alert(Alert),
    Goal(GoalStep),
    /// Plans a goal, with these words to start from.
    Plan(String),
    Close(Line),
    Draft(Previous),
    /// An answer to what the panel asks.
    Decide(Decision),
    /// Changes the form of the first steps.
    Setup(SetupAction),
    /// No further task starts for the request about the to-dos.
    StopTodos,
    /// Goes on with it.
    Resume,
}

impl Act {
    fn go(destination: impl Into<Destination>) -> Self {
        Self::Go(Box::new(destination.into()))
    }
}

/// A line above the box that someone can close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    Problem,
    Done,
}

/// What happens to a draft that was written for another connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Previous {
    Reveal,
    Use,
    Discard,
}

impl Geni {
    /// Beside the page, or over it in a smaller window.
    pub(super) fn place(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let shown = lend::part(
            self,
            |geni| &mut geni.dock,
            |geni, dock| dock.show(ctx, |ui, room| geni.contents(ui, room, client, around)),
        );
        if shown.left {
            self.close();
        }
        shown.inner
    }

    /// Opens the panel on the tasks of the Tasks page, to work through them
    /// with someone. A second time closes it.
    #[allow(dead_code)]
    pub(crate) fn manage_tasks(&mut self) {
        if self.manages_tasks() {
            self.close();
        } else {
            self.turn_to(None);
            self.manage = true;
            self.open = true;
        }
    }

    /// The panel manages the tasks, so the button for it is marked.
    #[allow(dead_code)]
    pub(crate) fn manages_tasks(&self) -> bool {
        self.open && self.manage
    }

    /// Lends the open panel to a page that takes the place of the
    /// conversation, such as the list of Geni sessions. Says as well whether
    /// someone pressed the page behind it, which closes the panel.
    pub(crate) fn lend<R>(
        &mut self,
        ctx: &Context,
        add: impl FnOnce(&mut Ui, Room) -> R,
    ) -> (R, bool) {
        let shown = lend::part(self, |geni| &mut geni.dock, |_, dock| dock.show(ctx, add));
        if shown.left {
            self.close();
        }
        (shown.inner, shown.left)
    }

    /// The name, the mark and the notices, for a page that borrows the panel.
    pub(crate) fn panel_head(&self) -> PanelHead {
        PanelHead {
            name: self.assistant.name().to_owned(),
            mark: self.mark(),
            notices: self.notices(),
        }
    }

    pub(crate) fn close(&mut self) {
        // What a button of another page said is nowhere else.
        self.put_expansion_back();
        self.open = false;
        self.manage = false;
        self.asked = None;
        self.areas.close();
        self.talks.forget_wanted();
        #[cfg(windows)]
        self.earlier.close();
        self.asks = None;
        // What someone wrote in a dialog is there again when this opens.
        self.dialog.take_if(|dialog| !dialog.edited());
        self.sight.revealed = None;
        self.sight.focused = false;
        self.messages.suspend();
        self.suppress_navigation();
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        room: Room,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        // The page has its own spaces, and a new question starts at its place.
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        if self.shows_live() {
            return self.live(ui, room, client, around);
        }
        ui.style_mut().scroll_animation = egui::style::ScrollAnimation::none();
        #[cfg(windows)]
        self.earlier.load(ui.ctx());
        let rect = ui.max_rect();
        // Inbox or Calendar as a whole, and the accounts' agents, have their
        // own view. The conversation about an item stays this one, and so do
        // the first steps, an earlier conversation and what waits for a
        // decision.
        let free = self.talks.front().is_none()
            && self.talks.settled()
            && !self.start.launch
            && self.asks.is_none()
            && self.reading().is_none()
            && self.draft.previous().is_none();
        // An account's own agent answers without Geni.
        let shows = self.answers() || !self.areas.coordinates();
        if free && shows && self.areas.holds() {
            return self.show_areas(ui, rect, room, client, around);
        }
        let editor = self.draft.editor();
        let writing = self.draft.previous().is_none();
        let mut sends = false;
        if self.escaped(ui) {
            ui.ctx().request_repaint();
            if self.asks.is_none() {
                self.close();
                return None;
            }
            self.decide(Decision::Keep);
        } else if writing {
            sends = assistant::sends(ui, editor);
        }

        let p = view::colors(ui);
        let turn = self.messages.past().next_back();
        let turn = turn.filter(|turn| turn.known.is_some() && !self.waits_here());
        let form = turn.as_ref().map(|turn| (turn.key, turn.known.cloned()));
        self.start.follow(form);
        let before = self.draft.text.clone();
        let last = self.last_turn();
        let reveal = last.is_some() && last != self.sight.revealed;
        let mut draw = |geni: &mut Self, draft: &mut String, time: &mut String| {
            let offers = geni.offers(around);
            let facts = Drawing {
                around,
                p,
                room,
                cancels: client.supports_geni_cancel(),
                reveal,
                blank: draft.is_empty(),
                timing: ui.memory(|memory| memory.has_focus(plans::clock())),
                writing: ui.memory(|memory| memory.has_focus(editor)),
            };
            let (page, offers) = geni.scene(ui, facts, offers, draft, time);
            (view::show(ui, rect, page::geni(p, page, room)), offers)
        };
        let (seen, offers) = lend::part(
            self,
            |geni| &mut geni.start.form.time,
            |geni, time| {
                lend::part(
                    geni,
                    |geni| &mut geni.draft.text,
                    |geni, draft| draw(geni, draft, time),
                )
            },
        );
        let host = around.host();
        self.choose(around, host, seen.answer("account"), seen.answer("agent"));
        if !ui.is_sizing_pass() {
            self.sight.revealed = last;
        }
        if self.draft.text != before {
            self.skills.edited(&self.draft.text);
            self.prompt_error = None;
        }
        self.focus(ui, room, editor);

        let mut opened = None;
        for action in seen.actions {
            ui.ctx().request_repaint();
            opened = self.press(ui, action, client, around, &offers).or(opened);
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(180));
        }
        self.skill_request(client);
        self.goal_request(client);
        if sends && !before.trim().is_empty() {
            // A question on the first screen ends the setup.
            self.end_launch();
            opened = self.submit(ui.ctx(), client, around).or(opened);
        }
        self.read_alerts_in_view(client, around);
        self.sight.focused = focus_in(ui, rect);
        opened
    }

    /// Escape closes the panel while the keyboard is in it, or while it lies
    /// over the page. A list, a dialog or a question closes first.
    fn escaped(&self, ui: &Ui) -> bool {
        let ctx = ui.ctx();
        let free = ctx.memory(|memory| memory.top_modal_layer().is_none())
            && !egui::Popup::is_any_open(ctx);
        free && (self.sight.focused || self.dock.over(ctx))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    }

    /// The box takes the keyboard when the panel opens. On a phone that
    /// would cover half of the conversation.
    fn focus(&mut self, ui: &Ui, room: Room, editor: Id) {
        // The first frame of a new layer only measures it.
        if !self.take_focus || ui.is_sizing_pass() {
            return;
        }
        self.take_focus = false;
        if !room.narrow {
            ui.memory_mut(|memory| memory.request_focus(editor));
            self.focus_after_send = Some(editor);
        }
    }

    /// The last turn, by its place in the conversation and its question. The
    /// answer that arrives doesn't make it another one.
    fn last_turn(&self) -> Option<(usize, Id)> {
        let count = self.messages.past().len();
        if let Some(pending) = self.pending.as_ref().filter(|_| self.waits_here()) {
            let question = assistant::display_input(&pending.message);
            return Some((count + 1, Id::new(question)));
        }
        let last = self.messages.past().next_back()?;
        Some((count, Id::new(context::question(last.question))))
    }

    /// Geni is on here and has its CLI.
    fn answers(&self) -> bool {
        !self.off && !self.missing()
    }

    fn scene<'a>(
        &self,
        ui: &Ui,
        draw: Drawing<'_>,
        mut offers: Offers,
        draft: &'a mut String,
        time: &'a mut String,
    ) -> (page::Geni<'a, Act>, Vec<Act>) {
        let around = draw.around;
        let host = draw.host();
        let body = if let Some(previous) = self.draft.previous() {
            let stuck = "Connect an AI account first. Then you can write on with it.";
            let draft = Unsent {
                text: previous.text.map(str::to_owned),
                stuck: (!self.connected()).then(|| stuck.to_owned()),
                review: Act::Draft(Previous::Reveal),
                take: Act::Draft(Previous::Use),
                discard: Act::Draft(Previous::Discard),
            };
            Body::Ask(unsent(draw.p, draft))
        } else if let Some(problem) = &self.connection_error {
            away(&draw, problem, ("Try again", GeniAction::Help))
        } else if self.off {
            let words = match self.settings_unread {
                true => "Geni is off because Togle could not read its saved settings.",
                false => "Geni is turned off on this computer.",
            };
            away(&draw, words, ("Geni settings", GeniAction::Settings))
        } else if self.missing() {
            let settings = ("Geni settings", GeniAction::Settings);
            away(&draw, geni_manage::MISSING, settings)
        } else if self.talks.front().is_some() && self.topic(around.around).is_none() {
            let words = "This connection changed. Reopen the conversation from its source.";
            away(&draw, words, ("Back to main Geni", GeniAction::Main))
        } else if let Some(asks) = &self.asks {
            Body::Ask(self.ask_page(&draw, asks))
        } else if let Some(old) = self.reading() {
            Body::Read(old)
        } else if self.start.launch {
            Body::Own(self.launch(&draw, draft, time))
        } else {
            let main = self.talks.front().is_none();
            let area = matches!(offers.place, Where::Inbox | Where::Calendar);
            let mut above = Vec::new();
            above.extend(self.item_line(around.around));
            above.append(&mut offers.above);
            Body::Talk(Talk {
                above,
                trail: self.trail(),
                welcome: offers.welcome,
                earlier: self.earlier_button().filter(|_| main),
                older: self.messages.has_earlier(),
                turns: self.turns(&draw, host, time),
                reveal: draw.reveal,
                notes: self.notes(&draw),
                notices: (main && !area).then(|| self.notices()),
                compose: self.compose(ui, &draw, host, draft, offers.place),
            })
        };
        let listed = around.around.tasks.is_some();
        let page = page::Geni {
            name: match self.answers() {
                true => self.assistant.name().to_owned(),
                false => "Geni".to_owned(),
            },
            manage: self.manage && listed,
            mark: self.mark(),
            // The switch shows only on the live meeting and during a call.
            head: match self.shows_live() || around.around.records {
                true => self.modes(around),
                false => Head::Plain,
            },
            body,
        };
        (page, offers.acts)
    }

    fn compose<'a>(
        &self,
        ui: &Ui,
        draw: &Drawing<'_>,
        host: &str,
        draft: &'a mut String,
        place: Where,
    ) -> Compose<'a> {
        let editor = self.draft.editor();
        let model = self
            .connection
            .as_ref()
            .filter(|_| self.connected())
            .and_then(GeniConnection::display_model);
        let topic = self.topic(draw.around.around);
        let manages = self.manage && draw.around.around.tasks.is_some();
        let send = match &self.pending {
            Some(pending) if pending.stops() => Send::Busy,
            Some(_) if draw.cancels && self.waits_here() => Send::Stop,
            Some(_) => Send::Busy,
            None if self.expansion.is_some() => Send::Busy,
            None if draft.trim().is_empty() => Send::Empty,
            None => Send::Ready,
        };
        let hint = match (place, topic) {
            (Where::Tasks(TaskTab::Suggested), _) => "Ask about suggestions…".to_owned(),
            (Where::Tasks(TaskTab::Scheduled), _) => "What should I do and when?".to_owned(),
            (Where::Tasks(TaskTab::All), _) if manages => "Ask about your tasks…".to_owned(),
            (_, Some(topic)) if topic.is_event() => "Ask about this meeting…".to_owned(),
            (_, Some(_)) => "Ask about this thread…".to_owned(),
            (Where::Inbox, None) => "Ask about your inbox…".to_owned(),
            (Where::Calendar, None) => "Ask about your calendar…".to_owned(),
            _ => format!("Ask {} anything…", self.assistant.name()),
        };
        let lead = match (topic, place) {
            (Some(_), _) => Lead::Scope("Only in this conversation".to_owned()),
            (None, Where::Inbox | Where::Calendar) => Lead::Sources,
            _ => Lead::Tools,
        };
        // A meeting that records shows above, and one item keeps to itself.
        let follows = topic.is_none() && !manages && !draw.around.around.records;
        let clears = topic.is_none()
            && !matches!(place, Where::Inbox | Where::Calendar)
            && !self.messages.is_empty();
        Compose {
            id: editor,
            rows: page::rows(ui, draft, draw.room.width),
            draft,
            hint,
            focused: ui.memory(|memory| memory.has_focus(editor)),
            lead,
            meeting: follows.then_some(Meeting { without: None }),
            clears,
            talk: typing::talk(ui.ctx()).map(|talk| {
                let words = match talk.listening {
                    true => "Stop dictation",
                    false => "Voice input",
                };
                Speech {
                    on: talk.listening,
                    label: match talk.key.as_str() {
                        "" => words.to_owned(),
                        key => format!("{words} · {key}"),
                    },
                    ready: talk.ready,
                }
            }),
            send,
            note: match (model, topic) {
                (Some(model), Some(_)) => format!("{host} · {model}"),
                (Some(model), None) => model.to_owned(),
                (None, _) => "No AI model is connected".to_owned(),
            },
        }
    }

    /// `.thread-context`: the line above the conversation about one letter or
    /// event.
    fn item_line(&self, near: &Around) -> Option<Above> {
        let topic = self.topic(near)?;
        let past = topic.is_past();
        let only = match (past, topic.is_event()) {
            (true, true) => "No longer in the calendar",
            (true, false) => "No longer in the Inbox",
            (false, true) => "Meeting prep",
            (false, false) => "This thread only",
        };
        let shown = past || near.open.as_ref().is_some_and(|open| open.id == topic.id);
        let open = match topic.is_event() {
            true => "Open event",
            false => "Open message",
        };
        Some(Above::Item {
            symbol: topic.symbol,
            title: topic.title.clone(),
            place: match topic.place.as_str() {
                "" => only.to_owned(),
                place => format!("{place} · {only}"),
            },
            open: (!shown).then(|| open.to_owned()),
            pinned: self.library.available().then(|| {
                let row = self
                    .talks
                    .front()
                    .and_then(|about| self.conversation(about));
                row.is_some_and(|row| row.pinned)
            }),
            back: self.areas.way_back().unwrap_or_else(|| {
                match near.beside {
                    Beside::Inbox => "Back to Inbox",
                    Beside::Calendar => "Back to Calendar",
                    _ => "Main Geni",
                }
                .to_owned()
            }),
        })
    }

    /// The line above the conversation about the Inbox or the Calendar.
    fn area_press(&mut self, press: AreaPress, around: &Surroundings<'_>) -> Option<Destination> {
        let place = self.place_of(around.around);
        match press {
            AreaPress::Pick => {
                let area = match place {
                    Where::Calendar => Area::Calendar,
                    _ => Area::Inbox,
                };
                return Some(Destination::AccountAgents(area));
            }
            AreaPress::Back => self.areas.coordinating = None,
            AreaPress::Item => {
                let open = around.around.open.as_ref();
                self.turn_to(open.and_then(Opened::about));
            }
            AreaPress::Clear => self.ask_clear(),
        }
        None
    }

    /// What happened with the item lately.
    fn trail(&self) -> Vec<String> {
        let row = self
            .talks
            .front()
            .and_then(|about| self.conversation(about));
        let notes = row.map(|row| row.notes.as_slice()).unwrap_or_default();
        let last = notes.len().saturating_sub(3);
        notes[last..].iter().map(|note| note.text.clone()).collect()
    }

    fn notices(&self) -> Notices {
        let (decisions, unseen) = self.decisions;
        Notices { decisions, unseen }
    }

    fn press(
        &mut self,
        ui: &Ui,
        action: GeniAction<Act>,
        client: &mut Client,
        around: &Surroundings<'_>,
        offers: &[Act],
    ) -> Option<Destination> {
        match action {
            GeniAction::Close => self.close(),
            // The switch that turns Geni on again is on the assistant's page,
            // and so is the choice of its CLI.
            GeniAction::Settings if self.assistant.available() || !self.answers() => {
                return Some(Destination::Assistant);
            }
            GeniAction::Settings => return Some(Destination::AiConnection),
            GeniAction::Help => self.connection_read.again(),
            GeniAction::Context => self.sight.everything = !self.sight.everything,
            GeniAction::Sessions => return Some(Destination::Sessions),
            GeniAction::Clear => self.ask_clear(),
            // The task list goes back to Ask Geni, and a letter or an event
            // to the main conversation.
            GeniAction::Main if self.talks.front().is_none() => self.manage = false,
            GeniAction::Main => self.turn_to(None),
            GeniAction::Area(press) => return self.area_press(press, around),
            GeniAction::Open => {
                let thing = self.topic(around.around).map(|topic| topic.thing.clone());
                return thing.map(Destination::Thing);
            }
            GeniAction::Pin => {
                if let Some(about) = self.talks.front().cloned() {
                    let pinned = self.conversation(&about).is_some_and(|row| row.pinned);
                    self.pin(about.topic, !pinned);
                    self.refreshed = None;
                }
            }
            GeniAction::Decisions => return Some(Destination::Overview { activity: false }),
            GeniAction::Activity => return Some(Destination::Overview { activity: true }),
            GeniAction::Suggest(index) => {
                let act = offers.get(index)?.clone();
                return self.act(ui.ctx(), act, client, around);
            }
            GeniAction::Unfold(index) => return self.unfold(client, around, index),
            GeniAction::Copy(index) => {
                let answer = self.messages.past().nth(index)?.answer.to_owned();
                ui.ctx().copy_text(answer);
            }
            GeniAction::Older => self.messages.want_earlier(),
            #[cfg(windows)]
            GeniAction::Earlier(open) => self.earlier.show(open),
            #[cfg(not(windows))]
            GeniAction::Earlier(_) => {}
            GeniAction::Tools => {
                return self.say(client, around, context::TOOLS.to_owned(), None);
            }
            GeniAction::Sources => {
                return self.know(client, around, "Check sources".to_owned(), Known::Sources);
            }
            GeniAction::Talk => typing::press_talk(ui.ctx(), self.draft.editor()),
            GeniAction::Send => return self.submit(ui.ctx(), client, around),
            GeniAction::Stop => self.stop_answer(client),
            GeniAction::Live(live) => self.turn_live(live),
            GeniAction::Do(act) => return self.act(ui.ctx(), act, client, around),
        }
        None
    }

    fn act(
        &mut self,
        ctx: &Context,
        act: Act,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        match act {
            Act::Say(words) => return self.say(client, around, words, None),
            Act::Know(words, known) => return self.know(client, around, words, known),
            Act::About(thing, words) => self.ask_about(thing, words),
            Act::StopTodos => {
                let folder = self.todo_folder(around);
                let context = self
                    .connection
                    .as_ref()
                    .and_then(|entry| entry.context.as_deref());
                self.todos.stop(client, context, folder);
            }
            Act::Answer(words) => self.ask_model(client, around, words, None),
            Act::Worker(worker) => self.mark_worker(worker),
            Act::Pick(pick) => return self.pick_work(client, pick),
            Act::Approve(review) => self.work.approve(*review),
            Act::Decline(ticket) => {
                self.messages.settle(std::slice::from_ref(&ticket));
                self.work.decline(ticket);
            }
            Act::Go(destination) => return Some(*destination),
            Act::Screen(screen) => {
                self.offered_screen = None;
                return Some(screen.into());
            }
            Act::Alert(alert) => {
                self.mark_read(client, vec![alert.clone()]);
                return match alert {
                    Alert::Agent(id) => Some(Destination::Review(id)),
                    Alert::Work(id) => self.open_insight(client, &id),
                };
            }
            Act::Goal(step) => return self.goals.step(step).map(Destination::Review),
            Act::Plan(words) => return Some(Destination::PlanGoal(words)),
            Act::Close(Line::Problem) => {
                self.prompt_error = None;
                self.error = None;
            }
            Act::Close(Line::Done) => self.completed = None,
            Act::Draft(choice) => {
                match choice {
                    Previous::Reveal => self.draft.reveal(),
                    Previous::Use => self.draft.restore(),
                    Previous::Discard => self.draft.discard(),
                }
                self.take_focus = choice != Previous::Reveal;
            }
            Act::Decide(decision) => self.decide(decision),
            Act::Setup(SetupAction::Apply)
                if self.wants() == Some(Known::Briefing) && !self.start.launch =>
            {
                self.start.form.account = self.brief_account(around);
                self.schedule_brief(client, around);
            }
            Act::Setup(SetupAction::Find) => {
                let account = self.brief_account(around);
                self.start.resume(account);
                return self.set_up(client, around, SetupAction::Find, &[]);
            }
            Act::Setup(SetupAction::Goal) => {
                return Some(Destination::PlanGoal(SAMPLE_GOAL.to_owned()));
            }
            // What someone asks on the first screen ends the setup.
            Act::Setup(SetupAction::Submit) => {
                self.end_launch();
                return self.submit(ctx, client, around);
            }
            Act::Setup(action) => {
                let only = self.wanted();
                return self.set_up(client, around, action, only);
            }
            Act::Resume => self.start.form.later = false,
        }
        ctx.request_repaint();
        None
    }

    /// Sends what is in the box. Commands and some questions need no model.
    pub(super) fn submit(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let editor = self.draft.editor();
        let mut opened = None;
        let free = self.pending.is_none() && self.expansion.is_none();
        if free && !self.draft.needs_review() {
            let words = self.draft.text.trim().to_owned();
            opened = self.take_words(client, around, words, Origin::Box);
        }
        ctx.memory_mut(|memory| memory.request_focus(editor));
        self.leave_box(editor);
        ctx.request_repaint();
        opened
    }

    /// The keys that went back to the box after Send are no edit.
    fn leave_box(&mut self, editor: Id) {
        let sent = self.draft.is_empty() && self.prompt_error.is_none();
        self.focus_after_send = sent.then_some(editor);
    }

    /// Sends what stands in the box. `words` is what it means.
    pub(super) fn submit_words(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
    ) -> Option<Destination> {
        let editor = self.draft.editor();
        let mut opened = None;
        if let Some(command) = self.command_here(around.around, &words) {
            let before = std::mem::take(&mut self.draft.text);
            self.skills.edited("");
            self.task_request = None;
            opened = self.run(client, around, command, &words);
            // What waits for a form, or could not run, stays in the box.
            let waits = self.task_request.is_some();
            if (waits || self.prompt_error.is_some()) && self.draft.is_empty() {
                if waits {
                    self.task_request = Some(before.clone());
                }
                self.draft.text = before;
                self.skills.edited(&self.draft.text);
            }
        } else if let Some(known) = self.known(around.around, &words) {
            self.draft.text.clear();
            self.skills.edited("");
            opened = self.answer_known(client, around, words, known);
        } else {
            let about = self.attach(&words, around.around, None);
            self.send(client, around.folder, around.paired, about);
        }
        self.leave_box(editor);
        opened
    }

    /// The answers of the window itself belong to the main conversation.
    fn known(&self, near: &Around, words: &str) -> Option<Known> {
        let main = self.talks.front().is_none();
        let area = matches!(self.place_of(near), Where::Inbox | Where::Calendar);
        let asked = || self.about_tasks(near, words).or_else(|| Known::of(words));
        // The Inbox and the Calendar start no work on tasks.
        let here = |known: &Known| !area || !matches!(known, Known::Todos { .. });
        main.then(asked).flatten().filter(here)
    }

    /// An answer of the window. Some of them go on to the conversation about
    /// one letter or meeting, which the window knows.
    fn answer_known(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        known: Known,
    ) -> Option<Destination> {
        match known {
            Known::NextMeeting => Some(Destination::NextMeeting(words)),
            Known::Reply(name) => Some(Destination::ReplyTo(name, words)),
            known => {
                let known = self.begun(client, around, known);
                self.answer_here(words, known);
                None
            }
        }
    }

    fn know(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        known: Known,
    ) -> Option<Destination> {
        if self.talks.front().is_some() || self.pending.is_some() {
            return self.say(client, around, words, None);
        }
        self.answer_known(client, around, words, known)
    }

    /// Where the request about the to-dos works.
    fn todo_folder(&self, around: &Surroundings<'_>) -> std::path::PathBuf {
        self.check_folder
            .clone()
            .unwrap_or_else(|| around.folder.into())
    }

    /// Some answers start something first.
    fn begun(&mut self, client: &mut Client, around: &Surroundings<'_>, known: Known) -> Known {
        let Known::Todos { intent, .. } = known else {
            return known;
        };
        let folder = self.todo_folder(around);
        let open = around.around.open.as_ref().and_then(|one| match one.thing {
            Thing::Task(TaskTarget::Local(id)) => Some(id),
            _ => None,
        });
        let context = self
            .connection
            .as_ref()
            .and_then(|entry| entry.context.as_deref());
        let ask = self.todos.ask(client, context, folder, intent, open);
        Known::Todos { intent, ask }
    }

    /// Shows an answer from what the window knows.
    pub(crate) fn answer_here(&mut self, words: String, known: Known) {
        self.prompt_error = None;
        self.offered_screen = None;
        self.messages.known(words, known);
    }

    /// Asks this without touching the draft. While Geni answers something
    /// else, the words go into an empty box. `named` is what the question is
    /// about when nothing in the panel says it.
    pub(super) fn say(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        named: Option<&str>,
    ) -> Option<Destination> {
        if self.pending.is_some() || self.expansion.is_some() {
            if self.draft.is_empty() {
                self.skills.edited(&words);
                self.draft.text = words;
            }
            return None;
        }
        let origin = Origin::Elsewhere(named.map(str::to_owned));
        self.take_words(client, around, words, origin)
    }

    pub(super) fn say_words(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        named: Option<&str>,
    ) -> Option<Destination> {
        if let Some(command) = self.command_here(around.around, &words) {
            return self.run(client, around, command, &words);
        }
        if let Some(known) = self.known(around.around, &words) {
            return self.answer_known(client, around, words, known);
        } else {
            let about = self.attach(&words, around.around, named);
            self.ask_model(client, around, words, about);
        }
        None
    }

    fn ask_model(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        words: String,
        about: Option<String>,
    ) {
        if self.draft.needs_review() {
            return;
        }
        let writes = !self.draft.text.is_empty();
        lend::part(
            self,
            |geni| &mut geni.draft.text,
            |geni, draft| {
                geni.draft.text = words;
                geni.skills.edited(&geni.draft.text);
                geni.send(client, around.folder, around.paired, about);
                if let Some(pending) = &mut geni.pending {
                    pending.typed = false;
                }
                // What could not go out stays in an empty box.
                if !writes {
                    *draft = std::mem::take(&mut geni.draft.text);
                }
            },
        );
        if writes {
            self.skills.edited(&self.draft.text);
        }
    }

    #[cfg(windows)]
    fn earlier_button(&self) -> Option<String> {
        self.earlier.button().map(str::to_owned)
    }

    #[cfg(not(windows))]
    fn earlier_button(&self) -> Option<String> {
        None
    }

    #[cfg(windows)]
    fn reading<'a>(&self) -> Option<Reading<'a, Act>> {
        self.earlier.reading()
    }

    #[cfg(not(windows))]
    fn reading<'a>(&self) -> Option<Reading<'a, Act>> {
        None
    }

    /// The question that the panel answers by itself now. The window reads
    /// what the answer needs.
    pub(crate) fn wants(&self) -> Option<Known> {
        if !self.open || self.waits_here() {
            return None;
        }
        self.messages.past().next_back()?.known.cloned()
    }
}

/// What one frame of the panel is drawn from.
struct Drawing<'a> {
    around: &'a Surroundings<'a>,
    p: &'static Palette,
    room: Room,
    /// The host can stop an answer.
    cancels: bool,
    /// Another turn is the last one now, so the conversation scrolls to it.
    reveal: bool,
    /// Nobody wrote anything yet.
    blank: bool,
    /// Someone changes the time of a briefing.
    timing: bool,
    /// Someone writes in the box.
    writing: bool,
}

impl<'a> Drawing<'a> {
    fn host(&self) -> &'a str {
        self.around.host()
    }
}

/// Whether what has the keyboard stands in the panel.
fn focus_in(ui: &Ui, rect: Rect) -> bool {
    let focused = ui.memory(|memory| memory.focused());
    let response = focused.and_then(|id| ui.ctx().read_response(id));
    response.is_some_and(|response| {
        response.layer_id == ui.layer_id() && rect.contains(response.rect.center())
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::made_up_host::{Held, frame};

    /// What Geni knows beside an empty page.
    pub(in crate::geni) fn alone<R>(draw: impl FnOnce(&Surroundings<'_>) -> R) -> R {
        draw(&Surroundings {
            names: &SessionNames::default(),
            folder: "",
            paired: &PairedSessions::default(),
            setup: &LocalSetup::default(),
            jobs: None,
            around: &Around::default(),
        })
    }

    /// A context without the fonts of the window can't draw the box. It fails
    /// after the panel took the words out to draw them.
    #[test]
    fn the_box_keeps_its_words_when_the_panel_fails_to_draw() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut geni = Geni {
            open: true,
            ..Geni::default()
        };
        #[cfg(windows)]
        geni.earlier.read_nothing();
        geni.draft.text = "And tomorrow?".into();

        let (bare, ready) = (Context::default(), Context::default());
        togle_native_terminal::theme::register_fonts(&ready);
        for (ctx, works) in [(&bare, false), (&ready, true), (&ready, true)] {
            let drawn = frame(ctx, |ctx| {
                let goes = alone(|around| geni.place(ctx, &mut client, around));
                assert!(goes.is_none());
            });
            assert_eq!(drawn, works);
            assert_eq!(geni.draft.text, "And tomorrow?");
        }
        assert!(host.asked().is_empty());
    }
}
