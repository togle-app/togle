//! The written notes of a call: the lead over one card for each section, and the to-dos that wait for an answer.
use super::parts::{Sign, group_label};
use crate::{
    theme::{bold, palette, semibold},
    ui::{
        Icon, MenuItem,
        glyph::Glyph,
        lines::Passage,
        markdown::{self, Prose},
        menu, menu_heading,
        page::{Compact, Face},
    },
};
use egui::{
    Align, FontId, Id, Layout, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::calls::{
    Call, CallStatus, NotesState, NotesTemplate,
    notes::{Parts, Section, SectionKind, split},
};

/// What the notes of one call show.
#[derive(Clone, Copy)]
pub struct NotesView<'a> {
    /// The call. Its lines are not needed.
    pub call: &'a Call,
    /// Someone said something, so there is something to write notes from.
    pub said: bool,
    /// `plan` or `key`, or nothing while no account can write notes.
    pub writer: Option<&'a str>,
    /// To-dos of the notes that belong to the person.
    pub todos: &'a [String],
    /// An answer to one of them is on its way.
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotesEvent {
    Write(NotesTemplate),
    Stop,
    /// Opens the accounts that can write notes.
    Connect,
    /// Shows this second of the call in the transcript.
    Time(i64),
    /// Puts a to-do on the list, or hides it.
    Todo {
        text: String,
        add: bool,
    },
}

/// What wrote the notes.
pub fn written_by(by: Option<&str>) -> Option<&'static str> {
    match by? {
        "plan" | "chatgpt" => Some("Written with your ChatGPT plan"),
        "key" | "compat" => Some("Written with your key"),
        "claude" => Some("Written with Claude"),
        _ => None,
    }
}

