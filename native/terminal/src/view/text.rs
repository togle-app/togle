//! Text as a browser sets it. Lines break at the same words, keep the exact
//! line height of the design and sit on whole device pixels. All widths come
//! from the font files.
use crate::theme::fonts;
use egui::{
    Align, Color32, Context, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, TextFormat,
    Vec2, epaint::TextShape, pos2, text::LayoutJob, vec2,
};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::{Arc, LazyLock, Mutex},
};
use ttf_parser::Face as Font;

mod typed;
pub(super) use typed::Typed;
pub use typed::typed_rows;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Text,
    /// Titles.
    Head,
    Mono,
}

/// What text does when its box is too narrow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Normal,
    /// `text-wrap: balance`: lines of about the same length.
    Balance,
    /// `text-wrap: pretty`: no short word alone in the last line.
    Pretty,
    /// Stays on one line and runs out of its box.
    Never,
    /// Stays on one line and ends in an ellipsis.
    Ellipsis,
    /// At most this many lines, the last one with an ellipsis.
    Lines(usize),
}

impl Wrap {
    fn single(self) -> bool {
        matches!(self, Self::Never | Self::Ellipsis)
    }
}

/// The text properties that a box passes on to what is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub face: Face,
    pub size: f32,
    pub weight: u16,
    pub spacing: f32,
    /// Times the size, or a number of points when it is negative.
    pub line: f32,
    pub tabular: bool,
    pub upper: bool,
    /// How much later the first line starts, as beside a small mark.
    pub indent: f32,
    pub align: Align,
    pub wrap: Wrap,
}

impl Default for Type {
    fn default() -> Self {
        Self {
            face: Face::Text,
            size: 14.,
            weight: 440,
            spacing: 0.,
            line: 1.48,
            tabular: false,
            upper: false,
            indent: 0.,
            align: Align::Min,
            wrap: Wrap::Normal,
        }
    }
}

impl Type {
    pub fn line_height(&self) -> f32 {
        if self.line < 0. {
            return -self.line;
        }
        // A browser cuts lengths to steps of 1/64. Many lines would add up to
        // a pixel without that.
        (self.line * self.size * 64. + 0.001).floor() / 64.
    }

    pub fn font(&self) -> FontId {
        match self.face {
            Face::Text => fonts::text(self.size, self.weight),
            Face::Head => fonts::head(self.size, self.weight),
            Face::Mono => FontId::monospace(self.size),
        }
    }

    /// From the top of a line to its baseline, in points.
    pub(super) fn drop(&self, ppp: f32) -> f32 {
        let (up, down) = fonts::reach(&self.font());
        let up = (up * self.size * ppp).round();
        let down = (down * self.size * ppp).round();
        (((self.line_height() * ppp - up - down) / 2.).floor() + up) / ppp
    }
}

/// What a box changes about the text in it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TypeSet {
    pub face: Option<Face>,
    pub size: Option<f32>,
    pub weight: Option<u16>,
    pub spacing: Option<f32>,
    pub line: Option<f32>,
    pub tabular: Option<bool>,
    pub upper: Option<bool>,
    pub indent: Option<f32>,
    pub align: Option<Align>,
    pub wrap: Option<Wrap>,
}

impl TypeSet {
    pub fn over(&self, outer: &Type) -> Type {
        Type {
            face: self.face.unwrap_or(outer.face),
            size: self.size.unwrap_or(outer.size),
            weight: self.weight.unwrap_or(outer.weight),
            spacing: self.spacing.unwrap_or(outer.spacing),
            line: self.line.unwrap_or(outer.line),
            tabular: self.tabular.unwrap_or(outer.tabular),
            upper: self.upper.unwrap_or(outer.upper),
            indent: self.indent.unwrap_or(outer.indent),
            align: self.align.unwrap_or(outer.align),
            wrap: self.wrap.unwrap_or(outer.wrap),
        }
    }
}

/// A run of text with one look. Its size is the one of the text around it.
#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub weight: Option<u16>,
    pub face: Option<Face>,
    pub ink: Option<Color32>,
    pub underline: bool,
}

pub fn span(text: impl Into<String>) -> Span {
    Span {
        text: text.into(),
        weight: None,
        face: None,
        ink: None,
        underline: false,
    }
}

impl Span {
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = Some(weight);
        self
    }

    pub fn ink(mut self, ink: Color32) -> Self {
        self.ink = Some(ink);
        self
    }
}

