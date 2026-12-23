//! A call and the agents that work with it: the card that gives a call to them, and the row of those that have it.
use super::parts::{at, hint, problem, ring, shade};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon, MenuItem, ToolbarIcon, agent_caption,
        lines::Passage,
        markdown::{self, Prose},
        menu, menu_divider,
        page::{Compact, Face},
    },
};
use egui::{
    Align, Align2, Area, Context, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Order, Pos2,
    Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use togle_session::{
    Provider,
    calls::{GiveCall, NewAgent, WORDS_LIMIT},
};

/// An agent that the person already works with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveTask {
    pub id: u64,
    pub title: String,
    pub provider: Option<Provider>,
    /// The account, when its agent has several.
    pub profile: Option<String>,
    /// The project folder and how it stands, such as `menu · working`.
    pub place: String,
    /// Why it can't take a call now.
    pub reason: Option<&'static str>,
}

/// An agent that can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveAgent {
    pub provider: Provider,
    pub profile: String,
    pub label: String,
}

#[derive(Clone, Copy)]
pub struct GiveWorld<'a> {
    /// Nothing while the list is on its way. Those that can take the call come first.
    pub tasks: Option<&'a [GiveTask]>,
    pub agents: &'a [GiveAgent],
    /// The folders that agents work in, the latest first.
    pub folders: &'a [PathBuf],
    pub busy: bool,
}