impl NotesView<'_> {
    pub fn show(self, ui: &mut Ui, id: Id) -> Option<NotesEvent> {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let notes = self.call.notes.as_ref();
        let text = self.call.notes_text();
        let state = notes.map(|notes| notes.state).unwrap_or_default();
        let writing = state == NotesState::Writing;
        let template = notes.map(|notes| notes.template).unwrap_or_default();
        let live = self.call.is_live();
        let mut event = None;
        if writing && text.is_some() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.;
                super::parts::hint(ui, "Updating notes…");
                let stop = Face::compact(ui, "Stop", Compact::Text);
                if stop.show(ui, true).clicked() {
                    event = Some(NotesEvent::Stop);
                }
            });
            ui.add_space(12.);
        }
        let failed = notes
            .filter(|notes| notes.state == NotesState::Failed)
            .map(|notes| {
                notes
                    .problem
                    .as_deref()
                    .unwrap_or("The notes were not written.")
            });
        if let Some(problem) = failed {
            event = event.or(self.recovery(ui, problem, text.is_some(), template, live));
            ui.add_space(12.);
        }
        let Some(text) = text else {
            return event.or(self.empty(ui, writing, failed.is_some(), template));
        };
        let written = written_by(notes.and_then(|notes| notes.by.as_deref()));
        let can_write = !writing && !live && self.said && self.writer.is_some();
        if written.is_some() || can_write {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                if let Some(words) = written {
                    pill(ui, words);
                }
                if can_write {
                    event = event.take().or(choose_template(ui, template, true));
                }
            });
            ui.add_space(12.);
        }
        let parts = split(text);
        if parts.lead.is_empty() && parts.sections.is_empty() {
            markdown::show(ui, Prose::Lead, text);
        } else {
            cards(ui, id, &parts);
        }
        if let Some(seconds) = markdown::cited(ui)
            && self.said
        {
            event = Some(NotesEvent::Time(seconds));
        }
        event.or(self.offers(ui))
    }

    /// What went wrong, with the way on.
    fn recovery(
        &self,
        ui: &mut Ui,
        problem: &str,
        kept: bool,
        template: NotesTemplate,
        live: bool,
    ) -> Option<NotesEvent> {
        let (text, button, event) = match (self.writer, kept) {
            (Some(_), _) => (problem, "Retry notes", NotesEvent::Write(template)),
            (None, true) => (
                "Your previous notes are shown. Their original account is unavailable.",
                "Connect an account",
                NotesEvent::Connect,
            ),
            (None, false) => (
                "The account saved for these notes is unavailable.",
                "Connect an account",
                NotesEvent::Connect,
            ),
        };
        let shown = self.writer.is_none() || (self.said && !live);
        let colors = palette(ui.visuals());
        let face = Face::compact(ui, button, Compact::Plain);
        let taken = if shown { face.size.x + 10. } else { 0. };
        let width = ui.available_width();
        let font = FontId::proportional(13.);
        let words = Passage::new(
            ui,
            text,
            font,
            colors.ink,
            19.5,
            (width - 20. - taken).max(80.),
        );
        let height = words.height().max(if shown { face.size.y } else { 0. }) + 16.;
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let line = Stroke::new(1_f32, colors.line);
        ui.painter()
            .rect(rect, 8, colors.surface, line, StrokeKind::Inside);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_live(egui::accesskit::Live::Assertive);
        });
        let top = rect.center().y - words.height() / 2.;
        words.show(ui, pos2(rect.left() + 10., top), response.id.with("words"));
        if !shown {
            return None;
        }
        let corner = pos2(
            rect.right() - 10. - face.size.x,
            rect.center().y - face.size.y / 2.,
        );
        let place = Rect::from_min_size(corner, face.size);
        let pressed = face.place(ui, response.id.with("again"), place, true);
        pressed.clicked().then_some(event)
    }

    fn empty(
        &self,
        ui: &mut Ui,
        writing: bool,
        failed: bool,
        template: NotesTemplate,
    ) -> Option<NotesEvent> {
        let (title, text) = match self.call.status {
            _ if writing => (
                "Writing the notes…",
                "They show here as soon as they are written.",
            ),
            CallStatus::Live => (
                "The notes come when the call ends",
                "The notes are written as soon as the call ends.",
            ),
            _ => (
                "No notes for this call",
                "The transcript is kept, and an agent you give the call to can write them.",
            ),
        };
        let mut event = None;
        blank(ui, title, text, |ui| {
            if writing {
                let stop = Face::compact(ui, "Stop", Compact::Plain);
                if stop.show(ui, true).clicked() {
                    event = Some(NotesEvent::Stop);
                }
            } else if self.said && !failed && !self.call.is_live() {
                if self.writer.is_none() {
                    let connect = Face::compact(ui, "Connect an account", Compact::Main);
                    if connect.show(ui, true).clicked() {
                        event = Some(NotesEvent::Connect);
                    }
                    return;
                }
                let write = Face::compact(ui, "Write the notes", Compact::Main);
                if write.show(ui, true).clicked() {
                    event = Some(NotesEvent::Write(template));
                }
                event = event.take().or(choose_template(ui, template, false));
            }
        });
        event
    }

    fn offers(&self, ui: &mut Ui) -> Option<NotesEvent> {
        if self.todos.is_empty() {
            return None;
        }
        let mut event = None;
        ui.add_space(8.);
        group_label(ui, "Suggested to-dos", 14.);
        for text in self.todos {
            let choice = offer(ui, text, None, !self.busy);
            if let Some(add) = choice {
                let text = text.clone();
                event = Some(NotesEvent::Todo { text, add });
            }
            ui.add_space(6.);
        }
        event
    }
}

/// How long and how detailed the notes are. `again` replaces the ones that are there.
fn choose_template(ui: &mut Ui, now: NotesTemplate, again: bool) -> Option<NotesEvent> {
    let words = if again { "Write again" } else { now.label() };
    let button = Face::compact(ui, words, Compact::Pill)
        .named("Kind of notes".into())
        .tail(Icon::Down)
        .show(ui, true);
    let chosen = menu(&button, |ui| {
        menu_heading(ui, "Kind of notes");
        let mut chosen = None;
        for template in NotesTemplate::ALL {
            let item = MenuItem::new(template.label()).checked(template == now);
            if item.show(ui, true) {
                chosen = Some(template);
            }
        }
        chosen
    });
    chosen.flatten().map(NotesEvent::Write)
}

