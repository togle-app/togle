//! Lays out parsed blocks. Wide code and tables scroll inside their own
//! frame, so the conversation never does.
use super::{
    Prose,
    parse::{Block, Inline, Item, Table},
    words::{Face, Words},
};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density,
        lines::{self, Lines},
    },
};
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Label, Margin, Rect, RichText, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};
use pulldown_cmark::{Alignment, HeadingLevel};
use togle_session::calls::notes::SectionKind;

#[derive(Clone, Copy)]
pub(super) struct Page {
    prose: Prose,
    /// Quoted words use the muted ink.
    quoted: bool,
    depth: usize,
    /// The next words belong to a to-do, which starts with its owner.
    owner: bool,
}

struct Columns {
    widths: Vec<f32>,
    total: f32,
}

impl Columns {
    /// Every column ends on a whole point. A column whose words need a whole
    /// width keeps it.
    fn new(widths: &[f32], least: f32) -> Self {
        let (mut end, mut edge) = (0_f32, 0_f32);
        let widths = widths.iter().map(|width| {
            end += width;
            let from = std::mem::replace(&mut edge, end.round());
            edge - from
        });
        let widths: Vec<_> = widths.collect();
        Self {
            total: edge.max(least),
            widths,
        }
    }
}

impl Page {
    pub fn new(prose: Prose) -> Self {
        Self {
            prose,
            quoted: false,
            depth: 0,
            owner: false,
        }
    }

    fn touch(self) -> bool {
        self.prose.density() == Density::Touch
    }

    /// The space above and below a block.
    fn margins(self, block: &Block) -> (f32, f32) {
        match block {
            Block::Heading(..) if self.prose == Prose::Brief => (20., 8.),
            Block::Heading(..) if self.section().is_some() => (10., 4.),
            Block::Text(_) if self.prose.talks() || self.prose == Prose::Brief => (0., 8.),
            Block::Text(_) | Block::List { .. } => (0., 6.),
            Block::Heading(level, _) if self.prose == Prose::Panel && title(*level) => (9., 4.),
            Block::Heading(..) => (12., 5.),
            Block::Rule => (12., 12.),
            Block::Code { .. } | Block::Quote(_) | Block::Table(_) => (8., 8.),
        }
    }

    /// The larger margin of two neighbors counts. The phone has one gap.
    fn between(self, above: &Block, below: &Block) -> f32 {
        if self.touch() {
            return 6.;
        }
        let paragraphs = matches!(above, Block::Text(_) | Block::List { start: None, .. })
            && matches!(below, Block::Text(_));
        let least = if self.prose == Prose::Panel && paragraphs {
            8.
        } else {
            0_f32
        };
        let (bottom, top) = (self.margins(above).1, self.margins(below).0);
        least.max(bottom).max(top)
    }

    pub fn show(self, ui: &mut Ui, blocks: &[Block]) {
        let mut above = None;
        for (index, block) in blocks.iter().enumerate() {
            if let Some(above) = above.replace(block) {
                ui.add_space(self.between(above, block));
            }
            let page = Self {
                owner: self.owner && index == 0,
                ..self
            };
            ui.push_id(index, |ui| page.block(ui, block));
        }
    }

    fn block(self, ui: &mut Ui, block: &Block) {
        let colors = palette(ui.visuals());
        match block {
            Block::Text(text) => self.words(ui, text, None).show(ui, None),
            Block::Heading(level, text) => self.words(ui, text, Some(*level)).show(ui, None),
            Block::Code { language, text } => self.code(ui, language, text),
            Block::List { start, items } => self.list(ui, *start, items),
            Block::Table(table) => self.table(ui, table),
            Block::Rule => {
                let size = vec2(ui.available_width(), 1.);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().rect_filled(rect, 0, colors.line);
            }
            Block::Quote(inner) => {
                let (bar, left) = if self.touch() { (2., 12) } else { (3., 15) };
                let page = Self {
                    quoted: true,
                    depth: self.depth + 1,
                    ..self
                };
                let rect = Frame::new()
                    .inner_margin(Margin {
                        left,
                        top: if self.touch() { 0 } else { 3 },
                        bottom: if self.touch() { 0 } else { 3 },
                        right: 0,
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        page.show(ui, inner);
                    })
                    .response
                    .rect;
                let edge = Rect::from_min_size(rect.min, vec2(bar, rect.height()));
                ui.painter().rect_filled(edge, 0, colors.line);
            }
        }
    }

