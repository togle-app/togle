//! Turns the parts of a page into boxes. The sizes are the ones of the design.
use super::{
    Act, AppLook, Appearance, Block, Button, Choice, End, Field, Line, Mark, More, Page, Part,
    Pick, Row, Screen, Seg, Tile, Tool, Word,
    part::{Menu, Typed},
    usage,
};
use crate::{
    theme::{Palette, fonts},
    ui::Symbol,
    view::*,
};
use egui::{Color32, Context, Id, Pos2, Rect, Sense, Shape, Stroke, WidgetType, pos2, vec2};
use std::collections::HashSet;
use taffy::{
    prelude::{AlignItems, JustifyContent, fr, length, minmax, repeat},
    style::RepetitionCount,
};

/// `max-width: 42ch` in a note: the width of 42 digits.
const NOTE: f32 = 321.64;
/// As wide as a space among small words.
const SPACE: f32 = 3.28;

pub(super) struct Drawing<K> {
    ctx: Context,
    p: &'static Palette,
    narrow: bool,
    /// As wide as a phone.
    slim: bool,
    /// Lines in a box that asks for a review look different.
    review: bool,
    /// The field that has the keys.
    focused: Option<Id>,
    pub turned: HashSet<String>,
    pub menus: Vec<Menu<K>>,
    pub fields: Vec<Typed<K>>,
}

impl<K: Clone> Drawing<K> {
    pub fn new(ctx: &Context, p: &'static Palette, narrow: bool, turned: HashSet<String>) -> Self {
        Self {
            ctx: ctx.clone(),
            p,
            narrow,
            slim: ctx.content_rect().width() <= 480.,
            review: false,
            focused: ctx.memory(|memory| memory.focused()),
            turned,
            menus: Vec::new(),
            fields: Vec::new(),
        }
    }

