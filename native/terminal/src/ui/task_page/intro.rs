//! What opens the page of a task: its name, the request that it began with
//! and how it stands.
use super::{TaskPage, rule};
use crate::{
    theme::{display, palette},
    ui::{
        Icon, TaskStatus,
        glyph::Glyph,
        lines::{Lines, Passage, format},
        paragraph, profile_mark,
    },
};
use egui::{
    FontId, Id, Label, Rect, Sense, TextFormat, Ui, UiBuilder, Vec2, pos2, text::LayoutJob, vec2,
};

pub struct TaskIntro<'a> {
    pub title: &'a str,
    /// What someone wrote about it, or the opening request when it is short
    /// and plain.
    pub brief: Option<&'a str>,
    pub status: TaskStatus,
    /// The time since it changed, for example "now" or "5m".
    pub age: Option<&'a str>,
    /// Anything else about it, such as "Read only".
    pub note: Option<&'a str>,
    /// The computer and the account that work on it. A wide page has them in
    /// its toolbar.
    pub account: Option<(&'a str, &'a str)>,
}

impl TaskIntro<'_> {
    /// `tools` stands after the last word of the name.
    pub fn show(self, ui: &mut Ui, page: TaskPage, tools: impl FnOnce(&mut Ui)) {
        name(ui, self.title, 30., tools);
        self.rest(ui, page);
    }

    /// The same on a phone. `server` picks the picture of the computer.
    pub fn phone(self, ui: &mut Ui, server: bool) {
        const GAP: f32 = 9.;
        let colors = palette(ui.visuals());
        ui.spacing_mut().item_spacing.y = 0.;
        ui.add_space(7.);
        let font = display(23.);
        let words = TextFormat {
            extra_letter_spacing: -0.7,
            ..format(font.clone(), colors.ink, 29.)
        };
        let words = LayoutJob::single_section(self.title.to_owned(), words);
        let label = Label::new(words).wrap().selectable(true);
        Lines::place(ui, label, &font).paint(ui);
        if let Some(brief) = self.brief.filter(|brief| *brief != self.title) {
            ui.add_space(GAP);
            paragraph(ui, brief, FontId::proportional(15.), colors.ink, 22.);
        }
        ui.add_space(GAP);
        self.standing(ui, 14., 20.);
        if let Some((device, account)) = self.account {
            ui.add_space(GAP);
            self.tags(ui, server, device, account);
        }
        ui.add_space(12.);
    }

    /// The computer and the account. The second one goes below the first when
    /// both do not fit beside each other.
    fn tags(&self, ui: &mut Ui, server: bool, device: &str, account: &str) {
        const ICON: f32 = 14.;
        let muted = palette(ui.visuals()).muted;
        let width = ui.available_width();
        let room = (width - ICON - 5.).max(24.);
        let font = FontId::proportional(12.);
        let words = |text| Passage::clamped(ui, text, font.clone(), muted, 20., room, 2);
        let tags = [words(device), words(account)];
        let sizes = tags
            .each_ref()
            .map(|words| vec2(ICON + 5. + words.width().ceil(), words.height()));
        let beside = sizes[0].x + 12. + sizes[1].x <= width;
        let second = if beside {
            vec2(sizes[0].x + 12., 0.)
        } else {
            vec2(0., sizes[0].y + 4.)
        };
        let height = (second.y + sizes[1].y).max(sizes[0].y);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let starts = [rect.min, rect.min + second];
        for (index, words) in tags.into_iter().enumerate() {
            let start = starts[index];
            let middle = pos2(start.x + ICON / 2., start.y + words.height() / 2.);
            let icon = Rect::from_center_size(middle, Vec2::splat(ICON));
            if index == 0 {
                Icon::host(server).paint(ui, icon, muted);
            } else {
                profile_mark(ui, icon, muted);
            }
            words.show(ui, start + vec2(ICON + 5., 0.), response.id.with(index));
        }
    }

    /// `editor` stands in the place of the name.
    pub fn edit<R>(self, ui: &mut Ui, page: TaskPage, editor: impl FnOnce(&mut Ui) -> R) -> R {
        let inner = editor(ui);
        self.rest(ui, page);
        inner
    }

    fn rest(&self, ui: &mut Ui, page: TaskPage) {
        ui.spacing_mut().item_spacing.y = 0.;
        brief(ui, page, self.brief.filter(|brief| *brief != self.title));
        ui.add_space(page.pick([12., 12., 9.]));
        self.standing(ui, 16., 18.2);
        if let Some((device, account)) = self.account {
            tag(ui, page, device, account);
        }
        ui.add_space(11.);
    }

    /// The ring with its name, the time and the note.
    fn standing(&self, ui: &mut Ui, ring: f32, high: f32) {
        let muted = palette(ui.visuals()).muted;
        let line = |ui: &mut Ui, text, ink| standing_line(ui, text, ink, high);
        // The first row takes its height from this.
        ui.spacing_mut().interact_size.y = high;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7., 4.);
            self.status.mark(ui, ring);
            line(ui, self.status.summary().to_owned(), self.status.color(ui));
            match self.age {
                Some("now") => line(ui, "·  Updated just now".to_owned(), muted),
                Some(age) => line(ui, format!("·  Updated {age} ago"), muted),
                None => (),
            }
            if let Some(note) = self.note {
                line(ui, format!("·  {note}"), muted);
            }
        });
    }
}

