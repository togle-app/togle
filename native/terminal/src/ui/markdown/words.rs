//! One paragraph: its formats, highlighted code, struck words and links.
use super::{Prose, parse::Inline};
use crate::{
    theme::{display, palette, semibold},
    ui::lines::{self, Lines, spans},
};
use egui::{
    Align, Color32, FontId, Id, Label, Rect, Sense, Stroke, TextFormat, Ui, Vec2, WidgetInfo,
    WidgetType,
    text::{LayoutJob, TextWrapping},
};
use std::{ops::Range, sync::Arc};

/// How the words of one paragraph look.
#[derive(Clone, Copy)]
pub(super) struct Face {
    pub prose: Prose,
    pub size: f32,
    pub line: f32,
    pub strong: bool,
    pub ink: Color32,
    /// The first strong words name the person who took something on.
    pub owner: bool,
}

/// Where a pressed time of the notes waits for the page.
pub(super) fn cited_id() -> Id {
    Id::new("cited-time")
}

/// The room around a time and around the name of an owner.
const TIME: f32 = 7.;
const OWNER: f32 = 8.;

/// The highlight behind a word of code.
#[derive(Clone, Copy)]
pub(super) enum Chip {
    /// Round, with this room around the word.
    Snug { inset: Vec2, radius: u8 },
    /// As high as the line, without room of its own.
    Line,
}

impl Chip {
    fn inset(self) -> Vec2 {
        match self {
            Self::Snug { inset, .. } => inset,
            Self::Line => Vec2::ZERO,
        }
    }
}

pub(super) struct Words<'a> {
    text: &'a Inline,
    face: Face,
    base: FontId,
    job: LayoutJob,
    /// Characters, because the layout doesn't count bytes.
    code: Vec<Range<usize>>,
    struck: Vec<Range<usize>>,
    owner: Option<Range<usize>>,
}

impl<'a> Words<'a> {
    pub fn new(ui: &Ui, text: &'a Inline, face: Face) -> Self {
        let accent = palette(ui.visuals()).accent;
        let base = if face.strong && face.prose == Prose::Brief && face.size > 17. {
            display(face.size)
        } else if face.strong {
            semibold(face.size)
        } else {
            FontId::proportional(face.size)
        };
        let room = face.prose.chip().inset().x;
        let end = text.words.trim_end_matches('\n').len();
        let mut words = Self {
            text,
            face,
            base,
            job: LayoutJob::default(),
            code: Vec::new(),
            struck: Vec::new(),
            owner: None,
        };
        let mut at = 0;
        let mut after_code = false;
        // The room that a chip needs behind its words.
        let mut behind = 0.;
        for (range, style) in &text.runs {
            if range.start >= end {
                break;
            }
            let part = &text.words[range.start..range.end.min(end)];
            let chars = at..at + part.chars().count();
            at = chars.end;
            let owner = face.owner && chars.start == 0 && style.strong > 0;
            let font = if owner {
                semibold(12.)
            } else if style.time {
                FontId::monospace(11.)
            } else if style.code {
                FontId::monospace(face.prose.code())
            } else if style.strong > 0 {
                semibold(face.size)
            } else {
                words.base.clone()
            };
            let ink = if style.link || owner {
                accent
            } else if style.time {
                palette(ui.visuals()).muted
            } else {
                face.ink
            };
            let before = match (owner, style.time) {
                (true, _) => OWNER,
                (_, true) => TIME + 3.,
                _ => 0.,
            };
            let space = if style.code == after_code { 0. } else { room };
            let space = space + before + std::mem::take(&mut behind);
            after_code = style.code;
            if owner {
                behind = OWNER + 6.;
                words.owner = Some(chars.clone());
            } else if style.time {
                behind = TIME + 1.;
            }
            let format = TextFormat {
                italics: style.emphasis > 0,
                ..lines::format(font, ink, face.line)
            };
            words.job.append(part, space, format);
            if style.code {
                extend(&mut words.code, chars.clone());
            }
            if style.strike > 0 {
                extend(&mut words.struck, chars);
            }
        }
        words
    }

