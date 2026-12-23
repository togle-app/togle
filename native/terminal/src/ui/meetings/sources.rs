//! The picker for what Geni may read for one meeting. The left side finds agents and Inbox findings, the right side shows
//! the summaries that Geni gets. A source is saved together with the summary that the person saw.
use super::parts::{Sign, Tint, at, ring, shade};
use crate::{
    theme::{display, palette, semibold},
    ui::{
        Density, Dialog, Icon, ToolbarIcon,
        glyph::Glyph,
        lines::{Passage, format},
        page::{ButtonStyle, Compact, Face, button},
    },
};
use egui::{
    Align, Context, FontId, Id, Key, Layout, Modifiers, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use std::collections::BTreeMap;
use togle_session::{
    MeetingSourceId, Provider,
    planner::sources::{
        MOST_AGENTS, ReviewedSource, SourceChoice, SourceKind, SourceList, filter, limit,
    },
};

/// What a person picks before the brief is written again.
#[derive(Clone, Debug)]
pub struct SourcePicker {
    meeting: u64,
    /// The meeting as it was when its sources came in.
    version: Option<u64>,
    keys: Vec<MeetingSourceId>,
    /// What each source said when the person first saw it.
    seen: BTreeMap<MeetingSourceId, String>,
    query: String,
    kind: Option<SourceKind>,
    /// In a narrow window: the selection instead of the list.
    review: bool,
    opened: bool,
    /// The option that gets the focus with the next frame.
    focus: Option<usize>,
}

/// What the picker shows around the choices.
#[derive(Clone, Copy)]
pub struct SourceWorld<'a> {
    /// Nothing while the computer still looks.
    pub list: Option<&'a SourceList>,
    pub title: &'a str,
    /// The calendar of the meeting.
    pub calendar: &'a str,
    pub tint: Tint,
    /// The meeting has a brief already.
    pub brief: bool,
    /// The person decides about agent accounts under Calendars.
    pub guarded: bool,
    pub working: bool,
    pub problem: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceEvent {
    Close,
    Save {
        version: u64,
        sources: Vec<ReviewedSource>,
    },
}

const NARROW: f32 = 650.;

impl SourcePicker {
    pub fn new(meeting: u64) -> Self {
        Self {
            meeting,
            version: None,
            keys: Vec::new(),
            seen: BTreeMap::new(),
            query: String::new(),
            kind: None,
            review: false,
            opened: false,
            focus: None,
        }
    }

    /// Opens with the sources of one service, because the person asked for them.
    pub fn with_kind(mut self, kind: Option<SourceKind>) -> Self {
        self.kind = kind;
        self
    }

    pub fn meeting(&self) -> u64 {
        self.meeting
    }

    /// Takes over what the meeting uses now, once.
    fn settle(&mut self, list: &SourceList) {
        if self.version.is_none() {
            self.version = Some(list.version);
            self.keys = list.selected.clone();
        }
        for choice in &list.choices {
            let version = || choice.version.clone();
            self.seen.entry(choice.id.clone()).or_insert_with(version);
        }
    }

    fn stale(&self, list: &SourceList) -> bool {
        self.version.is_some_and(|version| version != list.version)
            || self.chosen(list).any(|choice| {
                let seen = self.seen.get(&choice.id);
                seen.is_some_and(|seen| *seen != choice.version)
            })
    }

    fn chosen<'a>(&'a self, list: &'a SourceList) -> impl Iterator<Item = &'a SourceChoice> {
        self.keys.iter().filter_map(|key| choice(list, key))
    }

    /// The first thing that stops the selection, in the order that helps the person most.
    fn problem<'a>(&self, world: &SourceWorld<'a>) -> Option<&'a str> {
        let list = world.list?;
        if self.stale(list) && !world.working {
            return Some(
                "The meeting or an agent changed. Reopen sources to review the current summaries.",
            );
        }
        if self.chosen(list).count() != self.keys.len() {
            return Some("Remove unavailable sources before continuing.");
        }
        limit(self.chosen(list).map(|choice| choice.kind)).or(world.problem)
    }

    fn toggle(&mut self, key: MeetingSourceId) {
        match self.keys.iter().position(|chosen| *chosen == key) {
            Some(index) => {
                self.keys.remove(index);
            }
            None => self.keys.push(key),
        }
    }

    /// Whether one more source of this kind still fits.
    fn fits(&self, list: &SourceList, more: &[&SourceChoice]) -> bool {
        let kinds = self.chosen(list).map(|choice| choice.kind);
        limit(kinds.chain(more.iter().map(|choice| choice.kind))).is_none()
    }

    fn save(&self, world: &SourceWorld<'_>) -> Option<SourceEvent> {
        let list = world.list?;
        if world.working || (self.problem(world).is_some() && self.problem(world) != world.problem)
        {
            return None;
        }
        let sources = self.chosen(list).map(|choice| ReviewedSource {
            id: choice.id.clone(),
            version: choice.version.clone(),
        });
        Some(SourceEvent::Save {
            version: self.version?,
            sources: sources.collect(),
        })
    }

    /// Draws the dialog.
    pub fn show(&mut self, ctx: &Context, world: &SourceWorld<'_>) -> Option<SourceEvent> {
        if let Some(list) = world.list {
            self.settle(list);
        }
        let id = Id::new("meeting-sources");
        let size = vec2(770., 593.);
        let dialog = Dialog::new(id, Density::Desktop).panel(size);
        let shown = dialog.show(ctx, |ui| self.contents(ui, world));
        self.opened = true;
        if shown.inner.is_none() && shown.should_close() {
            // Escape clears the search first.
            if self.query.is_empty() {
                return Some(SourceEvent::Close);
            }
            self.query.clear();
        }
        shown.inner
    }

    fn contents(&mut self, ui: &mut Ui, world: &SourceWorld<'_>) -> Option<SourceEvent> {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let page = ui.max_rect();
        let narrow = page.width() < NARROW - 40.;
        let mut event = self.heading(ui, world, narrow);
        let top = ui.cursor().top();
        let foot = Rect::from_min_max(pos2(page.left(), page.bottom() - 62.), page.max);
        let mut bottom = foot.top();
        let enough = world
            .list
            .is_some_and(|list| self.count(list, SourceKind::Coding) >= MOST_AGENTS);
        let (message, alert) = match self.problem(world) {
            Some(problem) => (Some(problem), true),
            None => {
                let full =
                    "Limit of 12 coding sessions reached. Other sources are still available.";
                (enough.then_some(full), false)
            }
        };
        if let Some(message) = message {
            bottom -= bar(ui, pos2(page.left(), bottom), message, alert);
        }
        let middle = Rect::from_min_max(pos2(page.left(), top), pos2(page.right(), bottom));
        let split = match narrow {
            true => page.right(),
            false => (page.right() - page.width() * 0.46).round(),
        };
        let shares = middle.split_left_right_at_x(split);
        if !narrow || !self.review {
            self.browse(ui, shares.0, world);
        }
        if !narrow || self.review {
            self.selected(ui, if narrow { middle } else { shares.1 }, world, narrow);
        }
        event = event.or(self.foot(ui, foot, world));
        event
    }

    fn count(&self, list: &SourceList, kind: SourceKind) -> usize {
        self.chosen(list)
            .filter(|choice| choice.kind == kind)
            .count()
    }

    fn heading(
        &mut self,
        ui: &mut Ui,
        world: &SourceWorld<'_>,
        narrow: bool,
    ) -> Option<SourceEvent> {
        let colors = palette(ui.visuals());
        let page = ui.max_rect();
        let row = Rect::from_min_size(page.min, vec2(page.width(), 61.));
        let mut event = None;
        let side = ToolbarIcon::side(Density::Desktop);
        let close = Rect::from_center_size(
            pos2(row.right() - 19. - side / 2., row.center().y),
            vec2(side, side),
        );
        let pressed = at(ui, close, |ui| {
            ToolbarIcon::Close.show(ui, Density::Desktop, false, "Close dialog")
        });
        if pressed.clicked() {
            event = Some(SourceEvent::Close);
        }
        let mut right = close.left() - 10.;
        if narrow {
            let words = if self.review {
                "Browse".to_owned()
            } else {
                format!("Selected ({})", self.keys.len())
            };
            let face = Face::compact(ui, &words, Compact::Option);
            let place = Rect::from_min_size(
                pos2(right - face.size.x, row.center().y - face.size.y / 2.),
                face.size,
            );
            if face
                .place(ui, ui.id().with("switch"), place, true)
                .clicked()
            {
                self.review = !self.review;
            }
            right = place.left() - 10.;
        }
        let left = row.left() + if narrow { 15. } else { 22. };
        let title = Passage::new(
            ui,
            "Meeting sources",
            display(17.),
            colors.ink,
            21.3,
            right - left,
        );
        let end = left + title.width() + 12.;
        let id = ui.id().with("sources-title");
        title.show(ui, pos2(left, row.center().y - 10.65), id);
        if !narrow {
            world.tint.dot(ui, pos2(end + 4., row.center().y), 8.);
            let text = format!("{} · {}", world.calendar, world.title);
            let font = FontId::proportional(12.);
            let room = right - end - 14.;
            let words = Passage::clamped(ui, text, font, colors.muted, 17., room, 1);
            let place = pos2(end + 14., row.center().y - 8.5);
            words.show(ui, place, id.with("meeting"));
        }
        let line = Stroke::new(1_f32, colors.line);
        ui.painter().hline(row.x_range(), row.bottom() - 0.5, line);
        ui.advance_cursor_after_rect(row);
        event
    }

    fn browse(&mut self, ui: &mut Ui, place: Rect, world: &SourceWorld<'_>) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place).id_salt("browse"));
        let ui = &mut ui;
        let search = Id::new("source-search");
        let focused = ui.memory(|memory| memory.has_focus(search));
        // The text field would take the arrows for itself.
        let pressed = |ui: &Ui, key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let down = focused && pressed(ui, Key::ArrowDown);
        let up = focused && pressed(ui, Key::ArrowUp);
        let enter = focused && !self.query.trim().is_empty() && pressed(ui, Key::Enter);
        ui.add_space(16.);
        let field = Rect::from_min_size(
            pos2(place.left() + 18., ui.cursor().top()),
            vec2(place.width() - 36., 38.),
        );
        self.search(ui, field, search);
        ui.advance_cursor_after_rect(field);
        ui.add_space(9.);
        let Some(list) = world.list else {
            super::parts::quiet(ui, "Loading sources…");
            return;
        };
        self.tabs(ui, place, list);
        let rows = filter(&list.choices, self.kind, &self.query, world.title);
        let typed = !self.query.trim().is_empty();
        let grouped = self.kind.is_none() && !typed;
        let (near, others): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|row| grouped && row.suggested(world.title));
        let title = match self.kind {
            _ if typed => "Search results".to_owned(),
            Some(kind) => format!("{} agents", kind.label()),
            None if near.is_empty() => "Available sources".to_owned(),
            None => "More sources".to_owned(),
        };
        let count = near.len() + others.len();
        if enter && count == 1 {
            let only = near.first().or(others.first()).copied();
            if let Some(only) = only
                && (self.keys.contains(&only.id) || self.fits(list, &[only]))
            {
                self.toggle(only.id.clone());
            }
        } else if (enter || down) && count > 0 {
            self.focus = Some(0);
        } else if up && count > 0 {
            self.focus = Some(count - 1);
        }
        let shown = (self.kind, self.query.clone());
        let key = ui.id().with("shown");
        let before = ui.data(|data| data.get_temp::<(Option<SourceKind>, String)>(key));
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if before.is_some_and(|before| before != shown) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        ui.data_mut(|data| data.insert_temp(key, shown));
        let mut options = Vec::new();
        scroll.show(ui, |ui| {
            ui.add_space(7.);
            let inside = ui.available_rect_before_wrap();
            let column = Rect::from_min_max(
                pos2(place.left() + 10., inside.top()),
                pos2(place.right() - 9., f32::INFINITY),
            );
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                self.group(ui, "Suggested", list, &near, true, &mut options);
                if !near.is_empty() && !others.is_empty() {
                    ui.add_space(9.);
                }
                self.group(ui, &title, list, &others, !grouped, &mut options);
                if count == 0 {
                    self.nothing(ui, list, world.guarded, search);
                }
            });
            ui.add_space(15.);
        });
        self.arrows(ui, search, &options);
    }

    /// The arrows walk through the options, and Up from the first one leads back to the search.
    fn arrows(&mut self, ui: &mut Ui, search: Id, options: &[Response]) {
        if let Some(index) = self.focus.take()
            && let Some(option) = options.get(index)
        {
            option.request_focus();
            option.scroll_to_me(None);
            return;
        }
        let Some(now) = options.iter().position(Response::has_focus) else {
            return;
        };
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let next = if pressed(Key::ArrowDown) {
            Some(now + 1)
        } else if pressed(Key::ArrowUp) {
            now.checked_sub(1).or(Some(usize::MAX))
        } else if pressed(Key::Slash) {
            Some(usize::MAX)
        } else {
            None
        };
        match next {
            Some(usize::MAX) => ui.memory_mut(|memory| memory.request_focus(search)),
            Some(index) => {
                if let Some(option) = options.get(index) {
                    option.request_focus();
                    option.scroll_to_me(None);
                }
            }
            None => (),
        }
    }

    fn search(&mut self, ui: &mut Ui, place: Rect, id: Id) {
        let colors = palette(ui.visuals());
        let focused = ui.memory(|memory| memory.has_focus(id));
        let edge = if focused { colors.accent } else { colors.line };
        let line = Stroke::new(1_f32, edge);
        if focused {
            let soft = Stroke::new(2_f32, colors.accent_soft);
            ui.painter()
                .rect_stroke(place, 9, soft, StrokeKind::Outside);
        }
        ui.painter().rect_stroke(place, 9, line, StrokeKind::Inside);
        let icon = pos2(place.left() + 18., place.center().y);
        Sign::Icon(Icon::Search).paint(ui, icon, 16., colors.muted);
        let clear = !self.query.is_empty();
        let right = place.right() - if clear { 38. } else { 10. };
        let inside = Rect::from_min_max(
            pos2(place.left() + 35., place.top() + 9.),
            pos2(right, place.bottom() - 9.),
        );
        let hint = "Search agents, projects or email";
        let editor = TextEdit::singleline(&mut self.query)
            .id(id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(FontId::proportional(13.))
            .hint_text(hint)
            .desired_width(inside.width());
        let response = ui.put(inside, editor);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label("Search sources");
        });
        if !self.opened {
            response.request_focus();
        }
        if clear {
            let corner =
                Rect::from_center_size(pos2(place.right() - 19., place.center().y), vec2(30., 30.));
            let pressed = at(ui, corner, |ui| {
                ToolbarIcon::Close.show(ui, Density::Desktop, false, "Clear search")
            });
            if pressed.clicked() {
                self.query.clear();
                response.request_focus();
            }
        }
    }

    fn tabs(&mut self, ui: &mut Ui, place: Rect, list: &SourceList) {
        let colors = palette(ui.visuals());
        let top = ui.cursor().top();
        let mut left = place.left() + 18.;
        let kinds = SourceKind::ALL
            .into_iter()
            .filter(|kind| list.choices.iter().any(|choice| choice.kind == *kind));
        let line = Stroke::new(1_f32, colors.line);
        let edge = top + 34.5;
        ui.painter().hline(left..=place.right() - 18., edge, line);
        for kind in std::iter::once(None).chain(kinds.map(Some)) {
            let label = kind.map_or("All", SourceKind::label);
            let chosen = self.kind == kind;
            let ink = if chosen { colors.accent } else { colors.muted };
            let font = if chosen {
                semibold(13.)
            } else {
                FontId::proportional(13.)
            };
            let words = Passage::new(ui, label, font, ink, 18.2, f32::INFINITY);
            let tab = Rect::from_min_size(pos2(left, top), vec2(words.width() + 4., 35.));
            let id = ui.id().with(("source-kind", label));
            let press = super::parts::choice(ui, tab, id, label, chosen);
            ring(ui, tab, 4, &press);
            let words = if press.hovered() && !chosen {
                words.tinted(colors.ink)
            } else {
                words
            };
            words.paint(ui, tab.min + vec2(2., 7.));
            if chosen {
                let mark = Stroke::new(2_f32, colors.accent);
                ui.painter().hline(tab.x_range(), edge - 0.5, mark);
            }
            if press.clicked() {
                self.kind = kind;
            }
            left = tab.right() + 16.;
        }
        let row = Rect::from_min_max(pos2(place.left(), top), pos2(place.right(), top + 35.));
        ui.advance_cursor_after_rect(row);
    }

    fn group(
        &mut self,
        ui: &mut Ui,
        title: &str,
        list: &SourceList,
        rows: &[&SourceChoice],
        bulk: bool,
        options: &mut Vec<Response>,
    ) {
        if rows.is_empty() {
            return;
        }
        let more: Vec<_> = rows
            .iter()
            .copied()
            .filter(|row| !self.keys.contains(&row.id))
            .collect();
        let all = bulk && !more.is_empty() && self.fits(list, &more);
        let name = format!("Add all from {title}");
        let action = all.then_some(("Add all", name.as_str()));
        if group_heading(ui, title, None, action, vec2(10., 0.)) {
            self.keys.extend(more.iter().map(|row| row.id.clone()));
        }
        for row in rows {
            let chosen = self.keys.contains(&row.id);
            let enabled = chosen || self.fits(list, &[row]);
            let response = option(ui, row, chosen, enabled);
            if response.clicked() {
                self.toggle(row.id.clone());
            }
            if enabled {
                options.push(response);
            }
        }
    }

    fn nothing(&mut self, ui: &mut Ui, list: &SourceList, guarded: bool, search: Id) {
        let empty = list.choices.is_empty();
        let title = if empty {
            "No available sources"
        } else {
            "No matching sources"
        };
        let text = match (empty, guarded) {
            (false, _) => None,
            (true, true) => Some("Review allowed agent profiles under Calendars."),
            (true, false) => Some("Open an agent or run an Inbox check first."),
        };
        blank(ui, None, title, text);
        if empty {
            return;
        }
        let face = Face::compact(ui, "Show all sources", Compact::Option);
        let left = ui.cursor().left() + (ui.available_width() - face.size.x) / 2.;
        let place = Rect::from_min_size(pos2(left, ui.cursor().top() - 14.), face.size);
        if face
            .place(ui, ui.id().with("show-all"), place, true)
            .clicked()
        {
            self.kind = None;
            self.query.clear();
            ui.memory_mut(|memory| memory.request_focus(search));
        }
    }

    fn selected(&mut self, ui: &mut Ui, place: Rect, world: &SourceWorld<'_>, narrow: bool) {
        let colors = palette(ui.visuals());
        if !narrow {
            let fill = colors.surface.lerp_to_gamma(colors.bg, 0.56);
            ui.painter().rect_filled(place, 0, fill);
            let line = Stroke::new(1_f32, colors.line);
            ui.painter()
                .vline(place.left() + 0.5, place.y_range(), line);
        }
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place).id_salt("selected"));
        let ui = &mut ui;
        ui.add_space(16.);
        let clear = (!self.keys.is_empty()).then_some(("Clear all", "Clear all"));
        let count = Some(self.keys.len());
        if group_heading(ui, "Selected", count, clear, vec2(21., 0.)) {
            self.keys.clear();
        }
        ui.add_space(9.);
        if self.keys.is_empty() {
            let sign = Some(Sign::Glyph(Glyph::Paperclip));
            let text = "Add an agent to see the summary Geni can use.";
            blank(ui, sign, "Invitation only", Some(text));
            return;
        }
        let Some(list) = world.list else {
            return;
        };
        let known = ui.id().with("selected-count");
        let before = ui.data(|data| data.get_temp::<usize>(known));
        ui.data_mut(|data| data.insert_temp(known, self.keys.len()));
        let grew = before.is_some_and(|before| before < self.keys.len());
        let mut removed = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (index, key) in self.keys.iter().enumerate() {
                    if selected_row(ui, place, choice(list, key), index > 0) {
                        removed = Some(key.clone());
                    }
                }
                ui.add_space(10.);
                if grew {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });
        if let Some(key) = removed {
            self.toggle(key);
        }
    }

    fn foot(&self, ui: &mut Ui, place: Rect, world: &SourceWorld<'_>) -> Option<SourceEvent> {
        let colors = palette(ui.visuals());
        let line = Stroke::new(1_f32, colors.line);
        ui.painter().hline(place.x_range(), place.top() + 0.5, line);
        let row = place.shrink2(vec2(19., 14.));
        let mut event = None;
        let layout = Layout::right_to_left(Align::Center);
        let mut end = ui.new_child(
            UiBuilder::new()
                .max_rect(row)
                .layout(layout)
                .id_salt("foot"),
        );
        end.spacing_mut().item_spacing.x = 9.;
        let main = match (world.working, world.brief) {
            (true, _) => "Saving…",
            (false, true) => "Update brief",
            (false, false) => "Prepare brief",
        };
        let ready = self.save(world).is_some();
        let primary = button(
            &mut end,
            Density::Desktop,
            main,
            ButtonStyle::Primary,
            ready,
        );
        if primary.clicked() {
            event = self.save(world);
        }
        let other = ButtonStyle::Secondary;
        if button(&mut end, Density::Desktop, "Cancel", other, true).clicked() {
            event = Some(SourceEvent::Close);
        }
        let room = end.min_rect().left() - 9. - row.left();
        if room > 60. {
            let text = "Geni uses these summaries only for this meeting.";
            let small = FontId::proportional(12.);
            let words = Passage::clamped(ui, text, small, colors.muted, 16.8, room, 2);
            let top = row.center().y - words.height() / 2.;
            words.show(ui, pos2(row.left(), top), ui.id().with("use"));
        }
        event
    }
}