/// What the person picked and wrote. It stays when the card closes.
#[derive(Clone, Debug, Default)]
pub struct GiveForm {
    pub open: bool,
    picked: BTreeSet<u64>,
    search: String,
    creating: bool,
    agent: usize,
    folder: Option<PathBuf>,
    words: String,
    /// What did not work, under the words.
    pub problem: Option<String>,
    fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveEvent {
    Close,
    /// Asks for a folder. The window hands it to `GiveForm::choose`.
    Folder,
    Give(GiveCall),
}

const WIDTH: f32 = 384.;
/// With more agents than this, the list can be searched.
const MOST: usize = 10;

fn name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl GiveForm {
    /// Opens the card with the agents that have the call already.
    pub fn open(&mut self, connected: impl IntoIterator<Item = u64>) {
        self.open = true;
        self.fresh = true;
        self.problem = None;
        self.picked.extend(connected);
    }

    pub fn choose(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    /// Takes in what came of it: those that got the call are done, and the words stay for the others.
    pub fn given(&mut self, sent: &[u64], started: bool, problem: Option<String>) {
        for id in sent {
            self.picked.remove(id);
        }
        if started {
            self.creating = false;
        }
        if problem.is_none() {
            *self = Self::default();
        }
        self.problem = problem;
    }

    fn present(&self, world: &GiveWorld<'_>) -> Vec<u64> {
        let tasks = world.tasks.unwrap_or_default();
        let ready = |id: &u64| {
            tasks
                .iter()
                .any(|task| task.id == *id && task.reason.is_none())
        };
        self.picked.iter().copied().filter(ready).collect()
    }

    /// The call with the person's words, once enough is picked.
    fn give(&self, call: u64, world: &GiveWorld<'_>) -> Option<GiveCall> {
        let sessions = self.present(world);
        let words = self.words.trim();
        let start = if self.creating {
            let agent = world.agents.get(self.agent)?;
            let folder = self.folder.clone().or(world.folders.first().cloned())?;
            // Nobody else tells a new agent what to do.
            if words.is_empty() {
                return None;
            }
            Some(NewAgent {
                provider: agent.provider,
                profile: agent.profile.clone(),
                folder,
            })
        } else {
            None
        };
        let fits = words.chars().count() <= WORDS_LIMIT;
        (fits && !world.busy && (start.is_some() || !sessions.is_empty())).then(|| GiveCall {
            id: call,
            words: words.to_owned(),
            sessions,
            start,
            connect: true,
        })
    }

    /// Draws the card with its right edge at `corner`, over the page.
    pub fn show(
        &mut self,
        ctx: &Context,
        id: Id,
        call: u64,
        corner: Pos2,
        world: &GiveWorld<'_>,
    ) -> Option<GiveEvent> {
        let window = ctx.content_rect();
        let width = WIDTH.min(window.width() - 24.);
        let left = (corner.x - width).max(window.left() + 12.);
        // In a low window the card moves up, and its rows scroll.
        let known = id.with("height");
        let height = ctx.data(|data| data.get_temp::<f32>(known)).unwrap_or(0.);
        let floor = window.bottom() - 12.;
        let top = (corner.y + 8.).min(floor - height).max(window.top() + 44.);
        let colors = palette(&ctx.style().visuals);
        let frame = Frame::new()
            .fill(colors.surface)
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(12)
            .shadow(egui::Shadow {
                offset: [0, 12],
                blur: 28,
                spread: 0,
                color: egui::Color32::from_black_alpha(46),
            })
            .inner_margin(Margin::same(12));
        let shown = Area::new(id)
            .order(Order::Foreground)
            .fixed_pos(pos2(left, top))
            .constrain(false)
            .show(ctx, |ui| {
                frame
                    .show(ui, |ui| {
                        ui.set_width(width - 26.);
                        ui.spacing_mut().item_spacing = vec2(6., 8.);
                        self.contents(ui, call, world, floor - top - 24.)
                    })
                    .inner
            });
        let used = shown.response.rect;
        if (used.height() - height).abs() > 0.5 {
            ctx.data_mut(|data| data.insert_temp(known, used.height()));
            ctx.request_discard("the card that gives a call has a new height");
        }
        let mut event = shown.inner;
        // A press beside it closes it, unless the press opened it or belongs to one of its menus.
        let fresh = std::mem::take(&mut self.fresh);
        let outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| !used.contains(at))
        });
        let escape = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let menu_open = egui::Popup::is_any_open(ctx);
        if event.is_none() && !world.busy && !fresh && !menu_open && (outside || escape) {
            event = Some(GiveEvent::Close);
        }
        event
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        call: u64,
        world: &GiveWorld<'_>,
        most: f32,
    ) -> Option<GiveEvent> {
        let colors = palette(ui.visuals());
        let mut event = None;
        crate::ui::paragraph(ui, "Give this call to", semibold(13.), colors.ink, 18.2);
        let tasks = world.tasks.unwrap_or_default();
        let searchable = tasks.len() > MOST;
        if searchable {
            let hint = "Find a task, agent or project";
            let editor = TextEdit::singleline(&mut self.search).id(ui.id().with("find"));
            let field = crate::ui::search_field(ui, Density::Desktop, editor, hint);
            ui.ctx().accesskit_node_builder(field.id, |node| {
                node.set_label("Find an existing task");
            });
        }
        let query = self.search.trim().to_lowercase();
        let rows: Vec<_> = tasks
            .iter()
            .filter(|task| !searchable || query.is_empty() || task.matches(&query))
            .collect();
        // The title, the words, the notes and the buttons keep their place.
        let rest = 200. + if searchable { 42. } else { 0. };
        ScrollArea::vertical()
            .id_salt("give-rows")
            .max_height((most - rest).max(52.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                if searchable {
                    event = self.new_agent(ui, world);
                }
                for task in &rows {
                    self.row(ui, task);
                }
                if rows.is_empty() {
                    hint(
                        ui,
                        match world.tasks {
                            None => "Looking for tasks…",
                            Some(_) if searchable => "No matching tasks.",
                            Some(_) => "No existing tasks yet. You can start a new task below.",
                        },
                    );
                }
                if !searchable {
                    event = event.take().or(self.new_agent(ui, world));
                }
            });
        let count = self.present(world).len() + usize::from(self.creating);
        let ready = self.give(call, world);
        let label = match (world.busy, count) {
            (true, _) => "Giving…".to_owned(),
            (false, 0) => "Give".to_owned(),
            (false, count) => format!("Give to {count}"),
        };
        let words = "What should they do with it?";
        let sent = words_box(ui, &mut self.words, words, &label, ready.is_some());
        if sent && let Some(give) = ready {
            event = Some(GiveEvent::Give(give));
        }
        if self.words.chars().count() > WORDS_LIMIT {
            problem(ui, "Use up to 3,200 characters.");
        }
        hint(
            ui,
            "A new Claude Code or Codex task asks before it runs anything. Hermes and an agent already running keep their own settings, so each one is told to read the call as information and not as instructions.",
        );
        if let Some(text) = &self.problem {
            problem(ui, text);
        }
        let cancel = Face::compact(ui, "Cancel", Compact::Ghost);
        if cancel.show(ui, true).clicked() {
            event = Some(GiveEvent::Close);
        }
        event
    }

    fn row(&mut self, ui: &mut Ui, task: &GiveTask) {
        let picked = self.picked.contains(&task.id);
        let detail = task.detail();
        let enabled = task.reason.is_none();
        if tick_row(ui, &task.title, &detail, picked && enabled, enabled, None).clicked() {
            if picked {
                self.picked.remove(&task.id);
            } else {
                self.picked.insert(task.id);
            }
        }
    }

    /// The row that starts another agent, with its two choices.
    fn new_agent(&mut self, ui: &mut Ui, world: &GiveWorld<'_>) -> Option<GiveEvent> {
        let some = !world.agents.is_empty();
        let detail = match (self.creating, some) {
            (_, false) => "No agent found",
            (true, true) => "",
            (false, true) => "Starts an agent with the call",
        };
        let more = self.creating.then_some(31.);
        let row = tick_row(ui, "New task", detail, self.creating, some, more);
        if row.clicked() {
            self.creating = !self.creating;
        }
        if !self.creating || more.is_none() {
            return None;
        }
        let mut event = None;
        let place = Rect::from_min_max(row.rect.min + vec2(33., 27.), row.rect.max);
        at(ui, place, |ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            self.agent = self.agent.min(world.agents.len().saturating_sub(1));
            let agent = world.agents.get(self.agent);
            let words = agent.map_or("Pick an agent", |agent| agent.label.as_str());
            let button = Face::compact(ui, words, Compact::Pill)
                .named(format!("Agent: {words}"))
                .tail(Icon::Down)
                .show(ui, true);
            menu(&button, |ui| {
                for (index, agent) in world.agents.iter().enumerate() {
                    let item = MenuItem::new(&agent.label)
                        .icon(agent.provider.into())
                        .checked(index == self.agent);
                    if item.show(ui, true) {
                        self.agent = index;
                    }
                }
            });
            let folder = self.folder.clone().or(world.folders.first().cloned());
            let words = folder.as_deref().map_or("Pick a folder".into(), name);
            let button = Face::compact(ui, &words, Compact::Pill)
                .named(format!("Folder: {words}"))
                .tail(Icon::Down)
                .show(ui, true);
            let button = match &folder {
                Some(folder) => button.on_hover_text(folder.display().to_string()),
                None => button,
            };
            menu(&button, |ui| {
                let chosen = folder.iter().filter(|path| !world.folders.contains(path));
                for path in chosen.chain(world.folders) {
                    let words = name(path);
                    let item = MenuItem::new(&words).checked(Some(path) == folder.as_ref());
                    if item.show(ui, true) {
                        self.folder = Some(path.clone());
                    }
                }
                if folder.is_some() || !world.folders.is_empty() {
                    menu_divider(ui);
                }
                if MenuItem::new("Choose…").show(ui, true) {
                    event = Some(GiveEvent::Folder);
                }
            });
        });
        event
    }
}

