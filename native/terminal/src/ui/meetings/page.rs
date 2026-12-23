//! One meeting: its brief or its notes, what Geni said about it, and the box for the next question.
use super::{
    parts::{Sign, Tint, at, fold},
    tasks::{TaskEvent, TaskLink},
};
use crate::{
    theme::{display, palette, semibold},
    ui::{
        ComposerResponse, Density, GeniMark, Icon, MenuItem, MessageAction, MessageComposer,
        ToolbarIcon,
        glyph::Glyph,
        lines::Passage,
        markdown::{self, Prose},
        menu,
        page::{ButtonStyle, Compact, Face},
        task_page::{PageBar, underline},
    },
};
use egui::{Align, FontId, Id, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

/// What the header offers for the call of the meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallButton {
    Nothing,
    /// Writes down the call.
    Start,
    /// The call is being written down.
    Return,
}

/// Something about a meeting that waits for an answer.
#[derive(Clone, Copy)]
pub struct FollowUpRow<'a> {
    pub id: u64,
    pub text: &'a str,
}

/// One question about the meeting and its answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingTurn {
    pub question: String,
    pub answers: Vec<MeetingAnswer>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingAnswer {
    /// Who answered, when it was not Geni.
    pub author: Option<String>,
    pub text: String,
    /// Meetings that the answer names, and what it can open.
    pub links: Vec<String>,
    pub button: Option<String>,
}

/// How far the meeting is.
pub enum MeetingStage<'a> {
    /// Its call is being written down.
    Live,
    Planned {
        brief: Option<&'a str>,
        cancelled: bool,
        sources: usize,
        /// A selected source is gone or says something else by now.
        review: bool,
        outdated: bool,
    },
    Over {
        /// The shared recap, or the notes of the call.
        text: Option<&'a str>,
        /// The page of its call.
        call: bool,
        sources: Option<usize>,
        /// The words of the button that opens the recap.
        recap: Option<&'a str>,
        follow_ups: &'a [FollowUpRow<'a>],
        /// The brief and what was asked before the call ended.
        brief: Option<&'a str>,
        earlier: &'a [MeetingTurn],
    },
}

/// What stands at the foot of the page.
#[derive(Clone, Copy)]
pub enum MeetingFoot<'a> {
    Nothing,
    /// Another call is being written down.
    OtherCall,
    /// Geni can't answer now.
    Guidance {
        text: &'a str,
        button: &'a str,
    },
    Composer {
        ended: bool,
        responding: bool,
    },
}

/// One line of the menu of the meeting.
#[derive(Clone, Copy)]
pub struct MeetingChoice<'a, C> {
    pub choice: C,
    pub label: &'a str,
    pub checked: Option<bool>,
    pub danger: bool,
}

/// The bar over a meeting: its name, its time and what someone can do.
pub struct MeetingHead<'a, C> {
    pub title: &'a str,
    /// The calendar, the day and the time.
    pub detail: &'a str,
    pub tint: Tint,
    /// The page took the place of the list.
    pub alone: bool,
    pub can_edit: bool,
    pub call: CallButton,
    pub choices: &'a [MeetingChoice<'a, C>],
}

pub struct MeetingPage<'a, C> {
    pub title: &'a str,
    /// The calendar, the day and the time.
    pub detail: &'a str,
    pub tint: Tint,
    /// The page took the place of the list.
    pub alone: bool,
    pub can_edit: bool,
    pub call: CallButton,
    /// Nothing for a cancelled meeting.
    pub guests: Option<&'a [String]>,
    /// Why this page can't change it.
    pub elsewhere: Option<&'a str>,
    pub mark: GeniMark,
    /// Geni answers and no question is open.
    pub ready: bool,
    pub stage: MeetingStage<'a>,
    pub task: Option<TaskLink<'a>>,
    /// A follow-up gets its own ways to a task.
    pub follow_up: TaskLink<'a>,
    pub turns: &'a [MeetingTurn],
    /// The question that Geni answers now, and what is there of the answer.
    pub pending: Option<&'a str>,
    pub problem: Option<&'a str>,
    pub foot: MeetingFoot<'a>,
    pub choices: &'a [MeetingChoice<'a, C>],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingEvent<C> {
    Back,
    Edit,
    StartNotes,
    ReturnToCall,
    /// The notes and the transcript of its call.
    Notes,
    Sources,
    Brief,
    Recap,
    Task(TaskEvent),
    FollowUp(u64, TaskEvent),
    /// A link of the answer to one question: turn, answer, link.
    Link(usize, usize, usize),
    /// The button of an answer.
    Act(usize, usize),
    Ask,
    Stop,
    SetUp,
    Choice(C),
}