/// One letter of a text and what a line may do beside it.
#[derive(Clone, Copy, Debug)]
struct Letter {
    /// As it is drawn, which can be another form of the same letter.
    drawn: char,
    span: u16,
    width: f32,
    /// How much closer it is to the letter before it.
    kern: f32,
    space: bool,
    /// The text goes on in the next line.
    hard: bool,
    /// A line may end behind it.
    end: bool,
}

/// The widths of a text. They don't depend on the box around it.
#[derive(Debug)]
struct Measured {
    letters: Vec<Letter>,
    /// On one line, without wrapping.
    width: f32,
    /// The widest part that can't break.
    word: f32,
}

/// The letters of one line and its width.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    letters: Range<usize>,
    width: f32,
    /// It ends in an ellipsis.
    cut: bool,
}

/// Text that is ready to be measured and painted.
#[derive(Clone, Debug)]
pub(super) struct Words {
    kind: Type,
    spans: Vec<Span>,
    seen: Arc<Measured>,
}

/// Words in their place, as they were painted in an earlier frame.
#[derive(Debug)]
pub(super) struct Placed {
    atlas: Arc<Galley>,
    area: Rect,
    at: Pos2,
    galley: Arc<Galley>,
}

impl Placed {
    /// Something that egui looks up again in each frame. It is another one
    /// after egui made its picture of all letters anew. Letters from before
    /// that point to the wrong places in the new picture.
    pub fn atlas(ctx: &Context) -> Arc<Galley> {
        let nothing =
            LayoutJob::simple_singleline(String::new(), FontId::default(), Color32::PLACEHOLDER);
        ctx.fonts_mut(|fonts| fonts.layout_job(nothing))
    }

    pub fn new(words: &Words, ctx: &Context, area: Rect, atlas: Arc<Galley>) -> Self {
        let (at, galley) = words.place(ctx, area);
        Self {
            atlas,
            area,
            at,
            galley,
        }
    }

    /// Whether the words would come out the same in this place.
    pub fn fits(&self, area: Rect, atlas: &Arc<Galley>) -> bool {
        self.area == area && Arc::ptr_eq(&self.atlas, atlas)
    }

    pub fn get(&self) -> (Pos2, Arc<Galley>) {
        (self.at, self.galley.clone())
    }
}

/// A browser stores widths in steps of 1/64 and rounds them up.
fn up(width: f32) -> f32 {
    (width * 64.).ceil() / 64.
}

/// How much a line may be wider than its box because of rounding.
const SLACK: f32 = 0.02;

/// How wide this is on one line.
pub fn width_of(ctx: &Context, kind: Type, words: &str) -> f32 {
    Words::new(ctx, kind, vec![span(words)]).widths().0
}

impl Words {
    pub fn new(ctx: &Context, kind: Type, spans: Vec<Span>) -> Self {
        let seen = measure(ctx, &kind, &spans);
        Self { kind, spans, seen }
    }

    pub fn plain(&self) -> String {
        self.spans.iter().map(|span| &*span.text).collect()
    }

    /// The width that text wants without a limit, and the least it can take.
    pub fn widths(&self) -> (f32, f32) {
        let least = match self.kind.wrap {
            Wrap::Normal | Wrap::Lines(_) | Wrap::Balance | Wrap::Pretty => self.seen.word,
            Wrap::Never => self.seen.width,
            Wrap::Ellipsis => 0.,
        };
        (self.kind.indent + self.seen.width, least)
    }

    pub fn size(&self, ctx: &Context, width: f32) -> Vec2 {
        let lines = self.lines(ctx, width);
        let widest = lines.iter().map(|line| line.width).fold(0., f32::max);
        // Text that breaks or ends in an ellipsis takes all the room it has.
        let full = lines.len() > 1 || lines.iter().any(|line| line.cut);
        let widest = if full { width } else { up(widest) };
        vec2(widest, self.kind.line_height() * lines.len().max(1) as f32)
    }