    /// `.settings-rows`, or `.rows` for a page of numbers.
    pub fn page<'a>(&mut self, page: Page<'a, K>, numbers: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let gap = if numbers && self.narrow { 13. } else { 17. };
        let parts: Vec<_> = page.into_iter().map(|part| self.part(part)).collect();
        col().align(AlignItems::STRETCH).gap(gap).kids(parts)
    }

    fn part<'a>(&mut self, part: Part<'a, K>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        match part {
            Part::Block(block) => self.block(block),
            Part::Title(title, note) => block()
                .kid(h3(p, title))
                .kid_if(!note.is_empty(), || about(p, note)),
            Part::About(words) => about(p, words),
            Part::Small(words) => self.sentence(words),
            Part::Note(symbol, words) => flex()
                .align(AlignItems::START)
                .gap(9.)
                .mt(6.)
                .px(12.5)
                .line(1.5)
                .ink(p.muted)
                .kids([icon(symbol, 17.).mt(2.), text(words).min_w(0.)]),
            Part::Problem(words) => problem(p, words),
            Part::Seg(seg) => self.seg(seg),
            Part::Tiles(tiles) => self.tiles(tiles),
            Part::Button(button) => self.button(button, false),
            Part::Line(line) => self.line(line, true, false),
            Part::Lead(words) => para(words).px(14.).line(1.5).ink(p.muted).mt(6.),
            Part::Actions(buttons) => {
                let kids: Vec<_> = buttons
                    .into_iter()
                    .map(|button| self.button(button, false))
                    .collect();
                row().wrap().justify(JustifyContent::END).kids(kids)
            }
            Part::Total(above, number, below) => block()
                .kids([small(p, above), h1(p, number)])
                .kid_if(!below.is_empty(), || para(below)),
            Part::Usage(usage) => usage::usage(p, usage, self.narrow),
            Part::Own(own) => own,
        }
    }

    /// A small sentence with things to press in it.
    fn sentence<'a>(&self, words: Vec<Word<K>>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        if let [Word::Plain(words)] = words.as_slice() {
            return small(p, words.clone());
        }
        // Each word may start a new line, so each one is a box of its own. A
        // space belongs to the word before it, so every line starts at the edge.
        let line = 17.4;
        let mut kids: Vec<El<'a, Act<K>>> = Vec::new();
        for word in words {
            match word {
                Word::Plain(words) => {
                    for (index, one) in words.split(' ').enumerate() {
                        if index > 0
                            && let Some(last) = kids.pop()
                        {
                            kids.push(last.mr(SPACE));
                        }
                        if !one.is_empty() {
                            kids.push(small(p, one).line_px(line).nowrap());
                        }
                    }
                }
                Word::Link(words, press) => kids.push(
                    small(p, words)
                        .line_px(line)
                        .nowrap()
                        .ink(p.accent)
                        .role(WidgetType::Link)
                        .on(Act::Press(press)),
                ),
            }
        }
        flex().wrap().kids(kids)
    }

    fn block<'a>(&mut self, block: Block<'a, K>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        let Block {
            title,
            large,
            pick,
            lines,
            form,
            reveal,
        } = block;
        let kids = self.lines(lines);
        let around = if self.narrow { (12., 12.) } else { (15., 16.) };
        let body = if form {
            col()
                .align(AlignItems::STRETCH)
                .gap(if self.narrow { 13. } else { 17. })
        } else {
            crate::view::block()
        };
        let body = body
            .fill(p.list)
            .border(1., p.line)
            .radius(12.)
            .pad(around)
            .kids(kids);
        if title.is_empty() {
            return body.when(reveal, |el| el.reveal(Some(egui::Align::TOP)));
        }
        let head = if large {
            row()
                .mb(8.)
                .min_h(if pick.is_some() { 33. } else { 0. })
                .kid(h3(p, title).grow())
                .maybe(pick.map(|pick| self.pick(pick, false)))
        } else {
            h3(p, title).px(14.).mb(8.)
        };
        crate::view::block()
            .kids([head, body])
            .when(reveal, |el| el.reveal(Some(egui::Align::TOP)))
    }

    fn lines<'a>(&mut self, lines: Vec<Line<'a, K>>) -> Vec<El<'a, Act<K>>>
    where
        K: 'a,
    {
        let last = lines.len().saturating_sub(1);
        let lines = lines.into_iter().enumerate();
        lines
            .map(|(at, line)| self.line(line, at == 0, at == last))
            .collect()
    }

    fn line<'a>(&mut self, line: Line<'a, K>, first: bool, last: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        match line {
            Line::Row(row) => self.row(row, first, last),
            Line::Looks(looks) => self.looks(looks),
            Line::Screen(screen) => terminal(screen),
            Line::More(more) => self.more(more, first, last),
            Line::Review(lines) => {
                let before = std::mem::replace(&mut self.review, true);
                let kids = self.lines(lines);
                self.review = before;
                col()
                    .align(AlignItems::STRETCH)
                    .gap(if self.narrow { 13. } else { 17. })
                    .fill(p.tint)
                    .border(1., p.accent_line)
                    .radius(13.)
                    .pad(16.)
                    .kids(kids)
            }
            Line::Title(title) => h3(p, title).m((8., 0.)),
            Line::Strong(title) => strong(p, title).px(13.5).line(1.56),
            Line::Text(words) => about(p, words).mb(8.),
            Line::Small(words) if self.review => small(p, words).weight(530).ink(p.accent).mb(4.),
            Line::Small(words) => small(p, words),
            Line::Problem(words) => problem(p, words),
            Line::Warning(words) => text(words)
                .px(13.5)
                .line(1.55)
                .pad(12.)
                .m((6., 0., 8.))
                .radius(9.)
                .fill(p.warn_bg)
                .ink(p.muted),
            Line::Field(field) => self.field(field),
            Line::Pair(fields) => {
                let narrow = self.narrow;
                let fields: Vec<_> = fields
                    .into_iter()
                    .map(|field| self.field(field).when(!narrow, El::grow))
                    .collect();
                let el = if narrow {
                    col().align(AlignItems::STRETCH)
                } else {
                    row()
                };
                el.gap(10.).kids(fields)
            }
            Line::Entries(rows) => {
                let rows = rows.into_iter().map(Line::Row).collect();
                let rows = self.lines(rows);
                let rows: Vec<_> = rows.into_iter().map(El::no_shrink).collect();
                col()
                    .align(AlignItems::STRETCH)
                    .max_h(198.)
                    .mt(2.)
                    .scroll()
                    .kids(rows)
            }
            Line::Buttons(buttons) => {
                let kids: Vec<_> = buttons
                    .into_iter()
                    .map(|button| self.button(button, false))
                    .collect();
                row().wrap().kids(kids)
            }
            Line::Button(button) => self.button(button, false),
            Line::Account {
                name,
                address,
                button,
            } => row()
                .mb(14.)
                .kid(
                    block()
                        .grow()
                        .kid(strong(p, name).px(13.5).line_px(22.05))
                        .kid_if(!address.is_empty(), || small(p, address)),
                )
                .maybe(button.map(|button| self.button(button, false))),
            Line::Agent {
                mark,
                title,
                note,
                press: agent,
            } => press(p)
                .wide()
                .gap(10.)
                .pad((11., 8.))
                .m((4., 0.))
                .kids([
                    tool_mark(p, mark, 18.),
                    block()
                        .grow()
                        .text_align(egui::Align::Min)
                        .kids([strong(p, title).px(13.5).line(1.3), small(p, note).mt(4.)]),
                    icon(Symbol::Right, 14.),
                ])
                .on(Act::Press(agent)),
            Line::Tool(tool) => self.tool(tool),
            Line::List(choices) => choose(p, choices),
            Line::Own(own) => own,
        }
    }

    /// `.setting-row`.
    fn row<'a>(&mut self, line: Row<'a, K>, first: bool, last: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let (p, narrow) = (self.p, self.narrow);
        let Row {
            mark,
            title,
            note,
            trouble,
            ends,
        } = line;
        let mark = mark.map(|mark| match mark {
            Mark::Symbol(symbol) => icon(symbol, 19.),
            Mark::Agent(mark) => tool_mark(p, mark, 18.),
            Mark::Face(letters, tone) => avatar(letters, tone, 36.),
            Mark::Geni => orb(27.),
            Mark::Orb => orb(26.),
        });
        let words = block()
            .grow()
            .when(narrow, |el| el.min_w(65.))
            .kid(
                strong(p, title)
                    .px(if narrow { 12.5 } else { 13.5 })
                    .line_px(21.06),
            )
            .kid_if(!note.is_empty(), || {
                small(p, note)
                    .line(1.55)
                    .mt(3.)
                    .max_w(NOTE)
                    .when(trouble, |el| el.ink(p.warn))
            });
        let ends: Vec<_> = ends.into_iter().map(|end| self.end(end, true)).collect();
        let (top, bottom) = (if first { 0. } else { 12. }, if last { 0. } else { 12. });
        flex()
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .gap(if narrow { 5. } else { 9. })
            .when(narrow, El::wrap)
            .min_h(37.)
            .pad((top, 0., bottom, 0.))
            .px(13.5)
            .when(!first, |el| el.border_t(1., p.line))
            .maybe(mark)
            .kid(words)
            .kids(ends)
    }

    /// What stands at the end of a row. `tight` is right in the row, where
    /// buttons are smaller than elsewhere.
    fn end<'a>(&mut self, end: End<'a, K>, tight: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        match end {
            End::Switch { label, on, set } => match set {
                Some(set) => toggle(p, on, label).on(Act::Press(set)),
                None => locked_toggle(p, on, label),
            },
            End::Pick(pick) => self.pick(pick, true),
            End::Menu(menu) => self.menu(menu, tight),
            End::Button(button) => self.button(button, tight),
            End::Group(ends) => {
                let kids: Vec<_> = ends.into_iter().map(|end| self.end(end, false)).collect();
                row().kids(kids)
            }
            End::Strong(words) => strong(p, words)
                .px(if self.narrow { 12.5 } else { 13.5 })
                .line(1.56)
                .nowrap(),
            End::Small(words) => small(p, words).line(1.55).mt(3.),
            End::Keys(keys) => kbd(p, keys).no_shrink(),
            End::Symbol(symbol) => icon(symbol, 17.),
            End::Field(field) => {
                let focused = self.focused == Some(field.id);
                self.typed(field, 12.5, |el| {
                    let edge = if focused { p.accent } else { p.line };
                    el.w(136.).h(33.).pad((5., 9.)).border(1., edge).radius(8.)
                })
            }
        }
    }

    fn button<'a>(&self, button: Button<K>, tight: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        let Button {
            look,
            symbol,
            words,
            label,
            press: action,
            tip,
        } = button;
        let bare = words.is_empty();
        let el = match symbol {
            Some(symbol) if bare => {
                btn_icon(p, look, symbol, 16., label.clone().unwrap_or_default())
            }
            Some(symbol) => btn_with(p, look, symbol, words),
            None => btn(p, look, words),
        };
        let el = el
            .when(tight, |el| el.px(12.5).min_h(30.).pad((4., 6.)))
            .when(tight && bare, |el| el.w(29.));
        let el = match label {
            Some(label) => el.label(label),
            None => el,
        };
        let el = if tip.is_empty() { el } else { el.tip(tip) };
        match action {
            Some(action) => el.on(Act::Press(action)),
            None => el.disabled(true),
        }
    }

    /// A `select`: a box with what is chosen, as wide as its longest option.
    fn pick<'a>(&mut self, pick: Pick<K>, limited: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        let value = pick.value().to_owned();
        let label = format!("{}: {value}", pick.label);
        let kind = Type {
            size: 12.5,
            ..Type::default()
        };
        let options = pick.options.iter().map(|(words, _)| words);
        let widest = options
            .chain([&value])
            .map(|words| width_of(&self.ctx, kind, words))
            .fold(0., f32::max);
        let enabled = pick.enabled && !pick.options.is_empty();
        let menu = Menu {
            label: pick.label,
            chosen: pick.chosen,
            options: pick.options,
            danger: pick.danger,
        };
        let key = menu.key();
        if enabled {
            self.menus.push(menu);
        }
        let most = if self.narrow { 0.53 } else { 0.48 };
        // A browser gives these words a line of whole pixels.
        let (up, down) = fonts::reach(&kind.font());
        let line = (up * kind.size).round() + (down * kind.size).round();
        flex()
            .align(AlignItems::CENTER)
            .w(widest.ceil() + 40.)
            .h(33.)
            .pad((5., 25., 5., 13.))
            .border(1., p.line)
            .radius(8.)
            .fill(p.field)
            .ink(p.body)
            .font(kind.size, 440)
            .line_px(line)
            .when(limited, |el| el.max_w_part(most))
            .kid(text(value).ellipsis())
            .kid(select_arrow().at(Some(13.), Some(4.), None, None))
            .label(label)
            .like_select()
            .sense(Sense::click())
            .id(key)
            .disabled(!enabled)
    }

    /// A button that opens a list of actions.
    fn menu<'a>(&mut self, pick: Pick<K>, tight: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let enabled = pick.enabled && !pick.options.is_empty();
        let button = Button::new(Look::Text, pick.hint, None).label(pick.label.clone());
        let menu = Menu {
            label: pick.label,
            chosen: None,
            options: pick.options,
            danger: pick.danger,
        };
        let el = self.button(button, tight).id(menu.key());
        if !enabled {
            return el;
        }
        self.menus.push(menu);
        el.disabled(false).opacity(1.).sense(Sense::click())
    }

    /// `label.field`: a title over the box that someone types into.
    fn field<'a>(&mut self, mut field: Field<'a, K>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let (p, narrow) = (self.p, self.narrow);
        let focused = self.focused == Some(field.id);
        let title = text(field.title.clone()).font(13., 580).line(1.56).mb(7.);
        let lines = field.lines;
        let size = if narrow && !lines { 13. } else { 14. };
        let message = field
            .suggestions
            .as_mut()
            .filter(|_| field.enabled && !field.secret)
            .and_then(|list| list.inline_message());
        let input = self.typed(field, size, |el| {
            let edge = if focused { p.accent } else { p.border };
            let height = if lines { 66. } else { size * 1.48 + 22. };
            el.h(height)
                .pad((10., if narrow && !lines { 7. } else { 12. }))
                .border(1., edge)
                .radius(9.)
        });
        col()
            .align(AlignItems::STRETCH)
            .kids([title, input])
            .maybe(message.map(|words| small(p, words).mt(6.)))
    }

    /// The box of a text field, which `shape` gives its size, with what
    /// someone types in it.
    fn typed<'a>(
        &mut self,
        field: Field<'a, K>,
        size: f32,
        shape: impl FnOnce(El<'a, Act<K>>) -> El<'a, Act<K>>,
    ) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        let suggestions = field.suggestions.filter(|_| field.enabled && !field.secret);
        let arrow = suggestions
            .as_ref()
            .filter(|list| list.has_menu())
            .map(|list| {
                press(p)
                    .w(32.)
                    .ink(p.muted)
                    .kid(icon(Symbol::Chevron, 16.))
                    .label(&list.label)
                    .like_select()
                    .sense(Sense::click())
                    .id(field.id.with("arrow"))
            });
        self.fields.push(Typed {
            id: field.id,
            suggestions,
            enter: field.enter,
            leave: field.leave,
            start: field.start,
        });
        let el = flex()
            .align(AlignItems::STRETCH)
            .fill(p.field)
            .no_shrink()
            .id(field.id)
            .sense(Sense::click() - Sense::FOCUSABLE);
        let typing = Entry {
            id: field.id,
            name: field.title,
            hint: field.hint,
            text: field.text,
            size,
            ink: p.body,
            lines: field.lines,
            secret: field.secret,
            limit: field.limit,
        };
        shape(el)
            .kid(entry(p, typing))
            .maybe(arrow)
            .disabled(!field.enabled)
    }

    /// `details` with its `summary`.
    fn more<'a>(&mut self, more: More<'a, K>, first: bool, last: bool) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        let open = more.open != self.turned.contains(&more.key);
        let summary = row()
            .gap(0.)
            .role(WidgetType::CollapsingHeader)
            .selected(open)
            .label(more.title.clone())
            .on(Act::Turn(more.key))
            .kids([marker(open, 13., 1.56), text(more.title)])
            .px(13.)
            .line(1.56);
        let mut rows = more.lines;
        if !open {
            rows.clear();
        }
        // What follows the rows is a form of its own.
        let end = rows.iter().position(|line| !matches!(line, Line::Row(_)));
        let form = rows.split_off(end.unwrap_or(rows.len()));
        let ends = form.is_empty();
        let gap = match (more.close, self.narrow) {
            (true, _) => 10.,
            (false, true) => 13.,
            (false, false) => 17.,
        };
        let mut lines = self.lines_after(rows, ends);
        if more.tools {
            lines.extend(form.into_iter().map(|line| self.line(line, false, false)));
            return block()
                .kid(summary.pad(8.).ink(p.muted).hover(|skin| {
                    skin.ink(p.accent);
                }))
                .kids(lines);
        }
        let around = |ends: bool| if ends { 0. } else { 12. };
        block()
            .when(!first, |el| el.border_t(1., p.line))
            .pad((around(first), 0., around(last), 0.))
            .kid(
                summary
                    .weight(530)
                    .ink(p.accent)
                    .when(open, |el| el.mb(12.)),
            )
            .kids(lines)
            .kid_if(!ends, || {
                let lines = self.lines(form);
                col().align(AlignItems::STRETCH).gap(gap).kids(lines)
            })
    }

    /// Rows that stand below something else.
    fn lines_after<'a>(&mut self, lines: Vec<Line<'a, K>>, ends: bool) -> Vec<El<'a, Act<K>>>
    where
        K: 'a,
    {
        let last = lines.len().saturating_sub(1);
        let lines = lines.into_iter().enumerate();
        lines
            .map(|(at, line)| self.line(line, false, ends && at == last))
            .collect()
    }

    /// `.route-row`.
    fn tool<'a>(&self, tool: Tool<K>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let p = self.p;
        press(p)
            .wide()
            .gap(if self.slim { 8. } else { 12. })
            .min_h(61.)
            .pad((10., 2.))
            .border_t(1., p.line)
            .radius(0.)
            .kids([
                icon(tool.symbol, 17.),
                block().grow().text_align(egui::Align::Min).kids([
                    strong(p, tool.title).px(13.5).line(1.3),
                    small(p, tool.note).when(tool.trouble, |el| el.ink(p.warn)),
                ]),
                icon(Symbol::Right, 15.),
            ])
            .label(tool.label)
            .on(Act::Press(tool.press))
    }

    /// `.seg.fill`.
    fn seg<'a>(&self, seg: Seg<K>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let (p, narrow) = (self.p, self.narrow);
        let chosen = seg.chosen;
        let options = seg.options.into_iter().enumerate();
        let options = options.map(|(at, (words, symbol, set))| {
            let on = at == chosen;
            press(p)
                .grow()
                .pad((6., if narrow { 5. } else { 12. }))
                .ink(p.muted)
                .px(if narrow { 12. } else { 12.5 })
                .min_h(29.)
                .nowrap()
                .maybe(symbol.map(|symbol| icon(symbol, 16.)))
                .kid(text(words.clone()).ellipsis())
                .when(on, |el| {
                    el.fill(p.strong)
                        .ink(p.ink)
                        .shadow(0., 1., 3., 0., veil(Color32::BLACK, 0x11))
                        .inset(0., 0., 1., veil(Color32::WHITE, 0x05))
                })
                .label(words)
                .selected(on)
                .on(Act::Press(set))
        });
        flex()
            .align(AlignItems::STRETCH)
            .gap(2.)
            .pad(3.)
            .radius(10.)
            .fill(p.field)
            .border(1., p.line)
            .kids(options)
    }

    /// `.device-select`.
    fn tiles<'a>(&self, tiles: Vec<Tile<K>>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let (p, narrow) = (self.p, self.narrow);
        let tiles = tiles.into_iter().map(|tile| {
            let ink = if tile.chosen { p.accent } else { p.body };
            press(p)
                .wide()
                .css(|css| css.flex_direction = taffy::prelude::FlexDirection::Column)
                .gap(6.)
                .pad((13., if narrow { 2. } else { 6. }))
                .border(1., if tile.chosen { p.accent } else { p.border })
                .radius(11.)
                .ink(ink)
                .px(if narrow { 12. } else { 13. })
                .when(tile.chosen, |el| {
                    el.fill(p.tint).hover(|skin| {
                        skin.fill(p.tint).ink(p.accent);
                    })
                })
                .kids([
                    icon(tile.symbol, 19.),
                    strong(p, tile.name.clone())
                        .line(1.3)
                        .text_align(egui::Align::Center),
                    row().gap(5.).kids([
                        dot(if tile.online { p.ok } else { p.faint }),
                        small(p, tile.state.clone()).px(11.),
                    ]),
                ])
                .label(format!("{} {}", tile.name, tile.state))
                .selected(tile.chosen)
                .on(Act::Press(tile.press))
        });
        // As many columns as have 120 each, and they fill the line. On a
        // phone three always share it.
        let (count, least, gap) = match narrow {
            true => (RepetitionCount::Count(3), 0., 4.),
            false => (RepetitionCount::AutoFit, 120., 8.),
        };
        let columns = repeat(count, vec![minmax(length(least), fr(1.))]);
        grid([])
            .css(|css| css.grid_template_columns = vec![columns])
            .gap(gap)
            .kids(tiles)
    }

    /// `.looks`.
    fn looks<'a>(&self, looks: Vec<AppLook<K>>) -> El<'a, Act<K>>
    where
        K: 'a,
    {
        let (p, narrow) = (self.p, self.narrow);
        let looks = looks.into_iter().map(|look| {
            let chosen = look.chosen;
            let violet = p.violet;
            let edge = p.border;
            let ring = block()
                .at(Some(-4.), Some(-4.), Some(-4.), Some(-4.))
                .radius(11.)
                .border(2., if chosen { violet } else { Color32::TRANSPARENT })
                .lit(move |skin| {
                    skin.edge(violet);
                });
            let kind = look.kind;
            let picture = widget(move |ui| paint(ui.painter(), ui.max_rect(), kind, edge))
                .wide()
                .h(if narrow { 51. } else { 72. });
            let symbol = match kind {
                Appearance::Light => Symbol::Sun,
                Appearance::Dark => Symbol::Moon,
                Appearance::System => Symbol::Monitor,
            };
            press(p)
                .wide()
                .css(|css| css.flex_direction = taffy::prelude::FlexDirection::Column)
                .gap(8.)
                .radius(8.)
                .font(if narrow { 12. } else { 12.5 }, 510)
                .ink(if chosen { p.accent } else { p.muted })
                .group()
                .hover(move |skin| {
                    skin.ink(if chosen { p.accent } else { p.ink });
                })
                .kid(block().wide().kids([picture, ring]))
                .kid(
                    row()
                        .when(narrow, |el| el.gap(4.))
                        .kid_if(!narrow, || icon(symbol, 15.))
                        .kid(text(kind.name()))
                        .kid_if(chosen, || icon(Symbol::CheckCircle, 14.)),
                )
                .label(kind.name())
                .selected(chosen)
                .on(Act::Press(look.press))
        });
        let column = || minmax(length(0.), fr(1.));
        grid([column(), column(), column()])
            .gap(if narrow { 7. } else { 10. })
            .kids(looks)
    }
}