fn choice<'a>(list: &'a SourceList, key: &MeetingSourceId) -> Option<&'a SourceChoice> {
    list.choices.iter().find(|choice| choice.id == *key)
}

/// One line over the foot. Returns its height.
fn bar(ui: &mut Ui, corner: egui::Pos2, text: &str, alert: bool) -> f32 {
    let colors = palette(ui.visuals());
    let ink = if alert { colors.danger } else { colors.muted };
    let width = ui.max_rect().width();
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, ink, 18.2, width - 36.);
    let height = words.height() + 14.;
    let place = Rect::from_min_size(corner - vec2(0., height), vec2(width, height));
    ui.painter().rect_filled(place, 0, colors.bg);
    let id = ui.id().with("sources-message");
    let response = ui.interact(place, id, Sense::hover());
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_live(if alert {
            egui::accesskit::Live::Assertive
        } else {
            egui::accesskit::Live::Polite
        });
    });
    words.show(ui, place.min + vec2(18., 7.), id.with("words"));
    height
}

/// The name of a group with what can be done with all of it. Returns whether that was pressed.
fn group_heading(
    ui: &mut Ui,
    title: &str,
    count: Option<usize>,
    action: Option<(&str, &str)>,
    inset: egui::Vec2,
) -> bool {
    let colors = palette(ui.visuals());
    let size = vec2(ui.available_width(), 32.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (font, ink) = match count {
        Some(_) => (semibold(14.), colors.ink),
        None => (semibold(12.), colors.muted),
    };
    let words = Passage::new(ui, title, font, ink, 19.6, f32::INFINITY);
    let left = rect.left() + inset.x;
    let after = left + words.width() + 8.;
    let top = rect.center().y - words.height() / 2.;
    words.show(ui, pos2(left, top), response.id.with("title"));
    if let Some(count) = count {
        let text = count.to_string();
        let small = FontId::proportional(12.);
        let words = Passage::new(ui, text, small, colors.accent, 16.8, f32::INFINITY);
        let size = vec2(words.width() + 14., 19.);
        let pill = Rect::from_min_size(pos2(after, rect.center().y - 9.5), size);
        ui.painter().rect_filled(pill, 9.5, colors.accent_soft);
        words.show(ui, pill.min + vec2(7., 1.1), response.id.with("count"));
    }
    let Some((words, name)) = action else {
        return false;
    };
    let face = Face::compact(ui, words, Compact::Text).named(name.to_owned());
    let corner = pos2(
        rect.right() - inset.x - face.size.x,
        rect.center().y - face.size.y / 2.,
    );
    let place = Rect::from_min_size(corner, face.size);
    face.place(ui, response.id.with("all"), place, true)
        .clicked()
}

/// The rounded square with the sign of an agent or a service.
fn badge(ui: &Ui, place: Rect, choice: &SourceChoice) {
    let colors = palette(ui.visuals());
    let small = place.width() < 30.;
    let fill = if choice.kind == SourceKind::Coding && choice.provider == Some(Provider::Claude) {
        let orange = egui::Color32::from_rgb(0xe7, 0x78, 0x43);
        colors.surface.lerp_to_gamma(orange, 0.13)
    } else {
        shade(colors, 0.05)
    };
    ui.painter()
        .rect_filled(place, if small { 7 } else { 9 }, fill);
    let size = if small { 16. } else { 19. };
    Sign::source(choice.kind, choice.provider).paint(ui, place.center(), size, colors.ink);
}

fn option(ui: &mut Ui, choice: &SourceChoice, chosen: bool, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let size = vec2(ui.available_width(), 55.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            let kind = WidgetType::Checkbox;
            WidgetInfo::selected(kind, enabled, chosen, choice.title.as_str())
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(choice.detail.as_str());
        });
        if response.hovered() && enabled {
            let fill = colors.surface.lerp_to_gamma(colors.accent, 0.06);
            ui.painter().rect_filled(rect, 9, fill);
        }
        ring(ui, rect, 9, &response);
        let middle = rect.center().y;
        let mark = Rect::from_center_size(pos2(rect.left() + 25.5, middle), vec2(31., 31.));
        badge(ui, mark, choice);
        let tick = Rect::from_center_size(pos2(rect.right() - 20.5, middle), vec2(21., 21.));
        let (fill, edge, ink, sign) = if chosen {
            (colors.accent, colors.accent, colors.surface, Icon::Check)
        } else {
            let clear = egui::Color32::TRANSPARENT;
            (clear, colors.line, colors.muted, Icon::Plus)
        };
        let line = Stroke::new(1_f32, edge);
        ui.painter().rect(tick, 7, fill, line, StrokeKind::Inside);
        Sign::Icon(sign).paint(ui, tick.center(), 14., ink);
        let left = mark.right() + 11.;
        let room = tick.left() - 11. - left;
        let title = choice.title.as_str();
        let title = Passage::clamped(ui, title, semibold(13.5), colors.ink, 18.9, room, 1);
        let detail = choice.detail.as_str();
        let small = FontId::proportional(12.);
        let detail = Passage::clamped(ui, detail, small, colors.muted, 16.8, room, 1);
        title.paint(ui, pos2(left, middle - 18.4));
        detail.paint(ui, pos2(left, middle + 1.5));
        response
    })
    .inner
    .on_hover_text(format!("{} · {}", choice.title, choice.detail))
}