/// What the page keeps between two frames.
#[derive(Default)]
pub struct MeetingState {
    pub draft: String,
    /// The newest words stay in view after a question.
    follow: bool,
}

const COLUMN: f32 = 660.;

/// The space beside and over the words of a page this wide.
fn inset(page: f32) -> egui::Vec2 {
    if page > 795. {
        vec2(28., 22.)
    } else {
        vec2(16., 14.)
    }
}

/// Where the words of a meeting stand.
fn column(ui: &Ui, page: f32, bottom: f32) -> Rect {
    let inset = inset(page);
    let width = (ui.available_width() - 2. * inset.x).clamp(1., COLUMN);
    let left = ((ui.available_width() - width) / 2.).floor();
    let from = ui.cursor().min + vec2(left, inset.y);
    Rect::from_min_max(from, pos2(from.x + width.floor(), bottom.max(from.y)))
}

/// Draws in the column of a meeting's page, under its head.
pub fn meeting_column<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let place = ui.available_rect_before_wrap();
    let column = column(ui, place.width(), place.bottom() - 14.);
    ui.scope_builder(UiBuilder::new().max_rect(column), add)
        .inner
}

impl<C: Copy> MeetingPage<'_, C> {
    /// Fills the whole place that `ui` has. `extra` belongs under the brief, such as the recordings.
    pub fn show(
        self,
        ui: &mut Ui,
        id: Id,
        state: &mut MeetingState,
        extra: impl FnOnce(&mut Ui),
    ) -> Option<MeetingEvent<C>> {
        let place = ui.max_rect();
        let mut head = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id.with("head")));
        let bar = MeetingHead {
            title: self.title,
            detail: self.detail,
            tint: self.tint,
            alone: self.alone,
            can_edit: self.can_edit,
            call: self.call,
            choices: self.choices,
        };
        let mut event = bar.show(&mut head);
        let top = head.min_rect().bottom();
        let foot_id = id.with("foot-height");
        let foot = ui.data(|data| data.get_temp::<f32>(foot_id)).unwrap_or(0.);
        let bottom = (place.bottom() - foot).max(top);
        let below = Rect::from_min_max(pos2(place.left(), bottom), place.max);
        let mut end = ui.new_child(UiBuilder::new().max_rect(below).id_salt(id.with("foot")));
        event = event.or(self.foot(&mut end, id, state));
        let height = end.min_rect().height();
        let height = if matches!(self.foot, MeetingFoot::Nothing) {
            0.
        } else {
            height
        };
        if (height - foot).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(foot_id, height));
            ui.ctx()
                .request_discard("the foot of the meeting has a new height");
        }
        let body = Rect::from_min_max(pos2(place.left(), top), pos2(place.right(), bottom));
        let mut body = ui.new_child(UiBuilder::new().max_rect(body).id_salt(id.with("body")));
        let above = inset(place.width()).y;
        let shown = ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                let column = column(ui, place.width(), f32::INFINITY);
                ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    event = event.take().or(self.body(ui, id, extra));
                });
                ui.add_space(above);
                if state.follow {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });
        let rest = shown.content_size.y - shown.inner_rect.height() - shown.state.offset.y;
        if ui.input(|input| input.smooth_scroll_delta.y != 0.) {
            state.follow = state.follow && rest < 60.;
        }
        if matches!(event, Some(MeetingEvent::Ask)) {
            state.follow = true;
        }
        event
    }
}