    /// The kind of the notes' section that this belongs to.
    fn section(self) -> Option<SectionKind> {
        match self.prose {
            Prose::Section(kind) => Some(kind),
            _ => None,
        }
    }

    fn words<'a>(self, ui: &Ui, text: &'a Inline, heading: Option<HeadingLevel>) -> Words<'a> {
        let (size, line) = match (self.prose, heading) {
            (prose, None) => (prose.size(), prose.line()),
            (Prose::Brief, Some(level)) if title(level) => (18., 24.3),
            (Prose::Brief, Some(_)) => (15., 21.),
            (Prose::Section(_), Some(_)) => (12., 16.8),
            (Prose::Phone, Some(_)) => (16., Prose::Phone.line()),
            (Prose::Panel, Some(level)) if title(level) => (14., 19.6),
            (prose, Some(HeadingLevel::H1)) if prose.talks() => (15.12, 21.2),
            (prose, Some(_)) => (prose.size(), prose.size() * 1.4),
        };
        self.styled(ui, text, size, line, heading.is_some())
    }

    fn styled<'a>(
        self,
        ui: &Ui,
        text: &'a Inline,
        size: f32,
        line: f32,
        strong: bool,
    ) -> Words<'a> {
        let colors = palette(ui.visuals());
        let face = Face {
            prose: self.prose,
            size,
            line,
            strong,
            owner: self.owner,
            ink: if self.quoted || (strong && self.section().is_some() && size < 13.) {
                colors.muted
            } else {
                colors.ink
            },
        };
        Words::new(ui, text, face)
    }

    /// The room before the words of a list, and between them and a number.
    fn indent(self, ui: &Ui, start: Option<u64>, count: usize) -> (f32, f32) {
        let size = self.prose.size();
        let gap = if self.touch() { 7. } else { size * 0.28 };
        let Some(first) = start else {
            return (18., gap);
        };
        let last = first.saturating_add(count.saturating_sub(1) as u64);
        let font = FontId::proportional(size);
        let words =
            ui.painter()
                .layout_no_wrap(format!("{last}."), font, palette(ui.visuals()).ink);
        ((words.size().x + gap).max(18.), gap)
    }

    fn list(self, ui: &mut Ui, start: Option<u64>, items: &[Item]) {
        let colors = palette(ui.visuals());
        let section = self.section();
        let page = Self {
            depth: self.depth + 1,
            owner: section == Some(SectionKind::Todo),
            ..self
        };
        let font = FontId::proportional(self.prose.size());
        let number =
            |index: usize| start.map(|first| format!("{}.", first.saturating_add(index as u64)));
        // Where a browser puts the marks.
        let dot = if self.touch() { 9. } else { 13.5 };
        let (mut indent, gap) = self.indent(ui, start, items.len());
        let checks = items.iter().any(|item| item.done.is_some());
        if section.is_some() {
            indent = match (start, checks) {
                (Some(_), _) => 24.,
                (None, true) => 22.,
                (None, false) => 16.,
            };
        }
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                ui.add_space(if section.is_some() { 7. } else { 4. });
            }
            let top = ui.cursor().min;
            let body = Rect::from_min_max(top + vec2(indent, 0.), ui.max_rect().max);
            let used = ui
                .scope_builder(UiBuilder::new().max_rect(body).id_salt(index), |ui| {
                    ui.set_min_width(body.width().max(1.));
                    page.show(ui, &item.blocks);
                })
                .response
                .rect;
            let line = pos2(top.x + indent, top.y + self.prose.line() / 2.);
            if let Some(done) = item.done {
                let side = 12_f32.min(indent - 6.);
                let at =
                    Rect::from_center_size(line - vec2(indent - side / 2., 0.), vec2(side, side));
                checkbox(ui, at, done);
                let id = ui.id().with(("checklist", index));
                ui.interact(at, id, Sense::hover()).widget_info(|| {
                    let label = if done {
                        "Completed task"
                    } else {
                        "Incomplete task"
                    };
                    WidgetInfo::selected(WidgetType::Checkbox, false, done, label)
                });
            } else if let Some(kind) = section {
                let number = start.map(|first| first.saturating_add(index as u64));
                mark(ui, line - vec2(indent, 0.), kind, number);
            } else if let Some(number) = number(index) {
                let text = ui
                    .painter()
                    .layout_no_wrap(number, font.clone(), colors.ink);
                let at = line - vec2(text.size().x + gap, text.size().y / 2.);
                ui.painter().galley(at, text, colors.ink);
            } else {
                self.bullet(ui, line - vec2(dot, 0.));
            }
            // The marker is part of the row even when an item has no words.
            let rest = self.prose.line() - used.height();
            if rest > 0. {
                ui.add_space(rest);
            }
        }
    }

    fn bullet(self, ui: &Ui, at: egui::Pos2) {
        let ink = palette(ui.visuals()).ink;
        match self.depth {
            0 => {
                ui.painter().circle_filled(at, 2.5, ink);
            }
            1 if !self.touch() => {
                ui.painter().circle_stroke(at, 2.3, Stroke::new(1_f32, ink));
            }
            _ if self.touch() => {
                ui.painter().circle_filled(at, 2.5, ink);
            }
            _ => {
                let square = Rect::from_center_size(at, vec2(4.5, 4.5));
                ui.painter().rect_filled(square, 0, ink);
            }
        }
    }

    fn frame(self, ui: &Ui) -> Frame {
        Frame::new()
            .stroke(Stroke::new(1_f32, palette(ui.visuals()).line))
            .corner_radius(self.radius())
    }

    fn radius(self) -> u8 {
        if self.touch() { 9 } else { 10 }
    }

    fn code(self, ui: &mut Ui, language: &str, text: &str) {
        let colors = palette(ui.visuals());
        self.frame(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // The phone names a language and leaves copying to the message.
            if !self.touch() || !language.is_empty() {
                self.code_heading(ui, language, text);
            }
            let font = FontId::monospace(self.prose.code());
            let line = if self.touch() { 22. } else { 16.8 };
            ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    Frame::new().inner_margin(10).show(ui, |ui| {
                        let format = lines::format(font.clone(), colors.ink, line);
                        let job = LayoutJob::single_section(text.to_owned(), format);
                        let label = Label::new(job).extend().selectable(true);
                        Lines::place(ui, label, &font).paint(ui);
                    });
                });
        });
    }

    fn code_heading(self, ui: &mut Ui, language: &str, text: &str) {
        let colors = palette(ui.visuals());
        let (height, inset, size) = if self.touch() {
            (28., 10., 13.)
        } else {
            (27., 9., 11.)
        };
        let full = vec2(ui.available_width(), height);
        let (rect, _) = ui.allocate_exact_size(full, Sense::hover());
        let corners = CornerRadius {
            nw: self.radius() - 1,
            ne: self.radius() - 1,
            sw: 0,
            se: 0,
        };
        ui.painter().rect_filled(rect, corners, colors.raised);
        let name = if language.is_empty() {
            "Code"
        } else {
            language
        };
        let place = Rect::from_min_max(
            rect.min + vec2(inset, 0.),
            rect.max - vec2(if self.touch() { inset } else { 62. }, 0.),
        );
        let label = RichText::new(name).size(size).color(colors.muted);
        // A child keeps its place. A scope would move the code up.
        ui.new_child(
            UiBuilder::new()
                .max_rect(place)
                .layout(egui::Layout::left_to_right(Align::Center)),
        )
        .add(Label::new(label).truncate());
        if self.touch() {
            return;
        }
        let id = ui.id().with("copied-code");
        let now = ui.input(|input| input.time);
        let left = ui
            .data(|data| data.get_temp::<f64>(id))
            .map_or(0., |at| 1.5 - (now - at));
        let copied = left > 0.;
        let words = if copied { "Copied" } else { "Copy" };
        let text_at = ui
            .painter()
            .layout_no_wrap(words.into(), semibold(size), colors.accent);
        let spot = Rect::from_min_max(
            pos2(rect.right() - inset - text_at.size().x, rect.top()),
            pos2(rect.right() - inset, rect.bottom()),
        );
        let button = ui.interact(
            spot.expand2(vec2(5., 0.)),
            id.with("button"),
            Sense::click(),
        );
        button.widget_info(|| {
            let label = if copied { "Code copied" } else { "Copy code" };
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label)
        });
        if button.hovered() || button.has_focus() {
            ui.painter().hline(
                spot.x_range(),
                spot.center().y + 7.,
                Stroke::new(1_f32, colors.accent),
            );
        }
        let at = spot.center() - text_at.size() / 2.;
        ui.painter().galley(at, text_at, colors.accent);
        if button.clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.data_mut(|data| data.insert_temp(id, now));
        }
        if copied {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    fn table(self, ui: &mut Ui, table: &Table) {
        let colors = palette(ui.visuals());
        let columns = self.columns(ui, table, ui.available_width() - 2.);
        self.frame(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // A wide table ends at its frame.
            ui.visuals_mut().clip_rect_margin = 0.;
            ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_min_width(columns.total);
                    let last = table.rows.len();
                    for (index, row) in std::iter::once(&table.head).chain(&table.rows).enumerate()
                    {
                        ui.push_id(index, |ui| {
                            let rect = self.row(ui, table, row, &columns, index == 0);
                            if index < last {
                                ui.painter().hline(
                                    rect.x_range(),
                                    rect.bottom(),
                                    Stroke::new(1_f32, colors.line),
                                );
                            }
                        });
                    }
                });
        });
    }

    fn row(
        self,
        ui: &mut Ui,
        table: &Table,
        row: &[Inline],
        columns: &Columns,
        head: bool,
    ) -> Rect {
        let colors = palette(ui.visuals());
        let pad = vec2(10., 7.);
        let back = ui.painter().add(Shape::Noop);
        let origin = ui.cursor().min;
        let mut left = origin.x;
        let mut height = 0_f32;
        for (index, width) in columns.widths.iter().copied().enumerate() {
            let place = Rect::from_min_size(
                pos2(left, origin.y) + pad,
                vec2((width - pad.x * 2.).max(1.), f32::INFINITY),
            );
            if let Some(cell) = row.get(index) {
                let words = self.cell(ui, cell, head);
                let align = match table.align.get(index) {
                    Some(Alignment::Right) => Align::Max,
                    Some(Alignment::Center) => Align::Center,
                    _ => Align::Min,
                };
                let used = ui
                    .scope_builder(
                        UiBuilder::new()
                            .max_rect(place)
                            .layout(egui::Layout::top_down(align))
                            .id_salt(index),
                        |ui| words.show(ui, Some(align)),
                    )
                    .response
                    .rect;
                height = height.max(used.height());
            }
            left += width;
        }
        let size = vec2(columns.total, height + pad.y * 2.);
        let rect = Rect::from_min_size(origin, size);
        ui.expand_to_include_rect(rect);
        if head {
            let round = self.radius() - 1;
            let corners = CornerRadius {
                nw: round,
                ne: round,
                sw: 0,
                se: 0,
            };
            // Only the part in view shows, with the corners of the frame.
            let shown = rect.intersect(ui.clip_rect());
            ui.painter()
                .set(back, Shape::rect_filled(shown, corners, colors.raised));
        }
        ui.advance_cursor_after_rect(rect);
        rect
    }

    fn cell<'a>(self, ui: &Ui, cell: &'a Inline, head: bool) -> Words<'a> {
        let (size, line) = if self.touch() {
            (14., 22.)
        } else {
            (12., 17.4)
        };
        self.styled(ui, cell, size, line, head)
    }

    /// Columns fit their words when there is room, then share what is left.
    /// A narrow view keeps every word whole and scrolls the table.
    fn columns(self, ui: &Ui, table: &Table, room: f32) -> Columns {
        let count = table.head.len();
        if count == 0 {
            return Columns {
                widths: Vec::new(),
                total: room,
            };
        }
        if self.touch() {
            let width = (room / count as f32).max(154.);
            return Columns::new(&vec![width; count], 0.);
        }
        let (best, least) = self.natural(ui, table);
        let sum = |widths: &[f32]| widths.iter().sum::<f32>();
        let (fits, needs) = (sum(&best), sum(&least));
        let widths: Vec<_> = if fits <= room {
            best.iter().map(|w| w * room / fits).collect()
        } else if needs < room {
            let share = (room - needs) / (fits - needs);
            least
                .iter()
                .zip(&best)
                .map(|(a, b)| a + (b - a) * share)
                .collect()
        } else {
            least
        };
        Columns::new(&widths, room)
    }

    /// What each column needs for its words on one line, and at least.
    fn natural(self, ui: &Ui, table: &Table) -> (Vec<f32>, Vec<f32>) {
        let count = table.head.len();
        let mut least = vec![65_f32; count];
        let mut best = vec![65_f32; count];
        for (row, cells) in std::iter::once(&table.head).chain(&table.rows).enumerate() {
            for (index, cell) in cells.iter().enumerate().take(count) {
                let (whole, word) = self.cell(ui, cell, row == 0).measure(ui);
                best[index] = best[index].max((whole.ceil() + 21.).min(360.));
                least[index] = least[index].max((word.ceil() + 21.).min(360.));
            }
        }
        (best, least)
    }

    /// The natural width of these blocks, or nothing when one fills its row.
    pub fn width(self, ui: &Ui, blocks: &[Block]) -> Option<f32> {
        let mut widest = 0_f32;
        for block in blocks {
            let width = match block {
                Block::Text(text) => self.words(ui, text, None).measure(ui).0,
                Block::Heading(level, text) => self.words(ui, text, Some(*level)).measure(ui).0,
                Block::Quote(inner) => self.width(ui, inner)? + 15.,
                Block::List { start, items } => {
                    let mut inner = 0_f32;
                    for item in items {
                        inner = inner.max(self.width(ui, &item.blocks)?);
                    }
                    inner + self.indent(ui, *start, items.len()).0
                }
                Block::Rule if !self.touch() => 0.,
                Block::Code { language, text } if !self.touch() => {
                    let words = |text: &str, font| {
                        let ink = palette(ui.visuals()).ink;
                        ui.painter().layout_no_wrap(text.to_owned(), font, ink)
                    };
                    let font = FontId::monospace(self.prose.code());
                    let heading = words(language, FontId::proportional(11.)).size().x + 71.;
                    (words(text, font).size().x + 22.).max(heading)
                }
                Block::Table(table) if !self.touch() => {
                    self.natural(ui, table).0.iter().sum::<f32>() + 2.
                }
                Block::Code { .. } | Block::Table(_) | Block::Rule => return None,
            };
            widest = widest.max(width);
        }
        Some(widest.ceil() + 2.)
    }
}

