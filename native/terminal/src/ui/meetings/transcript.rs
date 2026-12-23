//! What was said in a call: who, when and the words, with the marked moments and the one that the notes cite.
use super::parts::hint;
use crate::{
    theme::{bold, palette, semibold},
    ui::{
        glyph::Glyph,
        lines::Passage,
        page::{Compact, Face},
    },
};
use egui::{
    Align, Align2, Color32, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::{collections::BTreeSet, sync::Arc};
use togle_session::{
    calls::{
        Call, CallLine, Speaker,
        speech::{Turn, clock, continuations, label, turns},
    },
    planner::agenda::Clock,
};

const PAGE: usize = 100;
/// A time stands between the turns where each five minutes begin.
const TIME_EVERY: i64 = 5 * 60_000;
/// From the left edge of a row to its words.
const WORDS: f32 = 12. + 32. + 12.;

/// The turns of one state of a call, worked out once.
struct Said {
    call: (u64, u64, usize),
    turns: Vec<Turn>,
    goes_on: Vec<bool>,
    marked: BTreeSet<u64>,
}

/// What the transcript keeps between two frames.
#[derive(Default)]
pub struct TranscriptState {
    said: Option<Arc<Said>>,
    shown: usize,
    /// The second that the notes cite.
    cited: Option<i64>,
    /// The cited line comes into view with the next frame.
    jump: bool,
}

impl TranscriptState {
    /// Shows the line that was said at this second.
    pub fn cite(&mut self, seconds: i64) {
        self.cited = Some(seconds);
        self.jump = true;
    }

    fn said(&mut self, call: &Call) -> Arc<Said> {
        let key = (call.id, call.version, call.lines.len());
        match &self.said {
            Some(said) if said.call == key => said.clone(),
            _ => {
                let turns = turns(&call.lines);
                let said = Arc::new(Said {
                    call: key,
                    goes_on: continuations(turns.iter().map(|turn| &turn.line)),
                    marked: call.marked_lines(),
                    turns,
                });
                self.said = Some(said.clone());
                said
            }
        }
    }
}

/// The color of a voice. The person at this computer has the accent.
pub(super) fn voice_color(ui: &Ui, line: &CallLine) -> Color32 {
    const COLORS: [u32; 7] = [
        0xe5b865, 0x55d3b6, 0xff9fb2, 0x9ad46a, 0xf0a36b, 0x7fc4ff, 0xc49bff,
    ];
    if line.speaker == Speaker::Me {
        return palette(ui.visuals()).accent;
    }
    let id = line
        .voice
        .as_ref()
        .map_or("call", |voice| voice.id.as_str());
    let hash = id.encode_utf16().fold(0_u32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(u32::from(unit))
    });
    let color = COLORS[hash as usize % COLORS.len()];
    let [_, red, green, blue] = color.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

fn initial(label: &str) -> String {
    label
        .trim_end_matches('?')
        .trim()
        .chars()
        .next()
        .map_or_else(|| "?".into(), |letter| letter.to_uppercase().to_string())
}

/// Draws the transcript. `more` says that lines are still on their way.
pub fn transcript(
    ui: &mut Ui,
    state: &mut TranscriptState,
    call: &Call,
    clock_at: &Clock,
    more: bool,
) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let said = state.said(call);
    if said.turns.is_empty() {
        hint(
            ui,
            if more {
                "Loading transcript…"
            } else {
                "No transcript was saved for this call."
            },
        );
        return;
    }
    let target = state
        .cited
        .filter(|_| !more)
        .and_then(|seconds| call.cited_turn(&said.turns, seconds));
    let visible = state
        .shown
        .max(PAGE)
        .max(target.map_or(0, |index| index + 1));
    let colors = palette(ui.visuals());
    let back = ui.painter().add(egui::Shape::Noop);
    let start = ui.cursor().min;
    let width = ui.available_width();
    ui.add_space(6.);
    let mut five = 0;
    for (index, turn) in said.turns.iter().take(visible).enumerate() {
        let into = (turn.line.at - call.started_at).max(0);
        let now = into / TIME_EVERY;
        if index > 0 && now > five {
            time_line(ui, &clock(now * TIME_EVERY), width);
        }
        five = now;
        if index > 0 {
            ui.add_space(2.);
        }
        let row = Row {
            turn,
            into,
            at: clock_at.time(turn.line.at.div_euclid(1_000)),
            goes_on: said.goes_on[index] && Some(index) != target,
            marked: turn.ids.iter().any(|id| said.marked.contains(id)),
            cited: Some(index) == target,
        };
        let rect = row.show(ui, width);
        if row.cited && state.jump {
            ui.scroll_to_rect(rect, Some(Align::Center));
            state.jump = false;
        }
    }
    ui.add_space(6.);
    let rect = Rect::from_min_max(start, pos2(start.x + width, ui.cursor().top()));
    let fill = colors.surface.lerp_to_gamma(colors.raised, 0.4);
    let line = Stroke::new(1_f32, colors.line);
    let shape = egui::epaint::RectShape::new(rect, 12, fill, line, StrokeKind::Inside);
    ui.painter().set(back, egui::Shape::Rect(shape));
    if said.turns.len() > visible {
        ui.add_space(10.);
        let words = format!("Show {PAGE} more lines");
        let button = Face::compact(ui, &words, Compact::Plain);
        if button.show(ui, true).clicked() {
            state.shown = visible + PAGE;
        }
    } else if more {
        ui.add_space(10.);
        hint(ui, "Loading the rest of the transcript…");
    }
}