    /// The width on one line, and the width of the longest word.
    pub fn measure(mut self, ui: &Ui) -> (f32, f32) {
        self.job.wrap = TextWrapping::no_max_width();
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(self.job));
        let mut longest = 0_f32;
        for row in &galley.rows {
            let mut word = 0_f32;
            for glyph in &row.glyphs {
                if glyph.chr.is_whitespace() {
                    word = 0.;
                } else {
                    word += glyph.advance_width;
                    longest = longest.max(word);
                }
            }
        }
        (galley.size().x, longest)
    }

    pub fn show(self, ui: &mut Ui, align: Option<Align>) {
        let mut label = Label::new(self.job).wrap().selectable(true);
        if let Some(align) = align {
            label = label.halign(align);
        }
        let mut lines = Lines::place(ui, label, &self.base);
        if !lines.visible(ui) {
            return;
        }
        let chip = self.face.prose.chip();
        indent_wrapped(&mut lines, &self.code, chip.inset().x);
        let times: Vec<_> = self.text.times.iter().map(|time| time.0.clone()).collect();
        indent_wrapped(&mut lines, &times, TIME);
        show_times(ui, self.text, &lines, times);
        let owner: Vec<_> = self.owner.into_iter().collect();
        spans(lines.pos, &lines.galley, owner, |_, line, rect| {
            let words = lines.words(line, rect.x_range()).unwrap_or(rect);
            let middle = words.center().y;
            let place = Rect::from_x_y_ranges(
                rect.expand2(egui::vec2(OWNER, 0.)).x_range(),
                middle - 9.5..=middle + 9.5,
            );
            let soft = palette(ui.visuals()).accent_soft;
            ui.painter().rect_filled(place, 9.5, soft);
        });
        let raised = palette(ui.visuals()).raised;
        spans(lines.pos, &lines.galley, self.code, |_, line, rect| {
            let (place, radius) = match chip {
                Chip::Line => (rect, 0),
                Chip::Snug { inset, radius } => {
                    let words = lines.words(line, rect.x_range());
                    (words.unwrap_or(rect).expand2(inset), radius)
                }
            };
            ui.painter().rect_filled(place, radius, raised);
        });
        let struck: Vec<Rect> = {
            let mut found = Vec::new();
            spans(lines.pos, &lines.galley, self.struck, |_, line, rect| {
                let middle = lines.baseline(line) - self.face.size * 0.3;
                found.push(Rect::from_x_y_ranges(rect.x_range(), middle..=middle));
            });
            found
        };
        self.text
            .links
            .show(ui, self.face.prose.density(), &lines, &self.text.words);
        lines.paint(ui);
        for rect in struck {
            let stroke = Stroke::new(1_f32, self.face.ink);
            ui.painter().hline(rect.x_range(), rect.top(), stroke);
        }
    }
}

/// Makes each cited time a small button.
fn show_times(ui: &mut Ui, text: &Inline, lines: &Lines, ranges: Vec<Range<usize>>) {
    let id = lines.response.id.with("times");
    let colors = palette(ui.visuals());
    spans(lines.pos, &lines.galley, ranges, |index, line, rect| {
        let words = lines.words(line, rect.x_range()).unwrap_or(rect);
        let middle = words.center().y;
        let place = Rect::from_x_y_ranges(
            rect.expand2(egui::vec2(TIME, 0.)).x_range(),
            middle - 10.0..=middle + 10.,
        );
        let (range, seconds) = &text.times[index];
        let letters = text.words.chars().skip(range.start).take(range.len());
        let label = format!("Show transcript at {}", letters.collect::<String>());
        let hit = ui.interact(place, id.with((index, line)), Sense::click());
        hit.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label.as_str())
        });
        let over = hit.hovered() || hit.has_focus();
        let (fill, edge) = if over {
            (colors.accent_soft, colors.accent)
        } else {
            (colors.raised, colors.line)
        };
        let edge = Stroke::new(1_f32, edge);
        ui.painter()
            .rect(place, 6, fill, edge, egui::StrokeKind::Inside);
        if hit.on_hover_text(label.as_str()).clicked() {
            ui.data_mut(|data| data.insert_temp(cited_id(), *seconds));
        }
    });
}