/// The two levels that a reply uses for its main headings.
fn title(level: HeadingLevel) -> bool {
    matches!(level, HeadingLevel::H1 | HeadingLevel::H2)
}

/// The color of a section of the notes, and a soft one behind its signs.
pub(crate) fn section_colors(ui: &Ui, kind: SectionKind) -> (Color32, Color32) {
    let colors = palette(ui.visuals());
    match kind {
        SectionKind::Marked => (colors.wait, colors.wait_soft),
        SectionKind::Decided => (colors.ok, colors.ok_soft),
        SectionKind::Todo => (colors.accent, colors.accent_soft),
        SectionKind::Open | SectionKind::Topic => (colors.muted, colors.raised),
    }
}

/// The dot or the number of one point, in the color of its section. `at` is the left end of its first line.
fn mark(ui: &Ui, at: egui::Pos2, kind: SectionKind, number: Option<u64>) {
    let (ink, soft) = section_colors(ui, kind);
    let Some(number) = number else {
        let dot = ink.gamma_multiply(0.85);
        ui.painter().circle_filled(at + vec2(6., 0.), 3., dot);
        return;
    };
    let center = at + vec2(8.5, 0.);
    ui.painter().circle_filled(center, 8.5, soft);
    let center_text = egui::Align2::CENTER_CENTER;
    let font = semibold(10.);
    ui.painter()
        .text(center, center_text, number.to_string(), font, ink);
}