impl<C: Copy> MeetingHead<'_, C> {
    pub fn show(&self, ui: &mut Ui) -> Option<MeetingEvent<C>> {
        let mut event = None;
        let colors = palette(ui.visuals());
        let page = ui.available_rect_before_wrap();
        let (side, gap, size) = match page.width() {
            wide if wide > 795. => (22., 12., 17.),
            middle if middle > 690. => (16., 12., 16.),
            _ => (10., 6., 16.),
        };
        // A name of one line makes it as high as every other header.
        let least = PageBar::height(page.width());
        let row = Rect::from_min_max(
            page.min + vec2(side, 0.),
            pos2(page.right() - side, page.top() + least),
        );
        let layout = Layout::right_to_left(Align::Center);
        let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
        end.spacing_mut().item_spacing.x = 6.;
        if !self.choices.is_empty() {
            let more = ToolbarIcon::More;
            let more = more.show(&mut end, Density::Desktop, false, "Meeting options");
            let chosen = menu(&more, |ui| {
                let mut chosen = None;
                for row in self.choices {
                    let mut item = MenuItem::new(row.label);
                    if let Some(checked) = row.checked {
                        item = item.checked(checked);
                    }
                    if row.danger {
                        item = item.danger();
                    }
                    if item.show(ui, true) {
                        chosen = Some(row.choice);
                    }
                }
                chosen
            });
            event = chosen.flatten().map(MeetingEvent::Choice);
        }
        let (words, meaning) = match self.call {
            CallButton::Nothing => ("", MeetingEvent::StartNotes),
            CallButton::Start => ("Start notes", MeetingEvent::StartNotes),
            CallButton::Return => ("Return to call", MeetingEvent::ReturnToCall),
        };
        if !words.is_empty() {
            let button = Face::action(&end, Density::Desktop, words, ButtonStyle::Primary);
            if button.show(&mut end, true).clicked() {
                event = Some(meaning);
            }
        }
        if self.can_edit {
            let edit = ToolbarIcon::Edit;
            if edit
                .show(&mut end, Density::Desktop, false, "Edit meeting")
                .clicked()
            {
                event = Some(MeetingEvent::Edit);
            }
        }
        let mut left = row.left();
        if self.alone {
            let place = Rect::from_min_size(pos2(left - 4., row.center().y - 15.), vec2(30., 30.));
            let back = at(ui, place, |ui| {
                ToolbarIcon::Back.show(ui, Density::Desktop, false, "Back to meetings")
            });
            if back.clicked() {
                event = Some(MeetingEvent::Back);
            }
            left += 30. + gap - 4.;
        }
        let room = (end.min_rect().left() - gap - left).max(40.);
        let title = Passage::clamped(
            ui,
            self.title,
            display(size),
            colors.ink,
            size * 1.2,
            room,
            2,
        );
        let small = FontId::proportional(12.);
        let detail = Passage::clamped(ui, self.detail, small, colors.muted, 17.4, room - 14., 1);
        let height = least + (title.height() - size * 1.2).max(0.);
        let bar = Rect::from_min_size(page.min, vec2(page.width(), height.round()));
        let id = ui.id().with("meeting-title");
        let top = bar.center().y - (title.height() + 2. + detail.height()) / 2.;
        let middle = top + title.height() + 2. + detail.height() / 2.;
        title.show(ui, pos2(left, top), id);
        self.tint.dot(ui, pos2(left + 4., middle), 8.);
        let below = pos2(left + 14., middle - detail.height() / 2.);
        detail.show(ui, below, id.with("detail"));
        underline(ui, bar);
        ui.advance_cursor_after_rect(bar);
        event
    }
}