    fn lines(&self, ctx: &Context, width: f32) -> Vec<Line> {
        let limit = width + SLACK;
        let mut lines = match self.kind.wrap {
            Wrap::Never | Wrap::Ellipsis => vec![Line {
                letters: 0..self.seen.letters.len(),
                width: self.kind.indent + self.seen.width,
                cut: false,
            }],
            Wrap::Balance => self.balanced(limit),
            Wrap::Pretty => self.pretty(limit),
            Wrap::Normal | Wrap::Lines(_) => self.broken(limit),
        };
        let cut = match self.kind.wrap {
            Wrap::Ellipsis => self.kind.indent + self.seen.width > limit,
            Wrap::Lines(most) if lines.len() > most.max(1) => {
                lines.truncate(most.max(1));
                let last = lines.last_mut().expect("there is a line");
                last.letters.end = self.seen.letters.len();
                true
            }
            _ => false,
        };
        if cut {
            let dots = self.dots(ctx);
            let line = lines.last_mut().expect("there is a line");
            let mut x = if line.letters.start == 0 {
                self.kind.indent
            } else {
                0.
            };
            let mut end = line.letters.start;
            for index in line.letters.clone() {
                let letter = self.seen.letters[index];
                let next = x + letter.width + letter.kern;
                if next + dots > limit || letter.hard {
                    break;
                }
                x = next;
                end = index + 1;
            }
            line.letters.end = end;
            line.width = x + dots;
            line.cut = true;
        }
        lines
    }

    /// The width of the ellipsis at the end of a cut line.
    fn dots(&self, ctx: &Context) -> f32 {
        let spans = [span("…")];
        measure(ctx, &self.kind, &spans).width
    }

    /// The lines with about the same length that need no more lines than
    /// full ones.
    fn balanced(&self, limit: f32) -> Vec<Line> {
        let full = self.broken(limit);
        if full.len() < 2 {
            return full;
        }
        let (mut low, mut high) = (0., limit);
        for _ in 0..12 {
            let middle = (low + high) / 2.;
            let fits = self.seen.word <= middle && self.broken(middle).len() <= full.len();
            if fits {
                high = middle;
            } else {
                low = middle;
            }
        }
        self.broken(high)
    }

    /// A word alone in the last line that takes less than a third of it gets
    /// the one before it. The last four lines share the room that this costs.
    /// Three words or fewer stay as they are, as in Chrome.
    fn pretty(&self, limit: f32) -> Vec<Line> {
        let letters = &self.seen.letters;
        let mut full = self.broken(limit);
        let count = full.len();
        let Some(last) = full.last().filter(|_| count > 1) else {
            return full;
        };
        let more = letters[last.letters.clone()].iter().any(|one| one.space);
        let few = letters.iter().filter(|one| one.space).count() < 3;
        if few || more || last.width >= limit / 3. || letters.iter().any(|one| one.hard) {
            return full;
        }
        let first = count.saturating_sub(4);
        let start = full[first].letters.start;
        let words = letters[start..].split(|one| one.space);
        let words = words.scan(start, |at, word| {
            let from = *at;
            *at += word.len() + 1;
            Some(from..from + word.len())
        });
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        let line = |from: usize, to: usize| {
            let range = words[from].start..words[to].end;
            let width = letters[range.clone()]
                .iter()
                .map(|one| one.width + one.kern);
            let width = width.sum::<f32>() - letters[range.start].kern;
            (width <= limit).then(|| line(range, width))
        };
        // The best way to put the words from here into one line more each turn.
        let most = words.len();
        let mut ways: Vec<Option<(f32, Vec<Line>)>> = (0..most)
            .map(|from| {
                let last = (from + 1 < most).then(|| line(from, most - 1)).flatten();
                last.map(|last| (0., vec![last]))
            })
            .collect();
        for _ in first + 1..count {
            ways = (0..most)
                .map(|from| {
                    let next = (from..most - 1).map_while(|to| Some((to, line(from, to)?)));
                    let next = next.filter_map(|(to, line)| {
                        let (cost, rest) = ways[to + 1].as_ref()?;
                        Some((cost + (limit - line.width).powi(2), line, rest))
                    });
                    let best = next.min_by(|one, other| one.0.total_cmp(&other.0));
                    best.map(|(cost, line, rest)| {
                        (
                            cost,
                            [line].into_iter().chain(rest.iter().cloned()).collect(),
                        )
                    })
                })
                .collect();
        }
        if let Some((_, way)) = ways.swap_remove(0) {
            full.truncate(first);
            full.extend(way);
        }
        full
    }

