//! The left side of the page: the days, the meetings and the calls that were written down.
use super::{
    calls::{CallList, CallListEvent},
    parts::{Sign, Tint, group_label, press, quiet, ring, shade},
    week::WeekStrip,
};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon, ToolbarIcon,
        glyph::Glyph,
        lines::Passage,
        page::{Compact, Face},
        search_field,
        task_list::{ABOVE, BESIDE, INSET, list_title, wide_list},
    },
};
use chrono::NaiveDate;
use egui::{
    Align, FontId, Id, Key, Layout, Rect, Response, ScrollArea, Sense, Stroke, TextEdit, Ui,
    UiBuilder, pos2, vec2,
};

/// One meeting of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgendaRow<K> {
    pub key: K,
    pub title: String,
    /// Its calendar, and how far it is.
    pub detail: String,
    pub time: String,
    pub tint: Tint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgendaGroup<K> {
    pub title: String,
    pub rows: Vec<AgendaRow<K>>,
}

pub struct AgendaList<'a, K> {
    pub day: NaiveDate,
    pub today: NaiveDate,
    pub busy: &'a dyn Fn(NaiveDate) -> bool,
    pub groups: &'a [AgendaGroup<K>],
    pub selected: Option<&'a K>,
    /// What a person has to know about the checks of the calendars.
    pub notice: Option<&'a str>,
    /// The connected calendars that are shown.
    pub calendars: &'a [Tint],
    pub connected: bool,
    /// The computer answers, so meetings can be planned and calendars connected.
    pub ready: bool,
    /// A call is being written down.
    pub live: bool,
    /// This build can write down calls.
    pub records: bool,
    /// The calls belong under today and in a search.
    pub calls: Option<CallList<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgendaEvent<K> {
    Day(NaiveDate),
    New,
    Calendars,
    /// Writes down a call without a meeting.
    QuickNotes,
    /// Goes back to the call that is written down.
    Live,
    Open(K),
    Call(CallListEvent),
}

/// What the list keeps between two frames.
#[derive(Default)]
pub struct AgendaState {
    /// The words of the search, once it is open.
    pub search: Option<String>,
    asking: Option<(u64, String)>,
}

impl AgendaState {
    pub fn query(&self) -> &str {
        self.search.as_deref().unwrap_or_default().trim()
    }
}

/// The width of the list. A narrow page shows either the list or a meeting.
pub fn agenda_width(page: f32) -> Option<f32> {
    (page > 690.).then(|| wide_list(page))
}

const FOOT: f32 = 54.;

