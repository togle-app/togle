//! The conversation with an agent on a computer, in its order: the days, what
//! a person said and what the agent answered. On the page of a task both
//! sides speak in bubbles.
mod progress;
use super::{
    Density, Earlier, ReplyAction, ReplyDock, TaskPage, Ticks, YouCard,
    day::{day_line, new_day},
    page::{Face, Words},
    replies::{AgentAnswer, GUTTER, ThreadRail, shade},
    steps::chat_steps,
    task_column,
    task_page::{between, keep_scroll, words},
};
use egui::{
    Align, CentralPanel, Color32, Context, Frame, Id, Layout, Margin, Mesh, Rangef, Rect, Ui,
    UiBuilder, Vec2, scroll_area::ScrollAreaOutput,
};
use std::hash::Hash;
use togle_session::ChatMeta;

/// The room between two turns.
const TURN: f32 = 20.;
/// The room between two parts of one turn.
const PART: f32 = 15.;
/// On the page of a task everything stands this far apart.
const REVIEW: f32 = 13.;

/// One message of a conversation.
#[derive(Clone, Copy)]
pub struct Said<'a> {
    pub text: &'a str,
    pub meta: ChatMeta,
    /// It came with pictures.
    pub pictures: bool,
}

pub struct Talk<'a> {
    page: Option<TaskPage>,
    can_quote: bool,
    rail: ThreadRail<'a>,
    /// What the parts use inside. Between them this view sets the room.
    spacing: Vec2,
    /// When the question before was asked.
    asked: Option<u64>,
    begun: bool,
    earlier: Earlier,
    /// Someone asked for the earlier turns.
    asks_earlier: bool,
}

impl<'a> Talk<'a> {
    /// `questions` counts what people said, up to three. A long conversation
    /// gets marks at its side.
    pub fn new(ui: &Ui, scope: Id, task: bool, can_quote: bool, questions: usize) -> Self {
        Self {
            page: task.then(|| TaskPage::of(ui.available_width())),
            can_quote,
            rail: ThreadRail::new(ui, scope, questions),
            spacing: ui.spacing().item_spacing,
            asked: None,
            begun: false,
            earlier: Earlier::Complete,
            asks_earlier: false,
        }
    }

    /// The page of the task that it belongs to.
    pub fn page(&self) -> Option<TaskPage> {
        self.page
    }

    /// Scrolls what `contents` draws over the dock. Returns whether someone
    /// asked for earlier turns.
    pub fn show(
        mut self,
        ui: &mut Ui,
        dock: &ReplyDock,
        earlier: Earlier,
        contents: impl FnOnce(&mut Ui, &mut Self),
    ) -> bool {
        self.earlier = earlier;
        let area = self.rail.scroll(dock.transcript());
        let room = ui.available_rect_before_wrap();
        let pane = room.width();
        // The scroll bar and the marks stand at the edge of the window.
        let mut place = room;
        place.max.x = ui.clip_rect().right();
        let mut view = ui.new_child(UiBuilder::new().max_rect(place));
        // Nothing shows past the lines that enclose the conversation.
        view.visuals_mut().clip_rect_margin = 0.;
        let output = area.show(&mut view, |ui| {
            between(ui, self.column(pane, place), |ui| {
                self.rail.begin(ui);
                ui.spacing_mut().item_spacing.y = 0.;
                let (above, below) = match self.page {
                    Some(page) => (page.above(pane), 29.),
                    None => (12., 14.),
                };
                ui.add_space(above);
                contents(ui, &mut self);
                // The dock keeps one usual gap itself.
                ui.add_space(below - self.spacing.y);
            });
        });
        ui.advance_cursor_after_rect(room.intersect(view.min_rect()));
        if self.page.is_some() {
            keep_scroll(ui, ui.id(), output.state.offset.y);
        }
        self.fade(ui, &output);
        let offered = matches!(earlier, Earlier::Offered | Earlier::Failed);
        self.rail.show(ui, &output, offered) || self.asks_earlier
    }

    /// Where the turns stand in the scroll area.
    fn column(&self, pane: f32, place: Rect) -> Rangef {
        let right = place.right() - GUTTER - self.rail.room();
        match self.page {
            Some(_) => words(pane, Rangef::new(place.left() + 7., right)),
            None => Rangef::new(place.left(), right),
        }
    }

    fn space(&mut self, ui: &mut Ui, turn: bool) {
        if std::mem::replace(&mut self.begun, true) {
            ui.add_space(match (self.page, turn) {
                (Some(_), _) => REVIEW,
                (_, true) => TURN,
                (_, false) => PART,
            });
        }
    }

