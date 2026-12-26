//! What someone types, in the lines of a browser. egui ends a line one word
//! early when only the space behind that word has no room, and it gives every
//! line a whole number of pixels.
use super::{SLACK, Type, Words, Wrap, line, measured, span};
use crate::theme::fonts;
use egui::{
    Align, Color32, Context, Galley, Id, Pos2, Rect, TextFormat, Ui, pos2, text::LayoutJob, vec2,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// How many lines a field of this width needs for these words.
pub fn typed_rows(ctx: &Context, kind: &Type, words: &str, width: f32) -> usize {
    let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 0.));
    let typed = Typed::new(ctx, kind, area, true);
    typed.set(ctx, words, width).rows.len()
}

/// Where the words of a text field stand in its box.
#[derive(Clone, Copy)]
pub(in crate::view) struct Typed {
    kind: Type,
    area: Rect,
    /// The top of the first line.
    top: f32,
    /// What is left of a pixel in front of each line.
    lead: f32,
}

/// Words that one of the last two frames showed.
#[derive(Clone)]
struct Set {
    key: u64,
    used: u64,
    job: Arc<LayoutJob>,
    /// Which lines end because someone started a new one.
    ends: Arc<[bool]>,
    drawn: Arc<Galley>,
    shown: Arc<Galley>,
}

impl Typed {
    /// A field with one line has it in the middle of its box. Several lines
    /// start at the top.
    pub fn new(ctx: &Context, kind: &Type, area: Rect, lines: bool) -> Self {
        let ppp = ctx.pixels_per_point();
        let left = area.left() * ppp;
        let (top, wrap) = if lines {
            (area.top(), Wrap::Normal)
        } else {
            (area.center().y - kind.line_height() / 2., Wrap::Never)
        };
        Self {
            kind: Type { wrap, ..*kind },
            area,
            top,
            lead: (left - (left + 0.01).floor()).max(0.) / ppp,
        }
    }

    fn baseline(&self, ppp: f32, index: usize) -> f32 {
        let line = self.top + index as f32 * self.kind.line_height() + self.kind.drop(ppp);
        (line * ppp + 0.5).floor() / ppp
    }

    /// The place that egui has to give the field for this.
    pub fn field(&self, ctx: &Context) -> Rect {
        let ppp = ctx.pixels_per_point();
        let ascent = ctx.fonts_mut(|fonts| {
            let font = self.kind.font();
            let galley = fonts.layout_no_wrap("A".to_owned(), font, Color32::PLACEHOLDER);
            galley.rows[0].glyphs[0].font_ascent
        });
        let top = self.baseline(ppp, 0) - (ascent * ppp).round() / ppp;
        Rect::from_min_max(pos2(self.area.left() - self.lead, top), self.area.max)
    }

    /// Shows what the empty field is for. One line ends where the field ends.
    pub fn hint(&self, ui: &Ui, words: &str, ink: Color32) {
        let rect = self.field(ui.ctx());
        let galley = self.set(ui.ctx(), words, rect.width());
        let seen = ui.clip_rect();
        let clip = Rect::from_x_y_ranges(rect.expand(1.).x_range(), seen.y_range());
        let painter = ui.painter().with_clip_rect(clip.intersect(seen));
        painter.galley(rect.min, galley, ink);
    }

    /// The words for a field of this width. The color comes from who paints
    /// them.
    pub fn set(&self, ctx: &Context, words: &str, width: f32) -> Arc<Galley> {
        let ppp = ctx.pixels_per_point();
        let limit = (width - self.lead).max(1.);
        let mut hasher = DefaultHasher::new();
        words.hash(&mut hasher);
        let kind = &self.kind;
        (kind.face, kind.weight, kind.wrap.single()).hash(&mut hasher);
        // Which lines get a pixel more depends on where the first one starts.
        let start = (self.top * ppp).rem_euclid(1.);
        for part in [kind.size, kind.line, limit, self.lead, start, ppp] {
            part.to_bits().hash(&mut hasher);
        }
        let key = hasher.finish();
        // Every frame asks for the same words more than once, and a long draft
        // takes time.
        let kept = Id::new("typed").with(ctx.viewport_id());
        let now = ctx.cumulative_pass_nr();
        let known = ctx.data_mut(|data| {
            let sets = data.get_temp_mut_or_default::<Vec<Set>>(kept);
            let set = sets.iter_mut().find(|set| set.key == key)?;
            set.used = now;
            Some(set.clone())
        });
        let (job, ends) = match &known {
            Some(set) => (set.job.clone(), set.ends.clone()),
            None => self.job(ctx, words, limit),
        };
        let drawn = ctx.fonts_mut(|fonts| fonts.layout_job((*job).clone()));
        // It differs after egui has drawn all letters anew.
        if let Some(set) = known.filter(|set| Arc::ptr_eq(&set.drawn, &drawn)) {
            return set.shown;
        }
        let shown = Arc::new(self.place(ppp, &drawn, words, &ends, limit));
        let set = Set {
            key,
            used: now,
            job,
            ends,
            drawn,
            shown: shown.clone(),
        };
        ctx.data_mut(|data| {
            let sets = data.get_temp_mut_or_default::<Vec<Set>>(kept);
            sets.retain(|set| set.key != key && set.used + 1 >= now);
            sets.push(set);
        });
        shown
    }