impl<C: Copy> MeetingPage<'_, C> {
    fn body(&self, ui: &mut Ui, id: Id, extra: impl FnOnce(&mut Ui)) -> Option<MeetingEvent<C>> {
        self.guest_line(ui);
        self.author(ui);
        let mut event = match &self.stage {
            MeetingStage::Live => {
                words(
                    ui,
                    "This meeting is live. Return to the call for the transcript and private answers.",
                );
                None
            }
            MeetingStage::Planned { .. } => self.planned(ui, id),
            MeetingStage::Over { .. } => self.over(ui, id),
        };
        extra(ui);
        if matches!(self.stage, MeetingStage::Live) {
            return event;
        }
        if let MeetingStage::Over { brief, earlier, .. } = &self.stage
            && (brief.is_some() || !earlier.is_empty())
        {
            ui.add_space(12.);
            let muted = palette(ui.visuals()).muted;
            if fold(
                ui,
                id.with("earlier"),
                "Preparation and live conversation",
                muted,
            ) {
                if let Some(brief) = brief {
                    ui.add_space(6.);
                    markdown::show(ui, Prose::Brief, brief);
                }
                event = event.or(turns(ui, id.with("before"), earlier));
            }
        }
        event = event.or(turns(ui, id.with("turns"), self.turns));
        if let Some(question) = self.pending {
            pending(ui, question);
        }
        event
    }

    fn guest_line(&self, ui: &mut Ui) {
        let Some(guests) = self.guests else {
            return;
        };
        let colors = palette(ui.visuals());
        let font = FontId::proportional(13.);
        let names = std::iter::once("You")
            .chain(guests.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(", ");
        let note = self.elsewhere.map(|text| {
            let small = FontId::proportional(12.);
            Passage::new(ui, text, small, colors.muted, 17.4, f32::INFINITY)
        });
        let taken = note.as_ref().map_or(0., |note| note.width() + 8.);
        let room = (ui.available_width() - 24. - taken).max(80.);
        let names = Passage::new(ui, names, font, colors.muted, 18.9, room);
        let size = vec2(ui.available_width(), names.height());
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let middle = rect.top() + 9.45;
        let icon = pos2(rect.left() + 8., middle);
        Sign::Glyph(Glyph::People).paint(ui, icon, 16., colors.muted);
        names.show(ui, rect.min + vec2(24., 0.), response.id.with("guests"));
        if let Some(note) = note {
            let at = pos2(rect.right() - note.width(), middle - 8.7);
            note.show(ui, at, response.id.with("note"));
        }
        ui.add_space(25.);
    }

    fn author(&self, ui: &mut Ui) {
        let colors = palette(ui.visuals());
        let kind = match &self.stage {
            MeetingStage::Live => "Live meeting",
            MeetingStage::Over { .. } => "Meeting notes",
            MeetingStage::Planned { brief: Some(_), .. } => "Meeting brief",
            MeetingStage::Planned { .. } => "Meeting chat",
        };
        let size = vec2(ui.available_width(), 23.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let center = rect.left_center() + vec2(11.5, 0.);
        self.mark.paint(ui, center, 23.);
        let name = Passage::new(ui, "Geni", semibold(14.), colors.ink, 20.3, f32::INFINITY);
        let at = pos2(rect.left() + 31., rect.center().y - 10.15);
        let next = at.x + name.width() + 8.;
        name.show(ui, at, response.id.with("name"));
        let small = FontId::proportional(12.);
        let kind = Passage::new(ui, kind, small, colors.muted, 17.4, f32::INFINITY);
        kind.show(
            ui,
            pos2(next, rect.center().y - 8.7),
            response.id.with("kind"),
        );
        ui.add_space(15.);
    }

    fn planned(&self, ui: &mut Ui, id: Id) -> Option<MeetingEvent<C>> {
        let MeetingStage::Planned {
            brief,
            cancelled,
            sources,
            review,
            outdated,
        } = self.stage
        else {
            return None;
        };
        match brief {
            Some(brief) => markdown::show(ui, Prose::Brief, brief),
            None if cancelled => words(
                ui,
                "This meeting was cancelled. Your saved preparation is still here.",
            ),
            None => words(
                ui,
                "Prepare an agenda, check progress or decide what to ask.",
            ),
        }
        let mut event = None;
        if !cancelled {
            ui.add_space(17.);
            links(ui, |ui| {
                let label = source_count(sources);
                let pill = Face::compact(ui, &label, Compact::Pill)
                    .glyph(Glyph::Paperclip)
                    .tail(Icon::Down);
                if pill.show(ui, self.ready).clicked() {
                    event = Some(MeetingEvent::Sources);
                }
                let (label, style) = match (review, brief.is_some()) {
                    (true, true) => ("Review sources", Compact::Source),
                    (true, false) => ("Review sources", Compact::Main),
                    (false, true) => ("Refresh brief", Compact::Option),
                    (false, false) => ("Prepare brief", Compact::Main),
                };
                let button = Face::compact(ui, label, style);
                if button.show(ui, self.ready).clicked() {
                    event = Some(if review {
                        MeetingEvent::Sources
                    } else {
                        MeetingEvent::Brief
                    });
                }
                if let Some(task) = self.task {
                    let chosen = task.show(ui, id.with("task"), self.title);
                    event = event.take().or(chosen.map(MeetingEvent::Task));
                }
            });
        }
        if outdated || review {
            ui.add_space(10.);
            note(
                ui,
                "Your sources changed. Review them before relying on this brief.",
            );
        }
        event
    }

    fn over(&self, ui: &mut Ui, id: Id) -> Option<MeetingEvent<C>> {
        let MeetingStage::Over {
            text,
            call,
            sources,
            recap,
            follow_ups,
            ..
        } = &self.stage
        else {
            return None;
        };
        match text {
            Some(text) => markdown::show(ui, Prose::Brief, text),
            None => words(
                ui,
                "Open the recording details to review the transcript and notes.",
            ),
        }
        let mut event = None;
        ui.add_space(17.);
        links(ui, |ui| {
            if *call {
                let button = Face::compact(ui, "Notes and transcript", Compact::Plain);
                if button.show(ui, true).clicked() {
                    event = Some(MeetingEvent::Notes);
                }
            }
            if let Some(count) = sources {
                let label = source_count(*count);
                let button = Face::compact(ui, &label, Compact::Plain).glyph(Glyph::Paperclip);
                if button.show(ui, self.ready).clicked() {
                    event = Some(MeetingEvent::Sources);
                }
            }
            if let Some(label) = recap {
                let button = Face::compact(ui, label, Compact::Option);
                if button.show(ui, true).clicked() {
                    event = Some(MeetingEvent::Recap);
                }
            }
            if let Some(task) = self.task {
                let chosen = task.show(ui, id.with("task"), self.title);
                event = event.take().or(chosen.map(MeetingEvent::Task));
            }
        });
        for row in *follow_ups {
            let chosen = follow_up(ui, id, self.follow_up, row);
            event = event.or(chosen.map(|chosen| MeetingEvent::FollowUp(row.id, chosen)));
        }
        event
    }

    fn foot(&self, ui: &mut Ui, id: Id, state: &mut MeetingState) -> Option<MeetingEvent<C>> {
        if matches!(self.foot, MeetingFoot::Nothing) {
            return None;
        }
        let place = ui.max_rect();
        let side = if place.width() > 795. { 24. } else { 16. };
        let width = (place.width() - 2. * side).clamp(1., COLUMN).floor();
        let left = (place.left() + (place.width() - width) / 2.).floor();
        let column = Rect::from_min_size(pos2(left, place.top() + 10.), vec2(width, 400.));
        let mut event = None;
        ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            if let Some(problem) = self.problem {
                super::parts::problem(ui, problem);
                ui.add_space(10.);
            }
            match self.foot {
                MeetingFoot::Nothing => (),
                MeetingFoot::OtherCall => {
                    if guidance(ui, "Finish the live meeting first.", "Return to call") {
                        event = Some(MeetingEvent::ReturnToCall);
                    }
                }
                MeetingFoot::Guidance { text, button } => {
                    if guidance(ui, text, button) {
                        event = Some(MeetingEvent::SetUp);
                    }
                }
                MeetingFoot::Composer { ended, responding } => {
                    let hint = if ended {
                        "Ask Geni about the decisions…"
                    } else {
                        "Ask Geni about this meeting…"
                    };
                    let composer = MessageComposer::Meeting {
                        hint,
                        responding,
                        available: self.ready || responding,
                    };
                    let field = id.with("question");
                    let ComposerResponse { action, .. } =
                        composer.show(ui, Density::Desktop, field, &mut state.draft);
                    event = match action {
                        Some(MessageAction::Send) => Some(MeetingEvent::Ask),
                        Some(MessageAction::Stop) => Some(MeetingEvent::Stop),
                        _ => None,
                    };
                    ui.add_space(8.);
                    let text = if ended {
                        "Follow-up stays on this computer."
                    } else {
                        "Your preparation continues in this meeting."
                    };
                    let muted = palette(ui.visuals()).muted;
                    let small = FontId::proportional(12.);
                    let words = Passage::new(ui, text, small, muted, 16.8, width);
                    let size = vec2(width, words.height());
                    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                    let at = pos2(rect.center().x - words.width() / 2., rect.top());
                    words.show(ui, at, response.id.with("words"));
                }
            }
            ui.add_space(15.);
        });
        event
    }
}