fn checkbox(ui: &Ui, rect: Rect, done: bool) {
    let colors = palette(ui.visuals());
    let painter = ui.painter();
    if !done {
        let edge = Stroke::new(1_f32, colors.muted);
        painter.rect_stroke(rect, 2, edge, StrokeKind::Inside);
        return;
    }
    painter.rect_filled(rect, 2, colors.accent);
    let mark = [(0.24, 0.52), (0.42, 0.7), (0.76, 0.3)]
        .map(|(x, y)| rect.min + vec2(x, y) * rect.width())
        .to_vec();
    painter.add(Shape::line(mark, Stroke::new(1.5_f32, colors.surface)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, RawInput};

    #[test]
    fn code_starts_below_its_whole_heading() {
        for (prose, heading) in [(Prose::Panel, 27.), (Prose::Phone, 28.)] {
            let ctx = Context::default();
            crate::theme::apply(&ctx);
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    super::super::show(ui, prose, "```sh\nnpm test\n```");
                });
            });
            let middle = |words: &str| {
                let found = output.shapes.iter().find_map(|shape| match &shape.shape {
                    Shape::Text(text) if text.galley.text().trim() == words => {
                        Some(text.visual_bounding_rect().center().y)
                    }
                    _ => None,
                });
                found.expect("the words were painted")
            };
            let line = if prose == Prose::Phone { 22. } else { 16.8 };
            let expected = heading / 2. + 10. + line / 2.;
            let between = middle("npm test") - middle("sh");
            assert!((between - expected).abs() < 3., "{between} {expected}");
        }
    }
}