impl<K: Clone + PartialEq + std::hash::Hash> AgendaList<'_, K> {
    /// Fills the whole place that `ui` has.
    pub fn show(self, ui: &mut Ui, state: &mut AgendaState) -> Option<AgendaEvent<K>> {
        self.show_with(ui, state, |_| ())
    }

    /// `above` draws over the rows and scrolls with them, so a line that
    /// comes or goes there never moves the name of the page.
    pub fn show_with(
        self,
        ui: &mut Ui,
        state: &mut AgendaState,
        above: impl FnOnce(&mut Ui),
    ) -> Option<AgendaEvent<K>> {
        let pane = ui.max_rect();
        let place = Rect::from_min_max(pane.min + vec2(0., ABOVE), pane.max);
        let mut top = ui.new_child(UiBuilder::new().max_rect(place).id_salt("agenda-head"));
        top.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut event = self.head(&mut top, state);
        if state.query().is_empty() {
            let inner = top.max_rect().shrink2(vec2(15., 0.));
            let strip = Rect::from_min_max(pos2(inner.left(), top.cursor().top()), inner.max);
            let mut strip = top.new_child(UiBuilder::new().max_rect(strip).id_salt("week"));
            strip.add_space(4.);
            let week = WeekStrip {
                day: self.day,
                today: self.today,
                busy: self.busy,
            };
            event = event.or(week.show(&mut strip).map(AgendaEvent::Day));
            let bottom = strip.min_rect().bottom() + 14.;
            let line = Stroke::new(1_f32, palette(ui.visuals()).line);
            let across = pane.shrink2(vec2(10., 0.)).x_range();
            ui.painter().hline(across, bottom - 0.5, line);
            top.advance_cursor_after_rect(Rect::from_min_max(
                place.min,
                pos2(pane.right(), bottom),
            ));
        }
        let foot = Rect::from_min_max(
            pos2(pane.left() + 13., pane.bottom() - FOOT),
            pos2(pane.right() - 13., pane.bottom()),
        );
        let body = Rect::from_min_max(
            pos2(pane.left() + 9., top.cursor().top()),
            pos2(pane.right() - 2., foot.top()),
        );
        let mut list = ui.new_child(UiBuilder::new().max_rect(body).id_salt("agenda"));
        event = event.or(self.body(&mut list, state, above));
        event.or(self.foot(ui, foot))
    }

    fn head(&self, ui: &mut Ui, state: &mut AgendaState) -> Option<AgendaEvent<K>> {
        let mut event = None;
        let open = state.search.is_some();
        let row = ui.available_rect_before_wrap().shrink2(vec2(INSET, 0.));
        let mut title = ui.new_child(UiBuilder::new().max_rect(row).id_salt("title"));
        let button = list_title(&mut title, "Meetings", |end| {
            let new = Face::compact(end, "New", Compact::Plain)
                .icon(Icon::Plus)
                .named("New meeting".into());
            if new.show(end, self.ready).clicked() {
                event = Some(AgendaEvent::New);
            }
            ToolbarIcon::search(end, Density::Desktop, open, "Search meetings")
        });
        if button.clicked() {
            state.search = if open { None } else { Some(String::new()) };
        }
        ui.advance_cursor_after_rect(title.min_rect());
        ui.add_space(BESIDE);
        if let Some(text) = &mut state.search {
            let id = Id::new("search-meetings");
            let words = "Search meetings and notes";
            let field = TextEdit::singleline(text).id(id).char_limit(180);
            let place =
                Rect::from_min_size(pos2(row.left(), ui.cursor().top()), vec2(row.width(), 33.));
            let mut child = ui.new_child(UiBuilder::new().max_rect(place));
            let field = search_field(&mut child, Density::Desktop, field, words);
            if !open && button.clicked() {
                field.request_focus();
            }
            let bottom = child.min_rect().bottom() + 12.;
            ui.advance_cursor_after_rect(Rect::from_min_max(
                ui.max_rect().min,
                pos2(ui.max_rect().right(), bottom),
            ));
            let escape = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
            if escape {
                state.search = None;
            }
        }
        event
    }

    fn body(
        &self,
        ui: &mut Ui,
        state: &mut AgendaState,
        above: impl FnOnce(&mut Ui),
    ) -> Option<AgendaEvent<K>> {
        let mut event = None;
        let query = state.query().to_owned();
        // Every day and every search starts at its top.
        let salt = ("agenda-rows", self.day, query.is_empty());
        ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_max_width(ui.available_width() - 7.);
                above(ui);
                if query.is_empty() && !self.connected && self.notice.is_none() {
                    event = event.take().or(self.welcome(ui));
                }
                if let Some(notice) = self.notice {
                    ui.add_space(16.);
                    ui.horizontal(|ui| {
                        ui.add_space(8.);
                        ui.set_max_width(ui.available_width() - 8.);
                        if notice_link(ui, notice).clicked() {
                            event = Some(AgendaEvent::Calendars);
                        }
                    });
                    ui.add_space(14.);
                }
                let calls = self.calls.is_some_and(|calls| calls.shows_rows());
                if self.groups.is_empty() && self.notice.is_none() && !calls {
                    if !query.is_empty() {
                        quiet(ui, "No matching events.");
                    } else if self.connected {
                        quiet(ui, "No meetings on this day.");
                    }
                }
                for group in self.groups {
                    group_label(ui, &group.title, 18.);
                    for row in &group.rows {
                        let selected = self.selected == Some(&row.key);
                        // A calendar can refresh between press and release.
                        // Keep the gesture attached to the original event.
                        if ui
                            .push_id(&row.key, |ui| pick(ui, row, selected))
                            .inner
                            .clicked()
                        {
                            event = Some(AgendaEvent::Open(row.key.clone()));
                        }
                    }
                }
                if let Some(calls) = self.calls {
                    let chosen = calls.show(ui, &mut state.asking);
                    event = event.take().or(chosen.map(AgendaEvent::Call));
                }
                ui.add_space(16.);
            });
        event
    }

    fn welcome(&self, ui: &mut Ui) -> Option<AgendaEvent<K>> {
        let colors = palette(ui.visuals());
        let room = ui.available_width() - 16.;
        let title = "Bring your meetings into Togle";
        let title = Passage::new(ui, title, semibold(14.), colors.ink, 21., room);
        let text = "Use your agent’s calendar to see upcoming meetings and prepare with Geni.";
        let font = FontId::proportional(13.);
        let text = Passage::new(ui, text, font, colors.muted, 19.5, room);
        let button = Face::compact(ui, "Connect calendar", Compact::Main);
        let height = 20. + title.height() + 5. + text.height() + 12. + button.size.y + 20.;
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let mut at = rect.min + vec2(8., 20.);
        for (index, words) in [title, text].into_iter().enumerate() {
            let height = words.height();
            words.show(ui, at, response.id.with(index));
            at.y += height + [5., 12.][index];
        }
        let place = Rect::from_min_size(at, button.size);
        let id = response.id.with("connect");
        let pressed = button.place(ui, id, place, self.ready).clicked();
        pressed.then_some(AgendaEvent::Calendars)
    }

    fn foot(&self, ui: &mut Ui, place: Rect) -> Option<AgendaEvent<K>> {
        let colors = palette(ui.visuals());
        let line = Stroke::new(1_f32, colors.line);
        ui.painter().hline(place.x_range(), place.top() + 0.5, line);
        let mut event = None;
        let layout = Layout::right_to_left(Align::Center);
        let builder = UiBuilder::new().max_rect(place).layout(layout);
        let mut row = ui.new_child(builder.id_salt("agenda-foot"));
        if self.records || self.live {
            let words = if self.live {
                "Return to live"
            } else {
                "Quick notes"
            };
            let notes = Face::compact(&row, words, Compact::Plain).glyph(Glyph::Mic);
            if notes.show(&mut row, self.live || self.ready).clicked() {
                event = Some(if self.live {
                    AgendaEvent::Live
                } else {
                    AgendaEvent::QuickNotes
                });
            }
        }
        let words = {
            let font = FontId::proportional(13.);
            let ink = egui::Color32::PLACEHOLDER;
            Passage::new(ui, "Calendars", font, ink, 18.9, f32::INFINITY)
        };
        // The dots overlap a little.
        let dots = self.calendars.len() as f32;
        let dots = if dots > 0. {
            6. + 7. + (dots - 1.) * 4.
        } else {
            0.
        };
        let size = vec2(4. + 16. + 6. + words.width() + dots + 4., 31.);
        let rect = Rect::from_min_size(pos2(place.left(), place.center().y - 15.5), size);
        let id = ui.id().with("manage-calendars");
        ui.add_enabled_ui(self.ready, |ui| {
            let button = press(ui, rect, id, "Manage calendars");
            ring(ui, rect, 6, &button);
            let ink = if button.hovered() && ui.is_enabled() {
                colors.accent
            } else {
                colors.muted
            };
            let mut at = rect.left_center() + vec2(12., 0.);
            Sign::Icon(Icon::Calendar).paint(ui, at, 16., ink);
            at.x += 14.;
            let end = at.x + words.width();
            words
                .tinted(ink)
                .paint(ui, pos2(at.x, rect.center().y - 9.45));
            for (index, tint) in self.calendars.iter().enumerate() {
                let x = end + 6. + 3.5 + 4. * index as f32;
                tint.dot(ui, pos2(x, rect.center().y), 7.);
            }
            if button.clicked() {
                event = Some(AgendaEvent::Calendars);
            }
        });
        event
    }
}