pub(super) fn source_count(count: usize) -> String {
    match count {
        0 => "Add sources".into(),
        1 => "1 source".into(),
        _ => format!("{count} sources"),
    }
}

fn words(ui: &mut Ui, text: &str) {
    let ink = palette(ui.visuals()).ink;
    crate::ui::paragraph(ui, text, FontId::proportional(15.), ink, 23.7);
}

fn note(ui: &mut Ui, text: &str) {
    let muted = palette(ui.visuals()).muted;
    crate::ui::paragraph(ui, text, FontId::proportional(12.), muted, 17.4);
}

fn links(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 29.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(17., 10.);
            add(ui);
        });
    });
}

fn follow_up(ui: &mut Ui, id: Id, link: TaskLink<'_>, row: &FollowUpRow<'_>) -> Option<TaskEvent> {
    ui.add_space(9.);
    let colors = palette(ui.visuals());
    let mut event = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        let (links, high) = link.size(ui, 10.);
        let room = (ui.available_width() - links).max(120.);
        let font = FontId::proportional(14.);
        let words = Passage::new(ui, row.text, font, colors.ink, 20.3, room);
        // As high as the links beside it, so that both stand on one line.
        let size = vec2(room, words.height().max(high));
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let top = rect.center().y - words.height() / 2.;
        words.show(ui, pos2(rect.left(), top), response.id.with("words"));
        event = link.show(ui, id.with(("follow-up", row.id)), row.text);
    });
    ui.add_space(9.);
    event
}