    fn broken(&self, limit: f32) -> Vec<Line> {
        let letters = &self.seen.letters;
        let mut lines = Vec::new();
        let mut start = 0;
        // Up to here, and to the last letter that isn't a space.
        let (mut x, mut ink) = (self.kind.indent, self.kind.indent);
        // Where the line can end: its last letter, the next line and its width.
        let mut stop: Option<(usize, usize, f32)> = None;
        let mut index = 0;
        while index < letters.len() {
            let letter = letters[index];
            if letter.hard {
                lines.push(line(start..index, ink));
                (start, x, ink, stop) = (index + 1, 0., 0., None);
                index += 1;
                continue;
            }
            let kern = if index == start { 0. } else { letter.kern };
            if letter.space {
                x += letter.width + kern;
                stop = Some((index, index + 1, ink));
                index += 1;
                continue;
            }
            if x + kern + letter.width > limit && index > start {
                let (end, mut next, width) = stop.unwrap_or((index, index, ink));
                lines.push(line(start..end, width));
                while letters.get(next).is_some_and(|letter| letter.space) {
                    next += 1;
                }
                (start, x, ink, stop) = (next, 0., 0., None);
                index = next;
                continue;
            }
            x += kern + letter.width;
            ink = x;
            index += 1;
            if letter.end {
                stop = Some((index, index, x));
            }
        }
        lines.push(line(start..letters.len(), ink));
        lines
    }

    /// Where the text goes and how it looks in this box.
    pub fn place(&self, ctx: &Context, area: Rect) -> (Pos2, Arc<Galley>) {
        let ppp = ctx.pixels_per_point();
        let lines = self.lines(ctx, area.width());
        // The painter rounds this place to a whole pixel, so what is left of a
        // pixel goes in front of the first letter.
        let origin = pos2(
            ((area.left() * ppp + 0.01).floor()) / ppp,
            (area.top() * ppp).floor() / ppp,
        );
        let mut job = LayoutJob {
            round_output_to_gui: false,
            ..Default::default()
        };
        job.wrap.max_width = f32::INFINITY;
        let mut lefts = Vec::with_capacity(lines.len());
        // What egui must not know: the letters as they were written.
        let mut written = String::new();
        for (row, line) in lines.iter().enumerate() {
            let free = area.width() - line.width;
            let shift = match self.kind.align {
                Align::Min => 0.,
                Align::Center => free / 2.,
                Align::Max => free,
            };
            // A line that is too long starts at the left, as in a browser.
            let indent = if row == 0 { self.kind.indent } else { 0. };
            let left = (area.left() + shift.max(0.) + indent) * ppp;
            let whole = (left + 0.01).floor();
            let mut lead = (left - whole).max(0.) / ppp;
            lefts.push(whole / ppp - origin.x);
            let mut text = String::new();
            let mut last = None;
            let mut runs = Vec::new();
            for letter in &self.seen.letters[line.letters.clone()] {
                if last.is_some_and(|last| last != letter.span) {
                    runs.push((last, std::mem::take(&mut text)));
                }
                last = Some(letter.span);
                text.push(letter.drawn);
            }
            if line.cut {
                text.push('…');
            }
            if row + 1 < lines.len() {
                text.push('\n');
            }
            runs.push((last.or(Some(0)), text));
            for (span, text) in runs {
                let span = &self.spans[usize::from(span.unwrap_or(0))];
                let ink = span.ink.unwrap_or(Color32::PLACEHOLDER);
                let format = TextFormat {
                    font_id: self.own(span).font(),
                    extra_letter_spacing: self.kind.spacing,
                    color: ink,
                    valign: Align::Min,
                    ..Default::default()
                };
                written.extend(text.chars().map(fonts::written));
                job.append(&text, std::mem::take(&mut lead), format);
            }
        }
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        let mut placed = (*galley).clone();
        let mut bounds = Rect::NOTHING;
        let height = self.kind.line_height();
        let drop = self.kind.drop(ppp);
        for (index, row) in placed.rows.iter_mut().enumerate() {
            let line = area.top() + index as f32 * height + drop;
            let baseline = (line * ppp + 0.5).floor() / ppp;
            let ascent = row.glyphs.first().map_or(0., |glyph| glyph.font_ascent);
            let own = (ascent * ppp).round() / ppp;
            row.pos.y = baseline - own - origin.y;
            row.pos.x = lefts.get(index).copied().unwrap_or(0.);
            bounds |= row.visuals.mesh_bounds.translate(row.pos.to_vec2());
        }
        placed.mesh_bounds = bounds;
        placed.rect = placed.rect.union(bounds);
        if written != placed.job.text {
            let mut job = (*placed.job).clone();
            job.text = written;
            placed.job = Arc::new(job);
        }
        (origin, Arc::new(placed))
    }

    fn own(&self, span: &Span) -> Type {
        own(&self.kind, span)
    }