/// The words lead to the calendars, whose checks they are about.
fn notice_link(ui: &mut Ui, text: &str) -> Response {
    let ink = palette(ui.visuals()).accent;
    let room = ui.available_width();
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, ink, 18.2, room);
    let size = vec2(words.width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    ring(ui, rect.expand(2.), 4, &response);
    words.paint(ui, rect.min);
    response
}

fn pick<K>(ui: &mut Ui, row: &AgendaRow<K>, selected: bool) -> Response {
    let colors = palette(ui.visuals());
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 58.));
    ui.add_space(2.);
    let response = super::parts::choice(ui, rect, id, &row.title, selected);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let fill = if selected {
        Some(colors.accent_soft)
    } else {
        response.hovered().then(|| shade(colors, 0.05))
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 10, fill);
    }
    ring(ui, rect, 10, &response);
    let inner = rect.shrink(10.);
    let rail = Rect::from_min_max(
        inner.min + vec2(0., 2.),
        pos2(inner.left() + 3., inner.bottom() - 2.),
    );
    ui.painter().rect_filled(rail, 1.5, row.tint.color(ui));
    let small = FontId::proportional(12.);
    let ink = if selected {
        colors.accent
    } else {
        colors.muted
    };
    let time = Passage::new(
        ui,
        row.time.as_str(),
        small.clone(),
        ink,
        16.8,
        f32::INFINITY,
    );
    let left = inner.left() + 13.;
    let gap = if row.time.is_empty() { 0. } else { 10. };
    let room = (inner.right() - left - time.width() - gap).max(20.);
    let title = Passage::clamped(
        ui,
        row.title.as_str(),
        semibold(13.),
        colors.ink,
        18.2,
        room,
        1,
    );
    let detail = Passage::clamped(ui, row.detail.as_str(), small, colors.muted, 16.2, room, 1);
    title.paint(ui, pos2(left, inner.top()));
    detail.show(ui, pos2(left, inner.top() + 21.2), id.with("detail"));
    if !row.time.is_empty() {
        let at = pos2(inner.right() - time.width(), inner.top() + 1.);
        time.show(ui, at, id.with("time"));
    }
    response.on_hover_text(row.title.as_str())
}