/// The name of a page. `tools` has a square of this side after its last word.
pub(super) fn name(ui: &mut Ui, title: &str, side: f32, tools: impl FnOnce(&mut Ui)) {
    let pane = ui.clip_rect().width();
    let size = (pane * 0.0355).clamp(23., 29.);
    let line = size * 1.2;
    let (ink, width) = (palette(ui.visuals()).ink, ui.available_width());
    let font = display(size);
    let words = TextFormat {
        extra_letter_spacing: -0.035 * size,
        ..format(font.clone(), ink, line)
    };
    let mut words = LayoutJob::single_section(title.to_owned(), words);
    words.wrap.max_width = width.max(1.);
    let words = Passage::styled(ui, words, font, ink);
    let end = words.end();
    // Under the name when its last line leaves no room.
    let tool = if end.x + 6. + side <= width {
        end + vec2(6., -side / 2.)
    } else {
        vec2(0., words.height())
    };
    let height = words.height().max(tool.y + side);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    words.show(ui, rect.min, response.id.with("name"));
    let place = Rect::from_min_size(rect.min + tool, Vec2::splat(side));
    tools(&mut ui.new_child(UiBuilder::new().max_rect(place).id_salt("tools")));
}

/// What someone wrote about it, under the name.
pub(super) fn brief(ui: &mut Ui, page: TaskPage, text: Option<&str>) {
    let Some(text) = text else {
        return;
    };
    let colors = palette(ui.visuals());
    let (above, size, line) = page.pick([(10., 15., 23.25), (10., 15., 23.25), (8., 14., 21.)]);
    ui.add_space(above);
    let ink = colors.muted.lerp_to_gamma(colors.ink, 0.66);
    paragraph(ui, text, FontId::proportional(size), ink, line);
}

/// Some words in the row that says how it stands.
pub(super) fn standing_line(ui: &mut Ui, text: String, ink: egui::Color32, high: f32) {
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, ink, high, f32::INFINITY);
    let size = vec2(words.width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    words.show(ui, rect.min, response.id.with("words"));
}

/// The computer and the account in a row of their own.
pub(super) fn tag(ui: &mut Ui, page: TaskPage, device: &str, account: &str) {
    ui.add_space(page.pick([12., 12., 9.]));
    let row = ui.available_rect_before_wrap();
    let row = Rect::from_min_size(row.min, vec2(row.width(), 18.));
    let size = page.pick([12.5, 12.5, 12.]);
    who(ui, row, size, device, account, ui.id().with("account"));
    ui.advance_cursor_after_rect(row);
}

/// The computer and the account, with a line between them. Long names end in
/// an ellipsis. The account can be empty. Returns where the row ends.
pub(super) fn who(ui: &Ui, row: Rect, size: f32, device: &str, account: &str, id: Id) -> f32 {
    const ICON: f32 = 15.;
    const GAP: f32 = 7.;
    let colors = palette(ui.visuals());
    let muted = colors.muted;
    let font = FontId::proportional(size);
    let words =
        |text: &str, width: f32| Passage::clamped(ui, text, font.clone(), muted, 18., width, 1);
    let natural = [device, account].map(|text| words(text, f32::INFINITY).width().ceil());
    let alone = account.is_empty();
    let beside = if alone { 0. } else { ICON + GAP + 25. };
    let room = (row.width() - (ICON + GAP) - beside).max(2.);
    // The shorter name keeps all of its words.
    let half = room / 2.;
    let first = natural[0].min(half.max(room - natural[1]));
    let second = natural[1].min(room - first);
    let middle = row.center().y;
    let mut x = row.left();
    let icon = |x: f32| Rect::from_center_size(pos2(x + ICON / 2., middle), Vec2::splat(ICON));
    Glyph::Monitor.paint(ui.painter(), icon(x), muted);
    x += ICON + GAP;
    let name = |x: f32, text: &str, width: f32, kind: &str| {
        let words = words(text, width + 1.);
        let pos = pos2(x, middle - words.height() / 2.);
        let place = Rect::from_min_size(pos, vec2(width, words.height()));
        words.show(ui, pos, id.with(kind));
        ui.interact(place, id.with((kind, "whole")), Sense::hover())
            .on_hover_text(format!("{kind} · {text}"));
    };
    name(x, device, first, "Device");
    if alone {
        return x + first;
    }
    x += first + 12.;
    ui.painter()
        .vline(x, middle - 7.0..=middle + 7.0, rule(colors));
    x += 13.;
    profile_mark(ui, icon(x), muted);
    x += ICON + GAP;
    name(x, account, second, "Account");
    x + second
}