    /// Paints the letters that [`Self::place`] put into this area.
    pub fn paint(
        &self,
        painter: &Painter,
        area: Rect,
        ink: Color32,
        (origin, galley): (Pos2, Arc<Galley>),
    ) {
        self.note(painter, area, ink);
        if self.spans.iter().any(|span| span.underline) {
            self.underline(painter, area, ink);
        }
        let shape = Shape::Text(TextShape::new(origin, galley, ink));
        if self.thin(painter, ink) {
            painter.add(shape.clone());
        }
        painter.add(shape);
    }

    /// The light theme fills the edges of letters for dark ones on a light
    /// page. White ones on a button get too thin that way. Drawn twice, their
    /// edges are as full as those of the dark theme.
    fn thin(&self, painter: &Painter, ink: Color32) -> bool {
        let white = |ink: Color32| ink.is_opaque() && ink.intensity() > 0.9;
        !painter.ctx().style().visuals.dark_mode
            && painter.opacity() >= 1.
            && white(ink)
            && self.spans.iter().all(|span| span.ink.is_none_or(white))
    }

    /// Keeps where each word is, when a picture of the page asks for it.
    pub fn note(&self, painter: &Painter, area: Rect, ink: Color32) {
        let mut notes = NOTES.lock().unwrap_or_else(|error| error.into_inner());
        let Some(notes) = &mut *notes else { return };
        let ppp = painter.pixels_per_point();
        let (above, below) = fonts::reach(&self.kind.font());
        let round = |part: f32| (part * self.kind.size * ppp).round() / ppp;
        for (row, line) in self.lines(painter.ctx(), area.width()).iter().enumerate() {
            let free = (area.width() - line.width).max(0.);
            let mut x = area.left()
                + match self.kind.align {
                    Align::Min => 0.,
                    Align::Center => free / 2.,
                    Align::Max => free,
                };
            if row == 0 {
                x += self.kind.indent;
            }
            let height = self.kind.line_height();
            let baseline = area.top() + row as f32 * height + self.kind.drop(ppp);
            let mut add = |word: &mut String, span: u16, from: f32, to: f32| {
                let rect = Rect::from_min_max(
                    pos2(from, baseline - round(above)),
                    pos2(to, baseline + round(below)),
                );
                let word = std::mem::take(word);
                if word.is_empty() || !painter.clip_rect().intersects(rect) {
                    return;
                }
                let own = &self.spans[usize::from(span)];
                notes.push(Note {
                    word,
                    rect,
                    size: self.kind.size,
                    weight: self.own(own).weight,
                    ink: own.ink.unwrap_or(ink),
                });
            };
            let (mut word, mut from, mut last) = (String::new(), x, 0);
            for letter in &self.seen.letters[line.letters.clone()] {
                let next = x + letter.width + letter.kern;
                let space = letter.space || fonts::written(letter.drawn) == '\u{a0}';
                if space || letter.span != last {
                    add(&mut word, last, from, x);
                }
                if !space {
                    if word.is_empty() {
                        from = x;
                    }
                    last = letter.span;
                    word.push(fonts::written(letter.drawn));
                }
                x = next;
            }
            if line.cut {
                word.push('…');
                x = area.left() + line.width;
            }
            add(&mut word, last, from, x);
        }
    }

    fn underline(&self, painter: &Painter, area: Rect, ink: Color32) {
        let ppp = painter.pixels_per_point();
        let height = self.kind.line_height();
        for (row, line) in self.lines(painter.ctx(), area.width()).iter().enumerate() {
            let free = (area.width() - line.width).max(0.);
            let mut x = match self.kind.align {
                Align::Min => area.left(),
                Align::Center => area.left() + free / 2.,
                Align::Max => area.left() + free,
            };
            if row == 0 {
                x += self.kind.indent;
            }
            let baseline = area.top() + row as f32 * height + self.kind.drop(ppp);
            let top = ((baseline + self.kind.size * 0.1) * ppp).round() / ppp;
            for letter in &self.seen.letters[line.letters.clone()] {
                let next = x + letter.width + letter.kern;
                let span = &self.spans[usize::from(letter.span)];
                if span.underline {
                    let rect = Rect::from_min_max(pos2(x, top), pos2(next, top + 1. / ppp));
                    painter.rect_filled(rect, 0, span.ink.unwrap_or(ink));
                }
                x = next;
            }
        }
    }
}

/// A word on a page, for comparing the page with its design.
#[derive(Clone, Debug)]
pub struct Note {
    pub word: String,
    pub rect: Rect,
    pub size: f32,
    pub weight: u16,
    pub ink: Color32,
}