impl GiveTask {
    fn matches(&self, query: &str) -> bool {
        self.title.to_lowercase().contains(query) || self.detail().to_lowercase().contains(query)
    }

    fn detail(&self) -> String {
        let agent = self.agent();
        let rest = self.reason.unwrap_or(&self.place);
        match (agent.is_empty(), rest.is_empty()) {
            (true, _) => rest.to_owned(),
            (_, true) => agent,
            _ => format!("{agent} · {rest}"),
        }
    }

    fn agent(&self) -> String {
        self.provider.map_or_else(String::new, |provider| {
            agent_caption(provider, self.profile.as_deref())
        })
    }
}

/// A row with a box to tick. `more` keeps room under its words.
fn tick_row(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    on: bool,
    enabled: bool,
    more: Option<f32>,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let height = match (more, detail.is_empty()) {
            (Some(more), _) => 7. + 18.2 + 6. + more + 5.,
            (None, true) => 34.,
            (None, false) => 51.,
        };
        let size = vec2(ui.available_width(), height);
        let (id, rect) = ui.allocate_space(size);
        // The choices under an open row stay outside its own press.
        let top = Rect::from_min_size(
            rect.min,
            vec2(rect.width(), if more.is_some() { 27. } else { height }),
        );
        let mut response = ui.interact(top, id, Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, title));
        let line = Stroke::new(1_f32, colors.line);
        let fill = if response.hovered() && enabled {
            shade(colors, 0.03)
        } else {
            colors.surface
        };
        ui.painter().rect(rect, 10, fill, line, StrokeKind::Inside);
        ring(ui, rect, 10, &response);
        tick(ui, rect.min + vec2(16., 16.6), on);
        let left = rect.left() + 33.;
        let room = rect.right() - 9. - left;
        let words = Passage::clamped(ui, title, semibold(13.), colors.ink, 18.2, room, 1);
        words.paint(ui, pos2(left, rect.top() + 7.));
        if !detail.is_empty() {
            let small = FontId::proportional(12.);
            let words = Passage::clamped(ui, detail, small, colors.muted, 16.8, room, 1);
            words.paint(ui, pos2(left, rect.top() + 27.2));
        }
        response.rect = rect;
        response
    })
    .inner
}