/// The time of the call between two turns.
fn time_line(ui: &mut Ui, text: &str, width: f32) {
    let colors = palette(ui.visuals());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 27.), Sense::hover());
    let font = FontId::proportional(11.);
    let words = Passage::new(ui, text, font, colors.muted, 15.4, f32::INFINITY);
    let half = words.width() / 2. + 10.;
    let line = Stroke::new(1_f32, colors.line);
    let middle = rect.center();
    for range in [
        rect.left() + 12.0..=middle.x - half,
        middle.x + half..=rect.right() - 12.,
    ] {
        ui.painter().hline(range, middle.y, line);
    }
    words.paint(ui, middle - vec2(half - 10., 7.7));
}

struct Row<'a> {
    turn: &'a Turn,
    into: i64,
    /// The time of the day.
    at: String,
    goes_on: bool,
    marked: bool,
    cited: bool,
}

impl Row<'_> {
    fn show(&self, ui: &mut Ui, width: f32) -> Rect {
        let colors = palette(ui.visuals());
        let line = &self.turn.line;
        let name = label(line);
        let color = voice_color(ui, line);
        let room = (width - 12. - WORDS - 12.).max(40.);
        let font = FontId::proportional(14.);
        let words = Passage::new(ui, line.text.as_str(), font, colors.ink, 21.7, room);
        // The tag stands after the last word, or below it when the line is full.
        let end = words.end();
        let below = self.marked && end.x + 62. > room;
        let text_height = words.height() + if below { 21.7 } else { 0. };
        let (pad, head) = if self.goes_on { (1., 0.) } else { (9., 22.6) };
        let height = pad * 2. + head + text_height;
        let place = vec2(width - 12., height);
        let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let rect = Rect::from_min_size(row.min + vec2(6., 0.), place);
        if !ui.is_rect_visible(rect) {
            return rect;
        }
        let id = ui.id().with(("turn", line.id));
        let response = ui.interact(rect, id, Sense::hover());
        let into = clock(self.into);
        super::notes::named(ui, &response, &format!("{name}, {into}"));
        if self.marked || self.cited {
            ui.painter().rect_filled(rect, 10, colors.accent_soft);
        }
        if self.marked {
            let edge = Rect::from_min_size(rect.min, vec2(3., rect.height()));
            ui.painter().rect_filled(edge, 1.5, colors.accent);
        }
        if self.cited {
            let edge = Stroke::new(2_f32, colors.accent);
            ui.painter().rect_stroke(rect, 10, edge, StrokeKind::Inside);
        }
        let left = rect.left() + WORDS;
        let mut top = rect.top() + pad;
        let small = FontId::proportional(11.);
        if self.goes_on {
            if response.contains_pointer() {
                let place = pos2(rect.left() + 28., top + 10.85);
                ui.painter()
                    .text(place, Align2::CENTER_CENTER, &into, small, colors.muted);
            }
        } else {
            self.head(ui, rect, &name, color, &into, id);
            top += head;
        }
        words.show(ui, pos2(left, top), id.with("words"));
        if self.marked {
            let at = if below {
                pos2(left, top + text_height - 21.7)
            } else {
                pos2(left + end.x + 8., top + text_height - 21.7)
            };
            marked_tag(ui, at);
        }
        rect
    }

    fn head(&self, ui: &mut Ui, rect: Rect, name: &str, color: Color32, into: &str, id: Id) {
        let colors = palette(ui.visuals());
        let center = rect.min + vec2(28., 25.);
        let fill = colors.surface.lerp_to_gamma(color, 0.18);
        let ring = colors.surface.lerp_to_gamma(color, 0.3);
        let line = Stroke::new(1_f32, ring);
        ui.painter().circle(center, 16., fill, line);
        let letter = Align2::CENTER_CENTER;
        ui.painter()
            .text(center, letter, initial(name), bold(13.), color);
        let ink = if self.turn.line.speaker == Speaker::Me {
            colors.accent
        } else {
            colors.ink
        };
        let title = Passage::clamped(ui, name, semibold(14.), ink, 19.6, 224., 1);
        let left = rect.left() + WORDS;
        let top = rect.top() + 9.;
        let next = left + title.width() + 8.;
        title.show(ui, pos2(left, top), id.with("name"));
        let small = FontId::proportional(11.);
        let time = Passage::new(ui, into, small, colors.muted, 15.4, f32::INFINITY);
        let size = vec2(time.width(), 15.4);
        let place = Rect::from_min_size(pos2(next, top + 2.9), size);
        time.show(ui, place.min, id.with("time"));
        let hover = ui.interact(place, id.with("when"), Sense::hover());
        hover.on_hover_text(self.at.as_str());
    }
}