fn guidance(ui: &mut Ui, text: &str, button: &str) -> bool {
    let colors = palette(ui.visuals());
    let line = Stroke::new(1_f32, colors.line);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top + 0.5, line);
    ui.add_space(14.);
    let button = Face::compact(ui, button, Compact::Plain);
    let room = (ui.available_width() - button.size.x - 8.).max(60.);
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, colors.muted, 18.9, room);
    let height = words.height().max(button.size.y);
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let at = pos2(rect.left(), rect.center().y - words.height() / 2.);
    words.show(ui, at, response.id.with("words"));
    let corner = pos2(
        rect.right() - button.size.x,
        rect.center().y - button.size.y / 2.,
    );
    let place = Rect::from_min_size(corner, button.size);
    button
        .place(ui, response.id.with("button"), place, true)
        .clicked()
}

/// The question over its answers.
fn bubble(ui: &mut Ui, text: &str, most: f32) -> Rect {
    let colors = palette(ui.visuals());
    let room = ui.available_width() - 27.;
    let font = FontId::proportional(14.);
    let words = Passage::new(ui, text, font, colors.ink, 21., room);
    let height = (words.height() + 18.).min(most);
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_bubble(ui, rect);
    let inner = rect.shrink2(vec2(0., 9.));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(response.id));
    child.shrink_clip_rect(inner);
    words.show(&child, inner.min + vec2(15., 0.), response.id.with("words"));
    rect
}