/// One selected source with the summary that Geni gets. Returns whether someone removed it.
fn selected_row(ui: &mut Ui, place: Rect, choice: Option<&SourceChoice>, line: bool) -> bool {
    let colors = palette(ui.visuals());
    let left = place.left() + 21.;
    let width = place.width() - 42.;
    let title = choice.map_or("Unavailable source", |choice| choice.title.as_str());
    let detail = choice.map_or("", |choice| choice.detail.as_str());
    let text = choice.map_or("", |choice| choice.summary.as_str());
    let text = if text.trim().is_empty() {
        "Remove this source to continue."
    } else {
        text
    };
    let small = FontId::proportional(12.);
    let body = FontId::proportional(13.);
    let detail = Passage::clamped(ui, detail, small, colors.muted, 16.8, width, 2);
    let words = Passage::new(ui, text, body, colors.ink, 19.5, width);
    let below = if detail.width() > 0. {
        detail.height() + 3.
    } else {
        0.
    };
    let height = 11. + 28. + below + 7. + words.height() + 16.;
    let size = vec2(place.width(), height);
    let (row, response) = ui.allocate_exact_size(size, Sense::hover());
    let row = Rect::from_min_size(pos2(left, row.top()), vec2(width, height));
    if line {
        let line = Stroke::new(1_f32, colors.line);
        ui.painter().hline(row.x_range(), row.top() + 0.5, line);
    }
    let middle = row.top() + 11. + 14.;
    let mut at_left = row.left();
    if let Some(choice) = choice {
        let mark = Rect::from_center_size(pos2(at_left + 12., middle), vec2(24., 24.));
        badge(ui, mark, choice);
        at_left += 32.;
    }
    let corner = Rect::from_center_size(pos2(row.right() - 10., middle), vec2(28., 28.));
    let label = format!("Remove {}", choice.map_or("unavailable source", |_| title));
    let pressed = at(ui, corner, |ui| {
        ToolbarIcon::Close.show(ui, Density::Desktop, false, &label)
    });
    let room = corner.left() - 8. - at_left;
    let name = Passage::clamped(ui, title, semibold(13.5), colors.ink, 18.9, room, 1);
    name.show(ui, pos2(at_left, middle - 9.45), response.id.with("title"));
    let mut top = row.top() + 11. + 28.;
    if below > 0. {
        let id = response.id.with("detail");
        detail.show(ui, pos2(row.left(), top + 3.), id);
        top += below;
    }
    words.show(ui, pos2(row.left(), top + 7.), response.id.with("summary"));
    pressed.clicked()
}