/// Runs of one kind that follow each other become one range.
fn extend(ranges: &mut Vec<Range<usize>>, next: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == next.start => last.end = next.end,
        _ => ranges.push(next),
    }
}

/// egui drops the room before a word that wraps to the next line. Without
/// it, the highlight would start outside the column.
fn indent_wrapped(lines: &mut Lines, code: &[Range<usize>], room: f32) {
    if room == 0. || code.is_empty() {
        return;
    }
    let mut start = 0;
    let mut wrapped = false;
    let mut moved = Vec::new();
    for (index, row) in lines.galley.rows.iter().enumerate() {
        if wrapped && code.iter().any(|range| range.start == start) {
            moved.push(index);
        }
        wrapped = !row.ends_with_newline;
        start += row.char_count_including_newline();
    }
    if !moved.is_empty() {
        let galley = Arc::make_mut(&mut lines.galley);
        for index in moved {
            galley.rows[index].pos.x += room;
        }
    }
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::super::parse::{Block, Document};
    use super::*;

    fn paragraph(input: &str) -> Inline {
        match Document::parse(input).blocks.into_iter().next() {
            Some(Block::Text(text)) => text,
            _ => panic!("no paragraph in {input:?}"),
        }
    }

    fn draw(width: f32, contents: impl FnMut(&mut Ui)) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let mut contents = contents;
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(width);
                contents(ui);
            });
        });
        output.shapes.into_iter().map(|shape| shape.shape).collect()
    }

    fn face(ui: &Ui, prose: Prose) -> Face {
        Face {
            prose,
            size: prose.size(),
            line: prose.line(),
            strong: false,
            ink: palette(ui.visuals()).ink,
            owner: false,
        }
    }

    #[test]
    fn code_and_struck_words_keep_their_own_characters() {
        let text = paragraph("ü run `cargo é` then ~~not~~ `b`");
        draw(400., |ui| {
            let words = Words::new(ui, &text, face(ui, Prose::Chat));
            let of = |ranges: &[Range<usize>]| -> Vec<String> {
                let all: Vec<char> = words.text.words.chars().collect();
                ranges
                    .iter()
                    .map(|range| all[range.clone()].iter().collect())
                    .collect()
            };
            assert_eq!(of(&words.code), ["cargo é", "b"]);
            assert_eq!(of(&words.struck), ["not"]);
        });
    }

    #[test]
    fn a_highlight_stays_around_its_word_and_inside_the_column() {
        let text = paragraph("Ask whether to run the migration on `staging` today");
        for prose in [Prose::Chat, Prose::Panel, Prose::Phone] {
            for width in [120., 180., 400.] {
                let mut left = 0.;
                let shapes = draw(width, |ui| {
                    left = ui.cursor().left();
                    Words::new(ui, &text, face(ui, prose)).show(ui, None);
                });
                let chips: Vec<Rect> = shapes
                    .iter()
                    .filter_map(|shape| match shape {
                        egui::Shape::Rect(rect) if rect.rect.width() < width => Some(rect.rect),
                        _ => None,
                    })
                    .collect();
                let words = shapes
                    .iter()
                    .find_map(|shape| match shape {
                        egui::Shape::Text(text) => Some(text),
                        _ => None,
                    })
                    .expect("the words");
                assert_eq!(chips.len(), 1, "{width}");
                let chip = chips[0];
                assert!(chip.left() >= left - 0.5, "{width}: {chip:?}");
                let found: String = words
                    .galley
                    .rows
                    .iter()
                    .flat_map(|row| row.glyphs.iter().map(move |glyph| (row.pos, glyph)))
                    .filter(|(at, glyph)| {
                        let middle = glyph.pos + egui::vec2(glyph.advance_width / 2., -3.);
                        chip.contains(words.pos + at.to_vec2() + middle.to_vec2())
                    })
                    .map(|(_, glyph)| glyph.chr)
                    .collect();
                assert_eq!(found, "staging", "{width}");
            }
        }
    }
}