    /// The lines of these words, and which of them someone ended.
    fn job(&self, ctx: &Context, words: &str, limit: f32) -> (Arc<LayoutJob>, Arc<[bool]>) {
        let seen = Arc::new(measured(ctx, &self.kind, &[span(words)], true));
        let words = Words {
            kind: self.kind,
            spans: Vec::new(),
            seen: seen.clone(),
        };
        let letters = &seen.letters;
        let lines = match self.kind.wrap {
            Wrap::Never => vec![line(0..letters.len(), 0.)],
            _ => words.broken(limit + SLACK),
        };
        let format = TextFormat {
            font_id: self.kind.font(),
            color: Color32::PLACEHOLDER,
            valign: Align::Min,
            ..Default::default()
        };
        let mut job = LayoutJob {
            round_output_to_gui: false,
            ..Default::default()
        };
        job.wrap.max_width = f32::INFINITY;
        let mut ends = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            // The spaces at the end belong to the line as well.
            let next = lines.get(index + 1).map(|next| next.letters.start);
            let hard = next.is_some_and(|next| letters[next - 1].hard);
            let end = next.map_or(letters.len(), |next| next - usize::from(hard));
            let own = letters[line.letters.start..end].iter();
            let mut text: String = own.map(|letter| letter.drawn).collect();
            if next.is_some() {
                text.push('\n');
            }
            job.append(&text, self.lead, format.clone());
            ends.push(hard);
        }
        (Arc::new(job), ends.into())
    }

    /// The lines where a browser has them, with the words as someone typed
    /// them for the cursor and for a screen reader.
    fn place(&self, ppp: f32, drawn: &Galley, words: &str, ends: &[bool], limit: f32) -> Galley {
        let mut placed = drawn.clone();
        let first = self.baseline(ppp, 0);
        let right = match self.kind.wrap {
            Wrap::Never => f32::INFINITY,
            _ => self.lead + limit,
        };
        let (mut size, mut bounds) = (vec2(0., 0.), Rect::NOTHING);
        for (index, row) in placed.rows.iter_mut().enumerate() {
            let top = self.baseline(ppp, index) - first;
            let below = self.baseline(ppp, index + 1) - first;
            row.pos = pos2(0., top);
            let own = Arc::make_mut(&mut row.row);
            own.ends_with_newline = ends.get(index).copied().unwrap_or_default();
            own.size = vec2(own.size.x.clamp(self.lead, right), below - top);
            for glyph in &mut own.glyphs {
                glyph.chr = fonts::written(glyph.chr);
                // A space can stand behind the end of a full line. The cursor
                // stays in the field.
                glyph.pos.x = glyph.pos.x.min(right);
                glyph.advance_width = glyph.advance_width.min(right - glyph.pos.x);
            }
            bounds |= own.visuals.mesh_bounds.translate(vec2(0., top));
            size = vec2(size.x.max(own.size.x), below);
        }
        placed.mesh_bounds = bounds;
        placed.rect = Rect::from_min_size(Pos2::ZERO, size);
        let mut job = (*placed.job).clone();
        words.clone_into(&mut job.text);
        placed.job = Arc::new(job);
        placed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::width_of;

    fn ready() -> Context {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(Default::default(), |_| {});
        ctx
    }

    fn set(ctx: &Context, words: &str, width: f32, lines: bool) -> Arc<Galley> {
        let area = Rect::from_min_size(pos2(16.3, 100.), vec2(width, 200.));
        let typed = Typed::new(ctx, &Type::default(), area, lines);
        typed.set(ctx, words, typed.field(ctx).width())
    }

    fn rows(galley: &Galley) -> Vec<String> {
        galley.rows.iter().map(|row| row.text()).collect()
    }

    #[test]
    fn a_word_stays_in_its_line_when_only_the_space_behind_it_has_no_room() {
        let ctx = ready();
        let width = width_of(&ctx, Type::default(), "one two") + 1.;
        let galley = set(&ctx, "one two three", width, true);
        assert_eq!(rows(&galley), ["one two ", "three"]);
        // Neither the space nor the cursor behind it leaves the field.
        assert!(galley.size().x <= width + 1., "{}", galley.size().x);
        let galley = set(&ctx, "one two three", width - 1.5, true);
        assert_eq!(rows(&galley), ["one ", "two ", "three"]);
        assert_eq!(
            typed_rows(&ctx, &Type::default(), "one two three", width),
            2
        );
    }

    #[test]
    fn the_cursor_finds_every_letter_that_someone_typed() {
        let ctx = ready();
        for words in [
            "",
            "\n",
            "Hi,\r\n\r\n\tone two three at 9:15  \n",
            "  a long line that breaks more than once  ",
        ] {
            for lines in [true, false] {
                let galley = set(&ctx, words, 60., lines);
                assert_eq!(galley.text(), words);
                let count: usize = galley
                    .rows
                    .iter()
                    .map(|row| row.char_count_including_newline())
                    .sum();
                assert_eq!(count, words.chars().count(), "{words:?}");
                assert!(!galley.rows.last().unwrap().ends_with_newline);
            }
        }
        // A sign beside digits has another form, which only the eye sees.
        let galley = set(&ctx, "9:15", 200., true);
        assert_eq!(rows(&galley), ["9:15"]);
    }

    #[test]
    fn many_lines_keep_the_exact_height_of_a_line() {
        let ctx = ready();
        let galley = set(&ctx, &["line"; 26].join("\n"), 200., true);
        let last = galley.rows.last().unwrap().pos.y;
        assert!((last - 25. * Type::default().line_height()).abs() <= 1.);
        for pair in galley.rows.windows(2) {
            assert!((pair[0].max_y() - pair[1].min_y()).abs() < 0.01);
        }
    }

    #[test]
    fn the_same_words_are_set_once() {
        let ctx = ready();
        let first = set(&ctx, "one two three", 60., true);
        assert!(Arc::ptr_eq(&first, &set(&ctx, "one two three", 60., true)));
        assert!(!Arc::ptr_eq(&first, &set(&ctx, "one two three", 50., true)));
    }
}