fn pill(ui: &mut Ui, text: &str) {
    let colors = palette(ui.visuals());
    let font = FontId::proportional(12.);
    let words = Passage::new(ui, text, font, colors.muted, 16.8, f32::INFINITY);
    let size = vec2(words.width() + 20., 21.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 10.5, colors.raised);
    words.show(ui, rect.min + vec2(10., 2.1), response.id.with("words"));
}

/// A card that says what comes here, with one way on.
pub(super) fn blank(ui: &mut Ui, title: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    let colors = palette(ui.visuals());
    let back = ui.painter().add(Shape::Noop);
    let start = ui.cursor().min;
    let width = ui.available_width();
    let inner = Rect::from_min_size(start + vec2(18., 16.), vec2(width - 36., f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let (mark, _) = child.allocate_exact_size(vec2(30., 30.), Sense::hover());
    child.painter().rect_filled(mark, 9, colors.accent_soft);
    Sign::Icon(Icon::Sparkle).paint(&child, mark.center(), 16., colors.accent);
    child.add_space(6.);
    crate::ui::paragraph(&mut child, title, semibold(14.), colors.ink, 19.6);
    child.add_space(6.);
    // About 56 characters, which is easy to read.
    child.scope(|ui| {
        ui.set_max_width(ui.available_width().min(370.));
        crate::ui::paragraph(ui, text, FontId::proportional(13.), colors.muted, 18.9);
    });
    let before = child.min_rect().bottom();
    child.add_space(8.);
    child.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        add(ui);
    });
    let used = child.min_rect().bottom();
    let bottom = if used > before + 10. { used } else { before };
    let rect = Rect::from_min_max(start, pos2(start.x + width, bottom + 16.));
    let fill = colors.surface.lerp_to_gamma(colors.raised, 0.35);
    let mut shapes = vec![Shape::rect_filled(rect, 12, fill)];
    let line = Stroke::new(1_f32, colors.line);
    shapes.extend(dashes(rect.shrink(0.5), 12., line));
    ui.painter().set(back, Shape::Vec(shapes));
    ui.advance_cursor_after_rect(rect);
}

/// A dashed line around a round corner.
fn dashes(rect: Rect, radius: f32, line: Stroke) -> Vec<Shape> {
    let mut points = Vec::new();
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -90_f32),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.),
        (pos2(rect.left() + radius, rect.bottom() - radius), 90.),
        (pos2(rect.left() + radius, rect.top() + radius), 180.),
    ];
    for (center, from) in corners {
        points.extend((0..=6).map(|step| {
            let angle = (from + 15. * step as f32).to_radians();
            center + radius * vec2(angle.cos(), angle.sin())
        }));
    }
    points.push(points[0]);
    Shape::dashed_line(&points, line, 4., 3.)
}

/// The rows of cards. Each row lists the sections in it with the columns that each takes.
fn rows(wide: &[bool], width: f32) -> (usize, Vec<Vec<(usize, usize)>>) {
    let columns = match (width, wide.len()) {
        (_, 0 | 1) => 1,
        (width, _) if width < 660. => 1,
        (width, count) if width < 1_000. || count == 2 => 2,
        _ => 3,
    };
    let mut rows: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut used = columns;
    for (index, wide) in wide.iter().enumerate() {
        let span = if *wide { columns } else { 1 };
        if used + span > columns {
            rows.push(Vec::new());
            used = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push((index, span));
        }
        used += span;
    }
    // One card alone in the last of two columns takes the row.
    if columns == 2
        && let Some([(_, span)]) = rows.last_mut().map(Vec::as_mut_slice)
    {
        *span = 2;
    }
    (columns, rows)
}