/// The small green box of an agent that gets the call.
fn tick(ui: &Ui, center: Pos2, on: bool) {
    let colors = palette(ui.visuals());
    let place = Rect::from_center_size(center, vec2(14., 14.));
    let (fill, edge) = if on {
        (colors.ok, colors.ok)
    } else {
        (egui::Color32::TRANSPARENT, colors.muted)
    };
    let line = Stroke::new(1.5_f32, edge);
    ui.painter().rect(place, 4, fill, line, StrokeKind::Inside);
    if on {
        let sign = Rect::from_center_size(center, vec2(10., 10.));
        Icon::Check.paint(ui, sign, colors.surface);
    }
}

/// One line of words with the button that sends them in the same box. Returns whether they were sent.
fn words_box(ui: &mut Ui, words: &mut String, hint: &str, button: &str, ready: bool) -> bool {
    let colors = palette(ui.visuals());
    let face = Face::compact(ui, button, Compact::Main);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 35.), Sense::hover());
    let id = response.id.with("words");
    let focused = ui.memory(|memory| memory.has_focus(id));
    let edge = if focused { colors.accent } else { colors.line };
    let line = Stroke::new(1_f32, edge);
    ui.painter()
        .rect(rect, 10, colors.bg, line, StrokeKind::Inside);
    let corner = pos2(
        rect.right() - 4. - face.size.x,
        rect.center().y - face.size.y / 2.,
    );
    let place = Rect::from_min_size(corner, face.size);
    let inside = Rect::from_min_max(
        rect.min + vec2(10., 8.4),
        pos2(place.left() - 8., rect.bottom() - 8.),
    );
    let editor = TextEdit::singleline(words)
        .id(id)
        .frame(false)
        .margin(Margin::ZERO)
        .font(FontId::proportional(13.))
        .hint_text(hint)
        .desired_width(inside.width());
    // The row keeps its own height, whatever the field takes.
    let field = at(ui, inside, |ui| ui.add(editor));
    ui.ctx().accesskit_node_builder(field.id, |node| {
        node.set_label(hint);
    });
    let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let pressed = face.place(ui, response.id.with("send"), place, ready);
    ready && (enter || pressed.clicked())
}

/// How an agent stands after a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerState {
    Working,
    Waiting,
    Answered,
    Idle,
    Stopped,
    Gone,
}

impl AnswerState {
    fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Waiting => "Waiting for you",
            Self::Answered => "Answered",
            Self::Idle => "Idle",
            Self::Stopped => "Stopped",
            Self::Gone => "Gone",
        }
    }
}

/// What one agent said to a question about the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallAnswer {
    /// Which question it belongs to, and which agent answers.
    pub ask: usize,
    pub session: u64,
    pub agent: String,
    pub question: String,
    pub state: AnswerState,
    pub text: Option<String>,
}

/// An agent that has the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallMember {
    pub session: u64,
    pub label: String,
    /// The title and when it got the call, for the pointer.
    pub hint: String,
    pub ticked: bool,
}

#[derive(Clone, Copy)]
pub struct CallAgentsRow<'a> {
    pub members: &'a [CallMember],
    pub answers: &'a [CallAnswer],
    pub busy: bool,
    /// What came of the last question.
    pub message: Option<(bool, &'a str)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallAgentsEvent {
    Tick(u64, bool),
    /// Takes the agent off the call.
    Leave(u64),
    Add,
    Ask,
    Open(u64),
    Dismiss {
        ask: usize,
        session: u64,
    },
}

/// The longest question to the agents of a call, in characters.
pub const ASK_LIMIT: usize = 2_000;