static NOTES: Mutex<Option<Vec<Note>>> = Mutex::new(None);

/// Starts to keep every word that is painted from now on, and returns those
/// since the last call.
pub fn notes() -> Vec<Note> {
    let mut notes = NOTES.lock().unwrap_or_else(|error| error.into_inner());
    notes.replace(Vec::new()).unwrap_or_default()
}

fn line(letters: Range<usize>, width: f32) -> Line {
    Line {
        letters,
        width,
        cut: false,
    }
}

fn own(kind: &Type, span: &Span) -> Type {
    Type {
        weight: span.weight.unwrap_or(kind.weight),
        face: span.face.unwrap_or(kind.face),
        ..*kind
    }
}

type Texts = Mutex<HashMap<u64, Arc<Measured>>>;
/// The same texts come back in every frame, so their widths stay here.
static TEXTS: LazyLock<Texts> = LazyLock::new(Mutex::default);
const MOST_TEXTS: usize = 20_000;

fn measure(ctx: &Context, kind: &Type, spans: &[Span]) -> Arc<Measured> {
    let mut hasher = DefaultHasher::new();
    (kind.face, kind.size.to_bits(), kind.weight).hash(&mut hasher);
    (kind.spacing.to_bits(), kind.tabular, kind.upper).hash(&mut hasher);
    kind.wrap.single().hash(&mut hasher);
    for span in spans {
        (&span.text, span.weight, span.face).hash(&mut hasher);
    }
    let key = hasher.finish();
    let texts = || TEXTS.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(known) = texts().get(&key) {
        return known.clone();
    }
    let measured = Arc::new(measured(ctx, kind, spans, false));
    let mut texts = texts();
    if texts.len() >= MOST_TEXTS {
        texts.clear();
    }
    texts.insert(key, measured.clone());
    measured
}

/// Each letter with its width. The text of a field keeps the ones that nobody
/// sees, because a cursor counts them.
fn measured(ctx: &Context, kind: &Type, spans: &[Span], typed: bool) -> Measured {
    let mut letters = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        let own = own(kind, span);
        let text = if kind.upper {
            span.text.to_uppercase()
        } else {
            span.text.clone()
        };
        let drawn = if own.face == Face::Text {
            fonts::shaped(&text, kind.tabular)
        } else {
            text
        };
        let font = own.font();
        let metrics = metrics(&font.family);
        let mut last = None;
        for char in drawn.chars() {
            let char = match char {
                '\n' if !kind.wrap.single() => {
                    last = None;
                    letters.push(Letter {
                        drawn: '\n',
                        span: index as u16,
                        width: 0.,
                        kern: 0.,
                        space: false,
                        hard: true,
                        end: false,
                    });
                    continue;
                }
                '\r' | '\t' if typed => char,
                '\r' => continue,
                '\n' | '\t' => ' ',
                char => char,
            };
            let metrics = metrics.as_ref().filter(|_| !char.is_control());
            let known = metrics.and_then(|metrics| {
                let (glyph, width) = metrics.letter(char)?;
                let kern = last.map_or(0., |last| metrics.pair(last, glyph));
                Some((glyph, width * own.size, kern * own.size))
            });
            let (width, kern) = match known {
                Some((glyph, width, kern)) => {
                    last = Some(glyph);
                    (width, kern)
                }
                None => {
                    last = None;
                    (ctx.fonts_mut(|fonts| fonts.glyph_width(&font, char)), 0.)
                }
            };
            letters.push(Letter {
                drawn: char,
                span: index as u16,
                width: width + kind.spacing,
                kern,
                space: matches!(fonts::written(char), ' ' | '\t'),
                hard: false,
                end: false,
            });
        }
    }
    for index in 0..letters.len() {
        let at = |index: Option<usize>| {
            let letter = letters.get(index?)?;
            (!letter.hard).then(|| fonts::written(letter.drawn))
        };
        let around = [at(index.checked_sub(1)), at(Some(index + 1))];
        letters[index].end = ends(fonts::written(letters[index].drawn), around);
    }
    let (mut width, mut word) = (0_f32, 0_f32);
    let (mut x, mut part) = (0., 0.);
    for letter in &letters {
        if letter.hard {
            (x, part) = (0., 0.);
            continue;
        }
        x += letter.width + letter.kern;
        if letter.space {
            part = 0.;
            continue;
        }
        part += letter.width + letter.kern;
        width = width.max(x);
        word = word.max(part);
        if letter.end {
            part = 0.;
        }
    }
    Measured {
        letters,
        width: up(width),
        word: up(word),
    }
}