fn cards(ui: &mut Ui, id: Id, parts: &Parts) {
    if !parts.lead.is_empty() {
        ui.push_id("lead", |ui| markdown::show(ui, Prose::Lead, &parts.lead));
        ui.add_space(14.);
    }
    let gap = 12.;
    let width = ui.available_width();
    let wide: Vec<_> = parts.sections.iter().map(|section| section.wide).collect();
    let (columns, rows) = rows(&wide, width);
    let column = ((width - gap * (columns - 1) as f32) / columns as f32).floor();
    for (number, row) in rows.iter().enumerate() {
        // Cards beside each other end at the same height. It is known once they were drawn.
        let known = id.with(("row", number, columns));
        let least = ui.data(|data| data.get_temp::<f32>(known)).unwrap_or(0.);
        let start = ui.cursor().min;
        let mut left = start.x;
        let mut tallest = 0_f32;
        for (index, span) in row {
            let share = if *span == columns {
                width
            } else {
                column * *span as f32 + gap * (*span - 1) as f32
            };
            let place = Rect::from_min_size(pos2(left, start.y), vec2(share, least));
            tallest = tallest.max(card(ui, id.with(index), &parts.sections[*index], place));
            left += share + gap;
        }
        if (tallest - least).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(known, tallest));
            ui.ctx()
                .request_discard("the cards of the notes have a new height");
        }
        let used = Rect::from_min_size(start, vec2(width, tallest));
        ui.advance_cursor_after_rect(used);
        if number + 1 < rows.len() {
            ui.add_space(gap);
        }
    }
}

/// The sign of a kind of section. A topic has none.
fn sign(kind: SectionKind) -> Option<Sign> {
    match kind {
        SectionKind::Marked => Some(Sign::Glyph(Glyph::Pin)),
        SectionKind::Decided => Some(Sign::Icon(Icon::Check)),
        SectionKind::Todo => Some(Sign::Glyph(Glyph::Todo)),
        SectionKind::Open => Some(Sign::Glyph(Glyph::Ask)),
        SectionKind::Topic => None,
    }
}

/// Draws one section and returns the height that its words need.
fn card(ui: &mut Ui, id: Id, section: &Section, place: Rect) -> f32 {
    let colors = palette(ui.visuals());
    let back = ui.painter().add(Shape::Noop);
    let inner = Rect::from_min_size(
        place.min + vec2(16., 12.),
        vec2(place.width() - 32., f32::INFINITY),
    );
    let builder = UiBuilder::new().max_rect(inner).id_salt(id);
    let mut child = ui.new_child(builder);
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let heading = section.heading.replace(['*', '_', '`'], "");
    let node = child.unique_id();
    child.ctx().accesskit_node_builder(node, |node| {
        node.set_role(egui::accesskit::Role::Region);
        node.set_label(heading.as_str());
    });
    let sign = sign(section.kind);
    let left = if sign.is_some() { 30. } else { 0. };
    let room = child.available_width() - left;
    let words = Passage::new(&child, heading, bold(13.), colors.ink, 16.9, room);
    let height = words.height().max(if sign.is_some() { 22. } else { 0. });
    let size = vec2(child.available_width(), height);
    let (row, response) = child.allocate_exact_size(size, Sense::hover());
    if let Some(sign) = sign {
        let (ink, soft) = markdown::section_colors(&child, section.kind);
        let mark = Rect::from_center_size(row.left_center() + vec2(11., 0.), vec2(22., 22.));
        child.painter().rect_filled(mark, 7, soft);
        sign.paint(&child, mark.center(), 13., ink);
    }
    let top = row.center().y - words.height() / 2.;
    words.show(
        &child,
        pos2(row.left() + left, top),
        response.id.with("heading"),
    );
    child.add_space(10.);
    markdown::show(&mut child, Prose::Section(section.kind), &section.body);
    let height = child.min_rect().bottom() + 14. - place.top();
    let rect = Rect::from_min_size(place.min, vec2(place.width(), height.max(place.height())));
    let fill = colors.surface.lerp_to_gamma(colors.raised, 0.4);
    let line = Stroke::new(1_f32, colors.line);
    let shape = egui::epaint::RectShape::new(rect, 12, fill, line, StrokeKind::Inside);
    ui.painter().set(back, Shape::Rect(shape));
    height
}