fn marked_tag(ui: &Ui, at: egui::Pos2) {
    let colors = palette(ui.visuals());
    let place = Rect::from_center_size(at + vec2(6., 10.85), vec2(12., 12.));
    Glyph::Pin.paint(ui.painter(), place, colors.accent);
    let text = Align2::LEFT_CENTER;
    let font = semibold(11.);
    ui.painter()
        .text(at + vec2(16., 10.85), text, "Marked", font, colors.accent);
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::calls::Voice;

    fn line(id: u64, voice: &str, text: &str, at: i64) -> CallLine {
        CallLine {
            id,
            speaker: if voice == "me" {
                Speaker::Me
            } else {
                Speaker::Them
            },
            text: text.into(),
            at,
            end: at + 4_000,
            voice: Some(Voice {
                id: voice.into(),
                name: None,
                named_by: None,
                person: None,
            }),
        }
    }

    #[test]
    fn a_voice_keeps_its_color_and_letter() {
        egui::__run_test_ui(|ui| {
            let one = voice_color(ui, &line(1, "voice:1", "", 0));
            assert_eq!(one, voice_color(ui, &line(2, "voice:1", "x", 9)));
            assert_ne!(one, voice_color(ui, &line(3, "voice:2", "", 0)));
            let me = palette(ui.visuals()).accent;
            assert_eq!(voice_color(ui, &line(4, "me", "", 0)), me);
        });
        assert_eq!(initial("anna?"), "A");
        assert_eq!(initial("Voice 2"), "V");
        assert_eq!(initial(" ?"), "?");
    }

    #[test]
    fn the_turns_are_worked_out_again_when_the_call_changes() {
        let mut call = Call::live(1, 0, None);
        call.lines = vec![line(1, "voice:1", "Hello", 0), line(2, "me", "Hi", 9_000)];
        let mut state = TranscriptState::default();
        let first = state.said(&call);
        assert!(Arc::ptr_eq(&first, &state.said(&call)));
        assert_eq!(first.turns.len(), 2);
        call.lines.push(line(3, "voice:2", "Hey", 20_000));
        assert_eq!(state.said(&call).turns.len(), 3);
    }
}