fn paint_bubble(ui: &Ui, rect: Rect) {
    let colors = palette(ui.visuals());
    // The edge at the left follows the round corners.
    let edge = Rect::from_min_size(rect.min, vec2(20., rect.height()));
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(edge))
        .rect_filled(rect, 10, colors.accent);
    let corners = egui::CornerRadius {
        nw: 8,
        sw: 8,
        ne: 10,
        se: 10,
    };
    let inner = Rect::from_min_max(rect.min + vec2(3., 0.), rect.max);
    ui.painter().rect_filled(inner, corners, colors.accent_soft);
}

fn turns<C>(ui: &mut Ui, id: Id, turns: &[MeetingTurn]) -> Option<MeetingEvent<C>> {
    let mut event = None;
    let most = (ui.ctx().content_rect().height() * 0.3).min(176.);
    for (index, turn) in turns.iter().enumerate() {
        ui.add_space(22.);
        let mut question = None;
        if !turn.question.is_empty() {
            question = Some(bubble(ui, &turn.question, most));
            ui.add_space(13.);
        }
        for (place, answer) in turn.answers.iter().enumerate() {
            if place > 0 {
                ui.add_space(12.);
            }
            let author = answer.author.as_deref().unwrap_or("Geni");
            let accent = palette(ui.visuals()).accent;
            crate::ui::paragraph(ui, author, semibold(12.), accent, 17.4);
            ui.add_space(5.);
            ui.push_id(id.with((index, place)), |ui| {
                markdown::show(ui, Prose::Talk, &answer.text);
            });
            let mut chosen = |ui: &mut Ui| {
                for (link, label) in answer.links.iter().enumerate() {
                    let button = Face::compact(ui, label, Compact::Option);
                    if button.show(ui, true).clicked() {
                        event = Some(MeetingEvent::Link(index, place, link));
                    }
                }
                if let Some(label) = &answer.button {
                    let button = Face::compact(ui, label, Compact::Plain);
                    if button.show(ui, true).clicked() {
                        event = Some(MeetingEvent::Act(index, place));
                    }
                }
            };
            if !answer.links.is_empty() || answer.button.is_some() {
                ui.add_space(6.);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.;
                    chosen(ui);
                });
            }
        }
        // A long answer keeps its question in view.
        if let Some(question) = question {
            let view = ui.clip_rect();
            let end = ui.cursor().top();
            let top = view.top().min(end - question.height());
            if question.top() < view.top() && end > view.top() + 40. {
                let place = Rect::from_min_size(pos2(question.left(), top), question.size());
                pinned(ui, &turn.question, place);
            }
        }
    }
    event
}

/// Draws a question again over the answer that scrolled past it.
fn pinned(ui: &mut Ui, text: &str, place: Rect) {
    let colors = palette(ui.visuals());
    ui.painter()
        .rect_filled(place.expand2(vec2(2., 0.)), 0, colors.surface);
    paint_bubble(ui, place);
    let font = FontId::proportional(14.);
    let words = Passage::new(ui, text, font, colors.ink, 21., place.width() - 27.);
    let inner = place.shrink2(vec2(0., 9.));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.shrink_clip_rect(inner);
    words.paint(&child, inner.min + vec2(15., 0.));
}

fn pending(ui: &mut Ui, question: &str) {
    let colors = palette(ui.visuals());
    ui.add_space(22.);
    let most = (ui.ctx().content_rect().height() * 0.3).min(176.);
    bubble(ui, question, most);
    ui.add_space(13.);
    crate::ui::paragraph(ui, "Geni", semibold(12.), colors.accent, 17.4);
    ui.add_space(5.);
    let font = FontId::proportional(14.);
    let words = crate::ui::paragraph(ui, "Working…", font, colors.ink, 21.);
    ui.ctx().accesskit_node_builder(words.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}