/// A to-do that waits for an answer. `from` names the call when the row stands outside it. Returns whether to add it.
pub fn offer(ui: &mut Ui, text: &str, from: Option<&str>, enabled: bool) -> Option<bool> {
    let colors = palette(ui.visuals());
    let text = text.strip_suffix('.').unwrap_or(text);
    let add = Face::compact(ui, "Add", Compact::Plain).named(format!("Add to-do: {text}"));
    let hide = Face::compact(ui, "Dismiss", Compact::Ghost).named(format!("Dismiss to-do: {text}"));
    let taken = add.size.x + hide.size.x + 8. + 10.;
    let width = ui.available_width();
    let room = (width - 20. - taken).max(80.);
    let words = Passage::new(ui, text, FontId::proportional(13.), colors.ink, 18.2, room);
    let small = FontId::proportional(12.);
    let from = from.map(|from| Passage::clamped(ui, from, small, colors.muted, 16.8, room, 1));
    let below = from.as_ref().map_or(0., |from| from.height() + 2.);
    let height = (words.height() + below).max(add.size.y) + 16.;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let line = Stroke::new(1_f32, colors.line);
    ui.painter().rect_stroke(rect, 10, line, StrokeKind::Inside);
    let mut top = rect.center().y - (words.height() + below) / 2.;
    let next = words.height() + 2.;
    let left = rect.left() + 10.;
    words.show(ui, pos2(left, top), response.id.with("words"));
    if let Some(from) = from {
        top += next;
        from.show(ui, pos2(left, top), response.id.with("from"));
    }
    let row = Rect::from_min_max(rect.min, pos2(rect.right() - 10., rect.bottom()));
    let layout = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    end.spacing_mut().item_spacing.x = 8.;
    let pressed = |response: Response, answer| response.clicked().then_some(answer);
    let hidden = pressed(hide.show(&mut end, enabled), false);
    hidden.or(pressed(add.show(&mut end, enabled), true))
}

/// Says to a screen reader what a painted row is.
pub(super) fn named(ui: &Ui, response: &Response, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), label));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_stand_beside_each_other_when_there_is_room() {
        let plain = [false; 3];
        assert_eq!(rows(&plain, 500.).0, 1);
        // Two columns: the odd last one takes its row.
        let (columns, found) = rows(&plain, 800.);
        assert_eq!(columns, 2);
        assert_eq!(found, [vec![(0, 1), (1, 1)], vec![(2, 2)]]);
        let (columns, found) = rows(&plain, 1_200.);
        assert_eq!((columns, found.len()), (3, 1));
        // Two sections stay in two columns, and a single one takes everything.
        assert_eq!(rows(&plain[..2], 1_200.).0, 2);
        assert_eq!(rows(&plain[..1], 1_200.), (1, vec![vec![(0, 1)]]));
        // A table gets a row of its own.
        let (_, found) = rows(&[false, true, false, false], 1_200.);
        assert_eq!(found, [vec![(0, 1)], vec![(1, 3)], vec![(2, 1), (3, 1)]]);
    }

    #[test]
    fn the_notes_say_what_wrote_them() {
        assert_eq!(
            written_by(Some("plan")),
            Some("Written with your ChatGPT plan")
        );
        assert_eq!(written_by(Some("key")), Some("Written with your key"));
        assert_eq!(written_by(Some("something")), None);
        assert_eq!(written_by(None), None);
    }
}