/// Whether a line may end behind this letter, by the rules of Unicode as a
/// browser applies them. Spaces are not part of this.
fn ends(letter: char, [before, after]: [Option<char>; 2]) -> bool {
    let Some(after) = after else { return false };
    if after == ' ' {
        return false;
    }
    match letter {
        '-' | '‐' => {
            let word = before.is_some_and(char::is_alphanumeric);
            word && after.is_alphabetic() || word && after.is_ascii_digit()
        }
        '–' | '—' => !matches!(after, '.' | ',' | '!' | '?' | ')'),
        '\u{200b}' => true,
        letter => wide(letter) && !closing(after) || wide(after) && !opening(letter),
    }
}

/// Letters of scripts that have no spaces between words.
fn wide(letter: char) -> bool {
    matches!(letter as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF01..=0xFF60 | 0x20000..=0x3FFFF)
        && !closing(letter)
        && !opening(letter)
}

fn closing(letter: char) -> bool {
    matches!(
        letter,
        '.' | ','
            | ':'
            | ';'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '"'
            | '\''
            | '”'
            | '’'
            | '…'
            | '、'
            | '。'
            | '，'
            | '．'
            | '！'
            | '？'
            | '：'
            | '；'
            | '）'
            | '】'
            | '」'
            | '』'
            | '》'
            | 'ー'
    )
}

fn opening(letter: char) -> bool {
    matches!(
        letter,
        '(' | '[' | '{' | '"' | '\'' | '“' | '‘' | '（' | '【' | '「' | '『' | '《'
    )
}

/// Letter widths of one face, straight from its file.
struct Metrics {
    font: Font<'static>,
    unit: f32,
    glyphs: usize,
    /// Which pairs of letters move, by both glyph numbers.
    pairs: Vec<i16>,
}

impl Metrics {
    fn new(bytes: &'static [u8]) -> Self {
        let font = Font::parse(bytes, 0).expect("Togle embeds valid fonts");
        let glyphs = usize::from(font.number_of_glyphs());
        let mut pairs = vec![0; glyphs * glyphs];
        let kern = font.tables().kern.into_iter();
        for table in kern.flat_map(|kern| kern.subtables) {
            if let ttf_parser::kern::Format::Format0(table) = table.format {
                for pair in table.pairs {
                    let place = usize::from(pair.left().0) * glyphs + usize::from(pair.right().0);
                    pairs[place] = pair.value;
                }
            }
        }
        let unit = 1. / f32::from(font.units_per_em());
        Self {
            font,
            unit,
            glyphs,
            pairs,
        }
    }

    fn letter(&self, char: char) -> Option<(u16, f32)> {
        let glyph = self.font.glyph_index(char)?;
        let width = self.font.glyph_hor_advance(glyph)?;
        Some((glyph.0, f32::from(width) * self.unit))
    }

    fn pair(&self, left: u16, right: u16) -> f32 {
        let place = usize::from(left) * self.glyphs + usize::from(right);
        f32::from(self.pairs[place]) * self.unit
    }
}

type Known = Mutex<Vec<(FontFamily, Arc<Metrics>)>>;
static KNOWN: LazyLock<Known> = LazyLock::new(Mutex::default);