    fn inside<R>(&self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let spacing = self.spacing;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = spacing;
            contents(ui)
        })
        .inner
    }

    /// Another part of the turn, such as a request.
    pub fn part<R>(&mut self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        self.space(ui, false);
        self.inside(ui, contents)
    }

    /// Leads to what was said before the first turn.
    pub fn earlier(&mut self, ui: &mut Ui) {
        let (label, ready) = match self.earlier {
            Earlier::Complete => return,
            Earlier::Reading => ("Reading earlier messages…", false),
            Earlier::Offered | Earlier::Failed => ("Show earlier", true),
        };
        self.space(ui, true);
        let face = Face::link(ui, Density::Desktop, label);
        let link = ui.with_layout(Layout::top_down(Align::Center), |ui| face.show(ui, ready));
        self.asks_earlier = link.inner.clicked();
        if self.earlier == Earlier::Failed {
            self.note(ui, "Earlier messages are unavailable. Try again.");
        }
    }

    /// Says why nothing else shows.
    pub fn note(&mut self, ui: &mut Ui, text: &str) {
        self.part(ui, |ui| Words::Note.show(ui, Density::Desktop, text));
    }

    /// What a person said. `more` draws its pictures and notes.
    pub fn person(
        &mut self,
        ui: &mut Ui,
        key: impl Hash,
        said: Said<'a>,
        ticks: Ticks,
        more: impl FnOnce(&mut Ui),
    ) {
        self.rail.end_turn(ui.cursor().top());
        if let Some(day) = new_day(said.meta.at, self.asked) {
            self.space(ui, true);
            day_line(ui, &day);
        }
        self.asked = said.meta.at.or(self.asked);
        self.space(ui, true);
        let spacing = self.spacing;
        let card = YouCard {
            text: said.text,
            at: said.meta.at,
            ticks,
            pictures: said.pictures,
            page: self.page,
        };
        self.rail.question(ui, key, card, |ui| {
            ui.spacing_mut().item_spacing = spacing;
            more(ui);
        });
    }

    /// What the agent did and answered. `more` draws its pictures.
    pub fn agent(
        &mut self,
        ui: &mut Ui,
        key: impl Hash,
        said: Said<'a>,
        more: impl FnOnce(&mut Ui),
    ) -> Option<ReplyAction<'a>> {
        ui.push_id(key, |ui| self.answer(ui, said, more)).inner
    }

    fn answer(
        &mut self,
        ui: &mut Ui,
        said: Said<'a>,
        more: impl FnOnce(&mut Ui),
    ) -> Option<ReplyAction<'a>> {
        let (steps, task) = (said.meta.steps, self.page.is_some());
        let answered = !said.text.trim().is_empty();
        let work = |ui: &mut Ui| chat_steps(ui, steps, task);
        // Once the agent has answered, its work shows on request.
        let hides = !task && answered && !steps.is_empty();
        if !hides && !steps.is_empty() {
            self.part(ui, work);
        }
        let id = ui.id().with("activity");
        let open = hides && ui.data(|data| data.get_temp(id)).unwrap_or(false);
        let mut action = None;
        if answered {
            self.space(ui, false);
            let answer = AgentAnswer {
                text: said.text,
                at: said.meta.at,
                can_quote: self.can_quote,
                page: self.page,
                activity: hides.then_some(open),
            };
            action = self.rail.answer(ui, answer);
        }
        if said.pictures {
            self.part(ui, more);
        }
        if open {
            self.part(ui, work);
        }
        if let Some(ReplyAction::Activity(open)) = action {
            ui.data_mut(|data| data.insert_temp(id, open));
            return None;
        }
        action
    }

    /// The last line, while the agent works.
    pub fn progress(&mut self, ui: &mut Ui, working: bool, text: Option<&str>, answered: bool) {
        if let Some(text) = progress::text(working, text, answered) {
            self.part(ui, |ui| progress::line(ui, text));
        }
    }

    /// What goes on below fades out over the foot. At the end every line shows
    /// in full.
    fn fade(&self, ui: &Ui, output: &ScrollAreaOutput<()>) {
        let colors = crate::theme::palette(ui.visuals());
        let (most, paper) = match self.page {
            Some(_) => (24., colors.surface),
            None => (30., colors.bg),
        };
        let view = output.inner_rect;
        let rest = output.content_size.y - view.height() - output.state.offset.y;
        let height = rest.min(most).min(view.height() / 3.);
        if height < 1. {
            return;
        }
        let steps = [
            (view.bottom() - height, Color32::TRANSPARENT),
            (view.bottom(), paper.gamma_multiply(0.92)),
        ];
        let mut mesh = Mesh::default();
        shade(&mut mesh, ui.clip_rect().x_range(), steps);
        ui.painter().add(mesh);
    }
}

/// What stands over the foot of a conversation, one part above the other. The
/// last one stays clear of the edge.
pub fn chat_foot<R>(ui: &mut Ui, task: bool, contents: impl FnOnce(&mut Ui) -> R) -> R {
    if !task {
        return stack(ui, 12., 12., contents);
    }
    let foot = TaskPage::of(ui.available_width()).foot();
    task_column(ui, |ui| stack(ui, 8., foot, contents))
}

fn stack<R>(ui: &mut Ui, gap: f32, foot: f32, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.spacing_mut().item_spacing.y = gap;
    let inner = contents(ui);
    // Below the last part, not a whole gap further down.
    ui.add_space(foot - gap);
    inner
}

/// One line over the reply box.
pub fn foot_line(ui: &mut Ui, words: Words, text: &str) {
    Frame::new()
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| words.show(ui, Density::Desktop, text));
}

/// The room around the terminals of an agent, on every page.
pub const PANE_MARGIN: Margin = Margin::symmetric(15, 14);

/// The pane of one agent, for its conversation and its terminals.
pub fn agent_pane(ctx: &Context) -> CentralPanel {
    let frame = Frame::central_panel(&ctx.style());
    CentralPanel::default().frame(frame.inner_margin(PANE_MARGIN))
}

/// The darker band that a conversation scrolls on, from here to the foot of
/// the pane. It reaches from edge to edge.
pub fn chat_band(ui: &mut Ui) {
    let colors = crate::theme::palette(ui.visuals());
    let top = ui.available_rect_before_wrap().top();
    let sides = ui.clip_rect().x_range();
    let band = Rect::from_x_y_ranges(sides, top..=ui.max_rect().bottom());
    let line = egui::Stroke::new(1_f32, colors.line);
    ui.painter().rect_filled(band, 0, colors.bg);
    ui.painter().hline(sides, band.top() + 0.5, line);
    ui.painter().hline(sides, band.bottom() - 0.5, line);
    ui.add_space(1.);
}