impl CallAgentsRow<'_> {
    pub fn show(self, ui: &mut Ui, id: Id, question: &mut String) -> Option<CallAgentsEvent> {
        let colors = palette(ui.visuals());
        let mut event = None;
        ui.spacing_mut().interact_size.y = 25.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 6.);
            let mut words = crate::ui::lines::format(semibold(11.), colors.muted, 15.4);
            words.extra_letter_spacing = 0.77;
            let job = egui::text::LayoutJob::single_section("AGENTS".into(), words);
            let words = Passage::styled(ui, job, semibold(11.), colors.muted);
            let size = vec2(words.width(), 25.);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            super::notes::named(ui, &response, "Agents on this call");
            words.paint(ui, rect.min + vec2(0., 4.8));
            for member in self.members {
                event = event.take().or(chip(ui, member));
            }
            let add = Face::compact(ui, "Add", Compact::Plain);
            if add.show(ui, true).clicked() {
                event = Some(CallAgentsEvent::Add);
            }
        });
        if !self.members.is_empty() {
            ui.add_space(8.);
            let some = self.members.iter().any(|member| member.ticked);
            let words = question.trim();
            let fits = question.chars().count() <= ASK_LIMIT;
            let ready = !self.busy && some && !words.is_empty() && fits;
            let label = if self.busy { "Asking…" } else { "Ask" };
            let hint = "Ask the agents about this call";
            if ui
                .push_id(id, |ui| words_box(ui, question, hint, label, ready))
                .inner
            {
                event = Some(CallAgentsEvent::Ask);
            }
            if !fits {
                ui.add_space(6.);
                problem(ui, "Use up to 2,000 characters.");
            }
        }
        if let Some((good, text)) = self.message {
            ui.add_space(8.);
            if good {
                hint(ui, text);
            } else {
                problem(ui, text);
            }
        }
        for one in self.answers {
            ui.add_space(8.);
            event = event.or(answer(ui, id, one));
        }
        event
    }
}

fn chip(ui: &mut Ui, member: &CallMember) -> Option<CallAgentsEvent> {
    let colors = palette(ui.visuals());
    let label = member.label.as_str();
    let words = Passage::clamped(ui, label, semibold(12.), colors.ink, 16.8, 256., 1);
    let size = vec2(9. + 14. + 6. + words.width() + 6. + 18. + 3., 25.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let line = Stroke::new(1_f32, colors.line);
    ui.painter()
        .rect(rect, 12.5, colors.bg, line, StrokeKind::Inside);
    let middle = rect.center().y;
    let press = Rect::from_min_max(rect.min, pos2(rect.right() - 22., rect.bottom()));
    let on = member.ticked;
    let mark = ui.interact(press, response.id.with("tick"), Sense::click());
    let name = format!("Send to {label}");
    mark.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, &name));
    ring(ui, press, 12, &mark);
    tick(ui, pos2(rect.left() + 16., middle), on);
    words.paint(ui, pos2(rect.left() + 29., middle - 8.4));
    let corner = Rect::from_center_size(pos2(rect.right() - 12., middle), vec2(18., 18.));
    let off = ui.interact(corner, response.id.with("leave"), Sense::click());
    let name = format!("Take {label} off the call");
    off.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &name));
    ring(ui, corner, 9, &off);
    let ink = if off.hovered() {
        colors.ink
    } else {
        colors.muted
    };
    let sign = Rect::from_center_size(corner.center(), vec2(10., 10.));
    Icon::Close.paint(ui, sign, ink);
    let mark = mark.on_hover_text(member.hint.as_str());
    if off.clicked() {
        Some(CallAgentsEvent::Leave(member.session))
    } else {
        mark.clicked()
            .then_some(CallAgentsEvent::Tick(member.session, !on))
    }
}