fn metrics(family: &FontFamily) -> Option<Arc<Metrics>> {
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((_, metrics)) = known.iter().find(|(name, _)| name == family) {
        return Some(metrics.clone());
    }
    let metrics = Arc::new(Metrics::new(fonts::bytes(family)?));
    known.push((family.clone(), metrics.clone()));
    Some(metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Context {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let _ = ctx.run(Default::default(), |_| {});
        ctx
    }

    fn lines(kind: Type, text: &str, width: f32) -> Vec<String> {
        let ctx = ready();
        let words = Words::new(&ctx, kind, vec![span(text)]);
        let letters = &words.seen.letters;
        let lines = words.lines(&ctx, width);
        lines
            .iter()
            .map(|line| {
                let range = line.letters.clone();
                let mut text: String = letters[range]
                    .iter()
                    .map(|letter| fonts::written(letter.drawn))
                    .collect();
                if line.cut {
                    text.push('…');
                }
                text
            })
            .collect()
    }

    #[test]
    fn a_title_has_no_short_word_alone_in_its_last_line() {
        let title = Type {
            face: Face::Head,
            weight: 670,
            size: 30.,
            spacing: -0.85,
            ..Type::default()
        };
        let words = "Use the agents you already have";
        let pretty = Type {
            wrap: Wrap::Pretty,
            ..title
        };
        let usual = ["Use the agents you already", "have"];
        assert_eq!(lines(title, words, 394.), usual);
        let better = ["Use the agents you", "already have"];
        assert_eq!(lines(pretty, words, 394.), better);
        let more = ["Use the", "agents you", "already have"];
        assert_eq!(lines(pretty, words, 211.), more);
        assert_eq!(lines(pretty, words, 600.), [words]);
        assert_eq!(
            lines(pretty, "Storefront design review", 283.),
            ["Storefront design", "review"]
        );
        assert_eq!(
            lines(pretty, "Useful onboarding", 200.),
            ["Useful", "onboarding"]
        );
    }

    #[test]
    fn a_line_ends_at_spaces_and_hyphens_and_breaks_long_words() {
        let kind = Type::default();
        assert_eq!(lines(kind, "one two three", 60.), ["one two", "three"]);
        assert_eq!(lines(kind, "a well-known", 50.), ["a well-", "known"]);
        assert_eq!(lines(kind, "one\ntwo", 200.), ["one", "two"]);
        assert_eq!(lines(kind, "at -5 degrees", 34.), ["at -5", "degr", "ees"]);
        assert_eq!(lines(kind, "", 34.), [""]);
        let kind = Type {
            indent: 24.,
            ..kind
        };
        assert_eq!(lines(kind, "one two three", 66.), ["one", "two three"]);
        let kind = Type {
            tabular: true,
            indent: 0.,
            ..kind
        };
        assert_eq!(
            lines(kind, "9:30 – 10:00 AM", 60.),
            ["9:30 –", "10:00", "AM"]
        );
    }

    #[test]
    fn text_that_may_not_wrap_ends_in_an_ellipsis() {
        let cut = |wrap, width| {
            let kind = Type {
                wrap,
                ..Default::default()
            };
            lines(kind, "Prepare the release notes", width)
        };
        assert_eq!(cut(Wrap::Ellipsis, 100.), ["Prepare the r…"]);
        assert_eq!(cut(Wrap::Ellipsis, 300.), ["Prepare the release notes"]);
        assert_eq!(cut(Wrap::Never, 50.), ["Prepare the release notes"]);
        assert_eq!(cut(Wrap::Lines(2), 60.), ["Prepare", "the rel…"]);
    }

    #[test]
    fn the_painted_line_has_the_width_that_the_layout_expects() {
        let ctx = ready();
        for weight in [440, 610] {
            let kind = Type {
                weight,
                ..Default::default()
            };
            let words = Words::new(&ctx, kind, vec![span("Today at 9:15, WEB-218 Avant")]);
            let area = Rect::from_min_size(pos2(10.4, 20.), vec2(400., 21.));
            let (_, galley) = words.place(&ctx, area);
            let row = &galley.rows[0];
            let last = row.glyphs.last().unwrap();
            let end = last.pos.x + last.advance_width;
            assert!((end - 0.4 - words.seen.width).abs() < 0.6, "{end}");
            assert_eq!(galley.text(), "Today at 9:15, WEB-218 Avant");
        }
    }

    #[test]
    fn a_line_sits_where_a_browser_puts_it() {
        let ctx = ready();
        let words = Words::new(&ctx, Type::default(), vec![span("Today")]);
        let area = Rect::from_min_size(pos2(0., 100.3), vec2(100., 20.72));
        let (origin, galley) = words.place(&ctx, area);
        let row = &galley.rows[0];
        // 14 points of Inter reach 14 up and 3 down, so the line has 3 above.
        let baseline = origin.y + row.pos.y + row.glyphs[0].font_ascent.round();
        assert_eq!(baseline, (100.3_f32 + 1. + 14. + 0.5).floor());
    }

    #[test]
    fn lines_have_the_height_that_a_browser_gives_them() {
        let height = |size: f32, line: f32| {
            let kind = Type {
                size,
                line,
                ..Type::default()
            };
            kind.line_height()
        };
        assert_eq!(height(14., 1.56), 21.828125);
        assert_eq!(height(13., 1.56), 20.265625);
        assert_eq!(height(12., 1.45), 17.390625);
        assert_eq!(height(20., 1.45), 29.);
        assert_eq!(height(13., -16.), 16.);
    }
}
