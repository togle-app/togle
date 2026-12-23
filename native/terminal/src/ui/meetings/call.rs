//! The page of one saved call: its name and what can be done with it, its notes and its transcript.
use super::{
    calls::{CallListEvent, call_when, remove},
    give::{CallAgentsEvent, CallAgentsRow, GiveEvent, GiveForm, GiveWorld},
    notes::{NotesEvent, NotesView},
    parts::{Sign, hint, problem, ring},
    transcript::{TranscriptState, transcript},
};
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon, MenuItem,
        glyph::Glyph,
        lines::Passage,
        menu,
        page::{Compact, Face},
        show_menu,
    },
};
use egui::{
    Align, FontId, Id, Key, Layout, Modifiers, Popup, Rect, Response, ScrollArea, Sense, Shape,
    Stroke, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::{
    calls::{Call, CallRow, TITLE_LIMIT, speech},
    planner::agenda::Clock,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CallTab {
    #[default]
    Notes,
    Transcript,
}

impl CallTab {
    const ALL: [Self; 2] = [Self::Notes, Self::Transcript];

    fn label(self) -> &'static str {
        match self {
            Self::Notes => "Notes",
            Self::Transcript => "Transcript",
        }
    }
}

/// What the page keeps between two frames.
#[derive(Default)]
pub struct CallState {
    pub tab: CallTab,
    pub give: GiveForm,
    /// A question to the agents of the call.
    pub question: String,
    /// The name while someone changes it.
    title: Option<String>,
    /// The field gets the focus once.
    fresh: bool,
    asking: Option<(u64, String)>,
    transcript: TranscriptState,
    /// When the notes were copied, in the time of the window.
    copied: Option<f64>,
}

impl CallState {
    /// Opens the page with its name ready to change.
    pub fn renaming(title: &str) -> Self {
        let mut state = Self::default();
        state.rename(title);
        state
    }

    fn rename(&mut self, title: &str) {
        self.title = Some(title.to_owned());
        self.fresh = true;
    }

    /// Whether leaving the page would lose something.
    pub fn unfinished(&self) -> bool {
        self.title.is_some() || !self.question.trim().is_empty()
    }
}

pub struct CallView<'a> {
    /// The call with the lines that arrived.
    pub call: &'a Call,
    /// How many lines it has altogether.
    pub lines: usize,
    pub clock: Clock,
    /// `plan` or `key`, or nothing while no account can write notes.
    pub writer: Option<&'a str>,
    pub todos: &'a [String],
    /// A change is on its way.
    pub busy: bool,
    pub message: Option<(bool, &'a str)>,
    pub give: GiveWorld<'a>,
    /// The agents that have the call.
    pub agents: Option<CallAgentsRow<'a>>,
    /// Voices wait for their names.
    pub names: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallEvent {
    Back,
    Rename(String),
    Remove,
    /// Asks where the call goes as a file.
    Save,
    Names,
    Notes(NotesEvent),
    Give(GiveEvent),
    /// The card that gives the call opens.
    Agents,
    Agent(CallAgentsEvent),
}

const HINT: &str = "Give this call to an existing task or start a new one";

impl CallView<'_> {
    fn row(&self) -> CallRow {
        self.call.row()
    }

    /// Fills the whole place that `ui` has.
    pub fn show(self, ui: &mut Ui, id: Id, state: &mut CallState) -> Option<CallEvent> {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let page = ui.max_rect();
        let title = super::calls::call_title(&self.row(), &self.clock);
        let inner = Rect::from_min_max(page.min + vec2(16., 14.), page.max - vec2(16., 0.));
        let mut top = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id.with("top")));
        top.spacing_mut().item_spacing = Vec2::ZERO;
        let mut event = self.navigation(&mut top, state, &title);
        top.add_space(8.);
        let (chosen, corner) = self.head(&mut top, id, state, &title);
        event = event.or(chosen);
        top.add_space(12.);
        tabs(&mut top, id, &mut state.tab);
        let edge = top.min_rect().bottom() + 12.;
        let below = Rect::from_min_max(pos2(page.left(), edge), page.max);
        let mut body = ui.new_child(UiBuilder::new().max_rect(below).id_salt(id.with("body")));
        let shown = ScrollArea::vertical()
            .id_salt((id, state.tab))
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                let start = ui.cursor().min;
                let width = (page.width() - 32.).max(1.);
                let column = Rect::from_min_size(
                    pos2(page.left() + 16., start.y),
                    vec2(width, f32::INFINITY),
                );
                ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    self.contents(ui, id, state)
                })
                .inner
            });
        event = event.or(shown.inner);
        if shown.state.offset.y > 0.5 {
            fade(ui, Rect::from_min_size(below.min, vec2(page.width(), 14.)));
        }
        if state.give.open {
            let card = id.with("give");
            let chosen = state
                .give
                .show(ui.ctx(), card, self.call.id, corner, &self.give);
            event = event.or(chosen.map(CallEvent::Give));
        }
        if let Some(CallListEvent::Remove(_)) = remove(ui, &mut state.asking) {
            event = Some(CallEvent::Remove);
        }
        event
    }

    fn navigation(&self, ui: &mut Ui, state: &mut CallState, title: &str) -> Option<CallEvent> {
        let size = vec2(ui.available_width(), 25.);
        let (row, response) = ui.allocate_exact_size(size, Sense::hover());
        let back = quiet_button(ui, response.id.with("back"), row, "Back to meetings", false);
        if !self.call.is_live() {
            let name = format!("Remove {title}");
            let words = quiet_button(ui, response.id.with("remove"), row, "Remove", true);
            ui.ctx().accesskit_node_builder(words.id, |node| {
                node.set_label(name.as_str());
            });
            if words.clicked() {
                state.asking = Some((self.call.id, title.to_owned()));
            }
        }
        back.clicked().then_some(CallEvent::Back)
    }

    /// The name and the two buttons. Returns where the card with the agents hangs.
    fn head(
        &self,
        ui: &mut Ui,
        id: Id,
        state: &mut CallState,
        title: &str,
    ) -> (Option<CallEvent>, egui::Pos2) {
        let colors = palette(ui.visuals());
        let mut event = None;
        let ended = !self.call.is_live();
        let now = ui.input(|input| input.time);
        let copied = state.copied.is_some_and(|at| now - at < 1.5);
        if copied {
            let rest = std::time::Duration::from_millis(1_550);
            ui.ctx().request_repaint_after(rest);
        }
        let words = if copied { "Copied" } else { "Share" };
        let share = Face::compact(ui, words, Compact::Plain)
            .named("Share".into())
            .hint("Share this call")
            .tail(Icon::Down);
        let give = Face::compact(ui, "Give to an agent", Compact::Main).hint(if ended {
            HINT
        } else {
            "End the call first"
        });
        let width = ui.available_width();
        let taken = share.size.x + 6. + give.size.x;
        let room = (width - taken - 8.).max(60.);
        let editing = state.title.is_some();
        let words = Passage::new(ui, title, semibold(13.), colors.ink, 18.2, room);
        let height = words.height().max(27.);
        let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let place = Rect::from_min_size(row.min, vec2(room, height));
        if editing {
            if let Some(name) = rename_field(ui, id, state, place) {
                event = Some(CallEvent::Rename(name));
            }
        } else {
            let name = ui.interact(place, id.with("title"), Sense::click());
            let when = call_when(self.call.started_at, &self.clock);
            let length = speech::length(self.call.duration());
            let about = format!("{when} · {length} · click to rename");
            name.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
            ui.ctx().accesskit_node_builder(name.id, |node| {
                node.set_description(about.as_str());
            });
            ring(ui, place, 4, &name);
            let top = place.center().y - words.height() / 2.;
            words.paint(ui, pos2(place.left(), top));
            let edit = name.has_focus()
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F2));
            let options = Popup::context_menu(&name);
            let chosen = show_menu(options, &name, |ui| {
                if MenuItem::new("Rename").show(ui, true) {
                    Some(false)
                } else if MenuItem::new("Delete call").danger().show(ui, ended) {
                    Some(true)
                } else {
                    None
                }
            });
            match chosen.flatten() {
                Some(true) => state.asking = Some((self.call.id, title.to_owned())),
                Some(false) => state.rename(title),
                None if name.clicked() || edit => state.rename(title),
                None => (),
            }
            name.on_hover_text(about);
        }
        let middle = row.center().y;
        let at = |right: f32, face: &Face| {
            let corner = pos2(right - face.size.x, middle - face.size.y / 2.);
            Rect::from_min_size(corner, face.size)
        };
        let main = at(row.right(), &give);
        let corner = pos2(row.right(), row.bottom());
        let open = give.place(ui, response.id.with("give"), main, ended && !self.busy);
        if open.clicked() {
            if state.give.open {
                state.give.open = false;
            } else {
                let members = self.agents.iter().flat_map(|row| row.members);
                state.give.open(members.map(|member| member.session));
                event = Some(CallEvent::Agents);
            }
        }
        let place = at(main.left() - 6., &share);
        let share = share.place(ui, response.id.with("share"), place, true);
        let notes = self.call.notes_text();
        let chosen = menu(&share, |ui| {
            if MenuItem::new("Copy the notes").show(ui, notes.is_some()) {
                Some(false)
            } else if MenuItem::new("Save as a file").show(ui, !self.busy) {
                Some(true)
            } else {
                None
            }
        });
        match chosen.flatten() {
            Some(true) => event = Some(CallEvent::Save),
            Some(false) => {
                if let Some(notes) = notes {
                    ui.ctx().copy_text(notes.to_owned());
                    state.copied = Some(now);
                }
            }
            None => (),
        }
        (event, corner)
    }

    fn contents(&self, ui: &mut Ui, id: Id, state: &mut CallState) -> Option<CallEvent> {
        let mut event = None;
        ui.add_space(2.);
        if let Some((good, text)) = self.message {
            if good {
                hint(ui, text);
            } else {
                problem(ui, text);
            }
            ui.add_space(12.);
        }
        if self.names > 0 {
            let button = Face::compact(ui, "Confirm speaker names", Compact::Plain);
            if button.show(ui, true).clicked() {
                event = Some(CallEvent::Names);
            }
            ui.add_space(12.);
        }
        if let Some(agents) = self.agents
            && !agents.members.is_empty()
        {
            let chosen = agents.show(ui, id.with("agents"), &mut state.question);
            event = event.or(chosen.map(CallEvent::Agent));
            ui.add_space(14.);
        }
        match state.tab {
            CallTab::Notes => {
                let notes = NotesView {
                    call: self.call,
                    said: self.lines > 0,
                    writer: self.writer,
                    todos: self.todos,
                    busy: self.busy,
                };
                match notes.show(ui, id.with("notes")) {
                    Some(NotesEvent::Time(seconds)) => {
                        state.transcript.cite(seconds);
                        state.tab = CallTab::Transcript;
                        ui.ctx().request_repaint();
                    }
                    Some(chosen) => event = Some(CallEvent::Notes(chosen)),
                    None => (),
                }
            }
            CallTab::Transcript => {
                let more = self.call.lines.len() < self.lines;
                transcript(ui, &mut state.transcript, self.call, &self.clock, more);
            }
        }
        ui.add_space(24.);
        event
    }
}