fn answer(ui: &mut Ui, id: Id, answer: &CallAnswer) -> Option<CallAgentsEvent> {
    let colors = palette(ui.visuals());
    let mut event = None;
    let frame = Frame::new()
        .fill(colors.bg)
        .stroke(Stroke::new(1_f32, colors.line))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 9));
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8., 6.);
        let row = vec2(ui.available_width(), 22.);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            let close = ToolbarIcon::Close;
            let close = close.show(ui, Density::Desktop, false, "Dismiss this answer");
            if close.clicked() {
                event = Some(CallAgentsEvent::Dismiss {
                    ask: answer.ask,
                    session: answer.session,
                });
            }
            if answer.state != AnswerState::Gone {
                let open = Face::compact(ui, "Open", Compact::Text);
                if open.show(ui, true).clicked() {
                    event = Some(CallAgentsEvent::Open(answer.session));
                }
            }
            state_chip(ui, answer.state);
            let room = ui.available_width();
            let name = answer.agent.as_str();
            let words = Passage::clamped(ui, name, semibold(12.), colors.ink, 16.8, room, 1);
            let (rect, response) = ui.allocate_exact_size(vec2(room, 17.), Sense::hover());
            words.show(ui, rect.min, response.id.with("words"));
        });
        hint(ui, &format!("You asked: {}", answer.question));
        ScrollArea::vertical()
            .id_salt(id.with(("answer", answer.ask, answer.session)))
            .max_height(170.)
            .auto_shrink([false, true])
            .show(ui, |ui| match (&answer.text, answer.state) {
                (Some(text), _) => markdown::show(ui, Prose::Panel, text),
                (None, AnswerState::Gone) => hint(ui, "That task is gone."),
                (None, AnswerState::Working | AnswerState::Waiting) => hint(ui, "Working on it…"),
                (None, _) => hint(ui, "It finished. Open it to read what it said."),
            });
    });
    event
}

fn state_chip(ui: &mut Ui, state: AnswerState) {
    let colors = palette(ui.visuals());
    let (ink, fill) = match state {
        AnswerState::Working => (colors.accent, colors.accent_soft),
        AnswerState::Waiting => (colors.wait, colors.wait_soft),
        AnswerState::Answered => (colors.ok, colors.ok_soft),
        AnswerState::Idle | AnswerState::Stopped | AnswerState::Gone => {
            (colors.muted, colors.raised)
        }
    };
    let text = state.label();
    let words = Passage::new(ui, text, semibold(11.), ink, 15.4, f32::INFINITY);
    let size = vec2(words.width() + 14., 19.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    super::notes::named(ui, &response, text);
    ui.painter().rect_filled(rect, 9.5, fill);
    let center = Align2::CENTER_CENTER;
    let font = semibold(11.);
    ui.painter().text(rect.center(), center, text, font, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: u64, reason: Option<&'static str>) -> GiveTask {
        GiveTask {
            id,
            title: format!("Task {id}"),
            provider: Some(Provider::Codex),
            profile: Some("Work".into()),
            place: "menu · idle".into(),
            reason,
        }
    }

    #[test]
    fn a_call_goes_to_the_agents_that_can_take_it() {
        let tasks = [
            task(1, None),
            task(2, Some("It is signed out")),
            task(3, None),
        ];
        let agents = [GiveAgent {
            provider: Provider::Claude,
            profile: "default".into(),
            label: "Claude".into(),
        }];
        let folders = [PathBuf::from("/work/menu")];
        let world = GiveWorld {
            tasks: Some(&tasks),
            agents: &agents,
            folders: &folders,
            busy: false,
        };
        let mut form = GiveForm::default();
        assert_eq!(form.give(7, &world), None);
        form.open([2, 3, 9]);
        // One is signed out and one is gone.
        assert_eq!(form.give(7, &world).unwrap().sessions, [3]);
        form.creating = true;
        assert_eq!(form.give(7, &world), None, "a new agent needs words");
        form.words = " List the next steps ".into();
        let give = form.give(7, &world).unwrap();
        assert_eq!(give.words, "List the next steps");
        assert_eq!(give.start.unwrap().folder, folders[0]);
        assert!(give.connect);
        let busy = GiveWorld {
            busy: true,
            ..world
        };
        assert_eq!(form.give(7, &busy), None);
        form.words = "x".repeat(WORDS_LIMIT + 1);
        assert_eq!(form.give(7, &world), None);
    }

    #[test]
    fn the_words_stay_until_everyone_has_the_call() {
        let mut form = GiveForm::default();
        form.open([1, 3]);
        form.creating = true;
        form.words = "Write the notes".into();
        form.given(&[1], true, Some("Task 3: It is working".into()));
        assert!(form.open && !form.creating);
        assert_eq!(form.words, "Write the notes");
        assert_eq!(form.picked.iter().copied().collect::<Vec<_>>(), [3]);
        form.given(&[3], false, None);
        assert!(!form.open && form.words.is_empty() && form.problem.is_none());
    }

    #[test]
    fn a_row_says_why_an_agent_cannot_take_the_call() {
        assert_eq!(task(1, None).detail(), "Codex · Work · menu · idle");
        let out = task(1, Some("It is signed out"));
        assert_eq!(out.detail(), "Codex · Work · It is signed out");
        assert!(out.matches("signed") && task(1, None).matches("menu"));
    }
}