/// `.settings-rows p`.
fn about<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    para(words).px(13.5).ink(p.muted).mt(6.)
}

fn problem<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    small(p, words).ink(p.bad)
}

/// `.type-preview`.
fn terminal<'a, A>(screen: Screen) -> El<'a, A> {
    block()
        .fill(screen.fill)
        .ink(screen.ink)
        .face(Face::Mono)
        .px(screen.size)
        .line(1.56)
        .radius(9.)
        .pad(13.)
        .mb(13.)
        .kids([
            rich([
                span(screen.prompt).ink(screen.mark),
                span(format!(" {}", screen.command)),
            ]),
            text(screen.answer),
        ])
}

/// Things to choose from, one below the other.
fn choose<'a, K: 'a>(p: &'static Palette, choices: Vec<Choice<K>>) -> El<'a, Act<K>> {
    let rows = choices.into_iter().enumerate().map(|(at, choice)| {
        let Choice {
            title,
            note,
            on,
            label,
            press: chosen,
        } = choice;
        let el = press(p)
            .wide()
            .no_shrink()
            .gap(10.)
            .min_h(38.)
            .pad((8., 12.))
            .when(at > 0, |el| el.border_t(1., p.line))
            .kid(
                block()
                    .grow()
                    .text_align(egui::Align::Min)
                    .kid(strong(p, title.clone()).px(12.5).line(1.45))
                    .kid_if(!note.is_empty(), || small(p, note.clone()).mt(2.)),
            )
            .kid_if(on, || icon(Symbol::Check, 15.).ink(p.accent))
            .selected(on)
            .describe(note)
            .label(label.unwrap_or(title));
        match chosen {
            Some(chosen) => el.on(Act::Press(chosen)),
            None => el.disabled(true),
        }
    });
    col()
        .align(AlignItems::STRETCH)
        .max_h(300.)
        .border(1., p.line)
        .radius(9.)
        .fill(p.field)
        .scroll()
        .kids(rows)
}

/// A small window in the colors of a look.
fn paint(painter: &egui::Painter, area: Rect, kind: Appearance, edge: Color32) {
    let ppp = painter.pixels_per_point();
    let snap = |at: f32| (at * ppp).round() / ppp;
    let rect = Rect::from_min_max(
        pos2(snap(area.left()), snap(area.top())),
        pos2(snap(area.right()), snap(area.bottom())),
    );
    let color = |hex: u32| {
        let [_, r, g, b] = hex.to_be_bytes();
        Color32::from_rgb(r, g, b)
    };
    let (left, right) = match kind {
        Appearance::Dark => (color(0x11151d), color(0x242937)),
        Appearance::Light | Appearance::System => (color(0xe7eaf4), Color32::WHITE),
    };
    let inner = rect.shrink(1. / ppp);
    let split = snap(inner.left() + 0.3 * inner.width());
    let side = egui::CornerRadius {
        nw: 6,
        sw: 6,
        ne: 0,
        se: 0,
    };
    let rest = egui::CornerRadius {
        nw: 0,
        sw: 0,
        ne: 6,
        se: 6,
    };
    painter.rect_filled(
        Rect::from_x_y_ranges(split..=inner.right(), inner.y_range()),
        rest,
        right,
    );
    painter.rect_filled(
        Rect::from_x_y_ranges(inner.left()..=split, inner.y_range()),
        side,
        left,
    );
    if kind == Appearance::System {
        let night = half(inner, 6., 125., 0.52);
        painter.add(Shape::convex_polygon(night, color(0x252a39), Stroke::NONE));
    }
    let bar = |x: f32, width: f32, y: f32, height: f32, color: Color32| {
        let place = Rect::from_min_size(
            inner.min + vec2(x * inner.width(), y),
            vec2(width * inner.width(), height * inner.height()),
        );
        let place = Rect::from_min_max(
            pos2(snap(place.left()), snap(place.top())),
            pos2(snap(place.right()), snap(place.bottom())),
        );
        painter.rect_filled(place, 3, color);
    };
    let grey = color(0x818ca5);
    let (first, second) = (0.18 * inner.height(), 0.42 * inner.height());
    bar(0.06, 0.17, first, 0.09, color(0x747efa));
    bar(0.39, 0.48, first, 0.11, veil(grey, 0x77));
    bar(0.39, 0.34, second, 0.07, veil(grey, 0x44));
    bar(0.39, 0.34, second + 10., 0.07, veil(grey, 0x44));
    let line = Stroke::new(1. / ppp, edge);
    painter.rect_stroke(rect, 7, line, egui::StrokeKind::Inside);
}

/// The part of a round box that lies behind `part` of the way through it, in
/// the direction that `degrees` has in a CSS gradient.
fn half(rect: Rect, radius: f32, degrees: f32, part: f32) -> Vec<Pos2> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let way = vec2(sin, -cos);
    let long = (rect.width() * way.x).abs() + (rect.height() * way.y).abs();
    let edge = rect.center() + way * long * (part - 0.5);
    let inside = |at: Pos2| (at - edge).dot(way);
    let mut outline = Vec::new();
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -90_f32),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.),
        (pos2(rect.left() + radius, rect.bottom() - radius), 90.),
        (pos2(rect.left() + radius, rect.top() + radius), 180.),
    ];
    for (center, start) in corners {
        for step in 0..=6 {
            let angle = (start + 15. * step as f32).to_radians();
            outline.push(center + radius * vec2(angle.cos(), angle.sin()));
        }
    }
    let mut kept = Vec::new();
    for (at, &here) in outline.iter().enumerate() {
        let next = outline[(at + 1) % outline.len()];
        let (this, that) = (inside(here), inside(next));
        if this >= 0. {
            kept.push(here);
        }
        if (this >= 0.) != (that >= 0.) {
            kept.push(here + (next - here) * (this / (this - that)));
        }
    }
    kept
}