/// The field for the name. Enter and leaving it save, and Escape keeps the old name.
fn rename_field(ui: &mut Ui, id: Id, state: &mut CallState, place: Rect) -> Option<String> {
    let colors = palette(ui.visuals());
    let title = state.title.as_mut()?;
    let field = id.with("rename");
    let line = Stroke::new(1_f32, colors.accent);
    let place = Rect::from_center_size(place.center(), vec2(place.width(), 27.));
    ui.painter()
        .rect(place, 8, colors.bg, line, egui::StrokeKind::Inside);
    let editor = TextEdit::singleline(title)
        .id(field)
        .frame(false)
        .margin(egui::Margin::ZERO)
        .font(semibold(13.))
        .char_limit(TITLE_LIMIT)
        .desired_width(place.width() - 16.);
    let response = ui.put(place.shrink2(vec2(8., 4.4)), editor);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label("Call title");
    });
    if std::mem::take(&mut state.fresh) {
        response.request_focus();
        return None;
    }
    if !response.lost_focus() {
        return None;
    }
    let kept = ui.input(|input| input.key_pressed(Key::Escape));
    let name = state.title.take()?.trim().to_owned();
    (!kept && !name.is_empty()).then_some(name)
}

/// Words that lead away, at the left with an arrow or at the right in the color of a warning.
fn quiet_button(ui: &Ui, id: Id, row: Rect, text: &str, right: bool) -> Response {
    let colors = palette(ui.visuals());
    let font = if right {
        FontId::proportional(12.)
    } else {
        semibold(12.)
    };
    let ink = egui::Color32::PLACEHOLDER;
    let words = Passage::new(ui, text, font, ink, 17., f32::INFINITY);
    let mark = if right { 0. } else { 19. };
    let size = vec2(words.width() + mark + 14., 25.);
    let left = if right {
        row.right() - size.x
    } else {
        row.left() - 7.
    };
    let place = Rect::from_min_size(pos2(left, row.top()), size);
    let response = super::parts::press(ui, place, id, text);
    let over = response.hovered() || response.has_focus();
    let ink = match (right, over) {
        (true, true) => colors.danger,
        (false, true) => colors.ink,
        _ => colors.muted,
    };
    if over {
        ui.painter().rect_filled(place, 6, colors.raised);
    }
    ring(ui, place, 6, &response);
    if !right {
        let sign = Sign::Glyph(Glyph::Before);
        sign.paint(ui, place.left_center() + vec2(14., 0.), 14., ink);
    }
    let top = place.center().y - words.height() / 2.;
    words
        .tinted(ink)
        .paint(ui, pos2(place.left() + 7. + mark, top));
    response
}