fn blank(ui: &mut Ui, sign: Option<Sign>, title: &str, text: Option<&str>) {
    let colors = palette(ui.visuals());
    let center = ui.cursor().left() + ui.available_width() / 2.;
    let id = ui.id().with(("blank", title));
    let mut top = ui.cursor().top() + 38.;
    if let Some(sign) = sign {
        sign.paint(ui, pos2(center, top), 21., colors.muted);
        top += 20.;
    }
    let mut line = |words: Passage, name: &str| {
        let height = words.height();
        let left = center - words.width() / 2.;
        words.show(ui, pos2(left, top), id.with(name));
        top += height + 8.;
    };
    line(
        Passage::new(ui, title, semibold(13.), colors.ink, 18.2, 260.),
        "title",
    );
    if let Some(text) = text {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            format(FontId::proportional(13.), colors.muted, 18.2),
        );
        job.wrap.max_width = 210.;
        job.halign = Align::Center;
        let words = Passage::styled(ui, job, FontId::proportional(13.), colors.muted);
        let height = words.height();
        words.show(ui, pos2(center, top), id.with("text"));
        top += height;
    }
    let bottom = top.max(ui.cursor().top() + 140.);
    let row = Rect::from_min_max(ui.cursor().min, pos2(center, bottom));
    ui.advance_cursor_after_rect(row);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: u64, title: &str, version: &str) -> SourceChoice {
        SourceChoice {
            id: MeetingSourceId::Agent(id),
            kind: SourceKind::Coding,
            provider: Some(Provider::Codex),
            title: title.into(),
            detail: "Codex · Work".into(),
            summary: "The menu is done.".into(),
            at: id as i64,
            version: version.into(),
        }
    }

    fn list(choices: Vec<SourceChoice>, selected: Vec<MeetingSourceId>) -> SourceList {
        SourceList {
            meeting: 4,
            version: 9,
            choices,
            selected,
        }
    }

    fn world(list: &SourceList) -> SourceWorld<'_> {
        SourceWorld {
            list: Some(list),
            title: "Prices",
            calendar: "Togle",
            tint: Tint::Togle,
            brief: false,
            guarded: false,
            working: false,
            problem: None,
        }
    }

    #[test]
    fn a_selection_is_saved_with_the_summary_that_the_person_saw() {
        let one = MeetingSourceId::Agent(1);
        let mut shown = list(
            vec![choice(1, "Menu", "a"), choice(2, "Prices", "b")],
            vec![one],
        );
        let mut picker = SourcePicker::new(4);
        picker.settle(&shown);
        picker.toggle(MeetingSourceId::Agent(2));
        let Some(SourceEvent::Save { version, sources }) = picker.save(&world(&shown)) else {
            panic!("both sources are there");
        };
        assert_eq!(
            (version, sources.len(), sources[1].version.as_str()),
            (9, 2, "b")
        );
        // The agent said something else. Its old summary is still on the screen.
        shown.choices[1].version = "c".into();
        picker.settle(&shown);
        assert_eq!(picker.save(&world(&shown)), None);
        assert!(picker.problem(&world(&shown)).unwrap().contains("changed"));
        // Without it the rest can be saved.
        picker.toggle(MeetingSourceId::Agent(2));
        assert!(picker.save(&world(&shown)).is_some());
        shown.version = 10;
        assert_eq!(picker.save(&world(&shown)), None);
    }

    #[test]
    fn a_source_that_is_gone_has_to_be_removed_first() {
        let gone = MeetingSourceId::Inbox(7);
        let shown = list(vec![choice(1, "Menu", "a")], vec![gone]);
        let mut picker = SourcePicker::new(4);
        picker.settle(&shown);
        assert_eq!(
            picker.problem(&world(&shown)),
            Some("Remove unavailable sources before continuing.")
        );
        assert_eq!(picker.save(&world(&shown)), None);
        picker.toggle(shown.selected[0].clone());
        assert!(picker.save(&world(&shown)).is_some());
    }

    #[test]
    fn twelve_agents_are_the_most() {
        let choices: Vec<_> = (1..=14).map(|id| choice(id, "Menu", "a")).collect();
        let shown = list(choices, Vec::new());
        let mut picker = SourcePicker::new(4);
        picker.settle(&shown);
        for id in 1..=12 {
            assert!(picker.fits(&shown, &[&shown.choices[id - 1]]));
            picker.toggle(MeetingSourceId::Agent(id as u64));
        }
        assert!(!picker.fits(&shown, &[&shown.choices[12]]));
        assert!(picker.save(&world(&shown)).is_some());
        picker.toggle(MeetingSourceId::Agent(13));
        assert_eq!(picker.save(&world(&shown)), None);
    }
}