/// Notes and Transcript. The arrows, Home and End move between them.
fn tabs(ui: &mut Ui, id: Id, tab: &mut CallTab) {
    let colors = palette(ui.visuals());
    let layout = Layout::left_to_right(Align::Min);
    let row = vec2(ui.available_width(), 26.);
    let mut chosen = None;
    ui.allocate_ui_with_layout(row, layout, |ui| {
        ui.spacing_mut().item_spacing.x = 14.;
        for choice in CallTab::ALL {
            let on = *tab == choice;
            let ink = if on { colors.ink } else { colors.muted };
            let label = choice.label();
            let words = Passage::new(ui, label, semibold(13.), ink, 18.2, f32::INFINITY);
            let size = vec2(words.width(), 26.);
            let (_, rect) = ui.allocate_space(size);
            let button = ui.interact(rect, id.with(("tab", choice)), Sense::click());
            button
                .widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, label));
            ring(ui, rect.expand(2.), 4, &button);
            let words = if button.hovered() {
                words.tinted(colors.ink)
            } else {
                words
            };
            words.paint(ui, rect.min);
            if on {
                let line = Stroke::new(2_f32, colors.accent);
                ui.painter().hline(rect.x_range(), rect.bottom() - 1., line);
            }
            if button.clicked() {
                chosen = Some(choice);
            }
            if button.has_focus() {
                let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
                if pressed(Key::Home) {
                    chosen = Some(CallTab::Notes);
                } else if pressed(Key::End) {
                    chosen = Some(CallTab::Transcript);
                } else if pressed(Key::ArrowLeft) || pressed(Key::ArrowRight) {
                    chosen = CallTab::ALL.into_iter().find(|other| *other != choice);
                }
                if let Some(next) = chosen {
                    let next = id.with(("tab", next));
                    ui.memory_mut(|memory| memory.request_focus(next));
                }
            }
        }
    });
    if let Some(chosen) = chosen {
        *tab = chosen;
        ui.ctx().request_repaint();
    }
}

/// What scrolls under the head fades out instead of being cut.
fn fade(ui: &Ui, place: Rect) {
    let color = palette(ui.visuals()).surface;
    let clear = egui::Color32::TRANSPARENT;
    let mut mesh = egui::Mesh::default();
    for (at, color) in [
        (place.left_top(), color),
        (place.right_top(), color),
        (place.right_bottom(), clear),
        (place.left_bottom(), clear),
    ] {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}
