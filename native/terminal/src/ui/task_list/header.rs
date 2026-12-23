//! What stands over a list: its name, the tabs, two buttons and one box. The
//! box takes a new entry, or what someone looks for.
use crate::{
    theme::{display, palette, semibold},
    ui::{Density, Icon, ToolbarIcon, controls::list_box, tab_row, task_page::soft},
};
use egui::{
    Align, FontId, Frame, Key, Label, Layout, Margin, Modifiers, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextEdit, TextStyle, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};

/// The header stands this far inside the rows.
pub(super) const SIDE: i8 = 7;
const TITLE: f32 = 27.;
const TABS: f32 = 32.;
const BOX: f32 = 40.;
/// Above and below the tabs.
pub(in crate::ui) const BESIDE: f32 = 14.;
const BELOW: f32 = 10.;
/// The size of a tab's words and the room beside them. A narrow list takes
/// the first that fits.
const SIZES: [(f32, f32); 4] = [(13., 10.), (13., 8.), (12., 6.), (11., 4.)];

/// What someone looks for. Every tab keeps its own words.
#[derive(Debug, Default)]
pub struct ListSearch {
    open: bool,
    text: String,
    focus: bool,
}

impl ListSearch {
    /// An open search with these words.
    pub fn of(text: &str) -> Self {
        Self {
            open: true,
            text: text.into(),
            focus: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    fn toggle(&mut self) {
        let open = !self.open;
        *self = Self {
            open,
            text: String::new(),
            focus: open,
        };
    }

    fn field(&mut self, ui: &mut Ui, label: &str) {
        let id = ui.id().with("list-search");
        let muted = palette(ui.visuals()).muted;
        let frame = list_box(ui, Density::Desktop, id);
        let shown = frame.show(ui, |ui| {
            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                let side = ToolbarIcon::side(Density::Desktop);
                let (cell, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
                let mark = Rect::from_center_size(cell.center(), Vec2::splat(15.));
                Icon::Search.paint(ui, mark, muted);
                let editor = TextEdit::singleline(&mut self.text)
                    .id(id)
                    .frame(false)
                    .vertical_align(Align::Center)
                    .char_limit(240)
                    .hint_text(label);
                ui.add_sized([ui.available_width(), side], editor)
            });
            row.inner
        });
        let response = shown.inner;
        #[cfg(feature = "terminal-accessibility")]
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label(label));
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        if (response.has_focus() || response.lost_focus())
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.close();
            ui.ctx().request_repaint();
        }
    }
}

/// The name of a list, with its own buttons at the right. Every page has it
/// in the same place. `end` draws from the right.
pub fn list_title<R>(ui: &mut Ui, title: &str, end: impl FnOnce(&mut Ui) -> R) -> R {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TITLE), Sense::hover());
    let builder = UiBuilder::new()
        .id_salt("list-tools")
        .max_rect(row)
        .layout(Layout::right_to_left(Align::Center));
    let mut tools = ui.new_child(builder);
    tools.spacing_mut().item_spacing.x = 6.;
    let inner = end(&mut tools);
    let used = tools.min_rect().width();
    let used = if used > 0. { used + 8. } else { 0. };
    let place = Rect::from_min_max(row.min, pos2(row.right() - used, row.bottom()));
    let builder = UiBuilder::new()
        .id_salt("list-title")
        .max_rect(place)
        .layout(Layout::left_to_right(Align::Center));
    let words = RichText::new(title).font(display(22.));
    ui.new_child(builder).add(Label::new(words).truncate());
    inner
}

pub struct ListHeader<'a, T> {
    pub title: &'a str,
    pub tabs: &'a [(T, &'a str)],
    pub selected: T,
    /// What the list holds, such as "tasks".
    pub things: &'a str,
    /// The filters in use, each with its kind, such as "device".
    pub tags: &'a [(String, &'static str)],
}

/// What someone did in the header.
pub struct ListHead<T, S> {
    pub tab: Option<T>,
    /// The button that opens the filters.
    pub filter: Response,
    /// The place of the filter that someone took away.
    pub cleared: Option<usize>,
    /// What the box returned. Someone who searches does not see it.
    pub entry: Option<S>,
}

impl<T: Copy + Eq> ListHeader<'_, T> {
    /// `entry` draws the box for something new.
    pub fn show<S>(
        self,
        ui: &mut Ui,
        search: &mut ListSearch,
        entry: impl FnOnce(&mut Ui) -> S,
    ) -> ListHead<T, S> {
        let inset = Frame::NONE.inner_margin(Margin::symmetric(SIDE, 0));
        let shown = inset.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            list_title(ui, self.title, |_| ());
            ui.add_space(BESIDE);
            let (tab, filter) = self.bar(ui, search);
            ui.add_space(BESIDE);
            let cleared = self.tags(ui);
            let entry = if search.open {
                search.field(ui, &format!("Search {}", self.things));
                None
            } else {
                Some(entry(ui))
            };
            ui.add_space(BELOW);
            ListHead {
                tab,
                filter,
                cleared,
                entry,
            }
        });
        shown.inner
    }

    /// The tabs at the left, the filter and the search at the right.
    fn bar(&self, ui: &mut Ui, search: &mut ListSearch) -> (Option<T>, Response) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TABS), Sense::hover());
        let buttons = 2. * ToolbarIcon::side(Density::Desktop);
        let middle = pos2(row.right() - buttons, row.top());
        let builder = UiBuilder::new()
            .id_salt("list-buttons")
            .max_rect(Rect::from_min_max(middle, row.max))
            .layout(Layout::right_to_left(Align::Center));
        let mut end = ui.new_child(builder);
        end.spacing_mut().item_spacing.x = 0.;
        let find = format!("Search {}", self.things);
        if ToolbarIcon::search(&mut end, Density::Desktop, search.open, &find).clicked() {
            search.toggle();
        }
        let narrow = format!("Filter {}", self.things);
        let used = !self.tags.is_empty();
        let filter = ToolbarIcon::Filter.show(&mut end, Density::Desktop, used, &narrow);
        let place = Rect::from_min_max(row.min, pos2(middle.x, row.bottom()));
        let builder = UiBuilder::new()
            .id_salt("list-tabs")
            .max_rect(place)
            .layout(Layout::left_to_right(Align::Center));
        let tab = self.tabs(&mut ui.new_child(builder), place.width());
        (tab, filter)
    }

    fn tabs(&self, ui: &mut Ui, room: f32) -> Option<T> {
        const GAP: f32 = 1.;
        // Every tab keeps the room for its heavier name, so the others stay
        // where they are.
        let width = |name: &str, size: f32| {
            let wide = |font| {
                ui.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap(name.into(), font, Default::default())
                        .size()
                        .x
                })
            };
            wide(semibold(size))
                .max(wide(FontId::proportional(size)))
                .ceil()
        };
        let all = |(size, pad): (f32, f32)| {
            let names = self
                .tabs
                .iter()
                .map(|(_, name)| width(name, size) + 2. * pad);
            names.sum::<f32>() + GAP * self.tabs.len().saturating_sub(1) as f32
        };
        let fits = SIZES.into_iter().find(|&size| all(size) <= room);
        let (size, pad) = fits.unwrap_or(SIZES[SIZES.len() - 1]);
        let widths: Vec<_> = self
            .tabs
            .iter()
            .map(|(_, name)| width(name, size) + 2. * pad)
            .collect();
        ui.spacing_mut().item_spacing.x = GAP;
        tab_row(ui, self.tabs, self.selected, |ui, index, active| {
            tab(ui, self.tabs[index].1, active, widths[index], size)
        })
    }

    fn tags(&self, ui: &mut Ui) -> Option<usize> {
        if self.tags.is_empty() {
            return None;
        }
        let row = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.);
            let mut cleared = None;
            for (index, (name, kind)) in self.tags.iter().enumerate() {
                if tag(ui, name, kind).clicked() {
                    cleared = Some(index);
                }
            }
            cleared
        });
        ui.add_space(BELOW);
        row.inner
    }
}

fn tab(ui: &mut Ui, name: &str, active: bool, width: f32, size: f32) -> Response {
    let colors = palette(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(width, TABS), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, name)
    });
    if active || response.hovered() {
        ui.painter().rect_filled(rect, 8, soft(colors));
    }
    ring(ui, rect, 8, &response);
    let font = if active {
        semibold(size)
    } else {
        FontId::proportional(size)
    };
    let words = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, colors.ink);
    let corner = rect.center() - words.size() / 2.;
    ui.painter().galley(corner, words, colors.ink);
    response
}

/// One filter in use. A press takes it away.
fn tag(ui: &mut Ui, name: &str, kind: &str) -> Response {
    let colors = palette(ui.visuals());
    let font = FontId::proportional(12.);
    let room = (ui.max_rect().width() - 34.).max(20.);
    let words = crate::ui::lines::Passage::clamped(ui, name, font, colors.accent, 16., room, 1);
    let size = vec2(words.width().ceil() + 30., 26.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("Clear {kind} · {name}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
    let fill = if response.hovered() { 1. } else { 0.68 };
    ui.painter()
        .rect_filled(rect, 8, colors.accent_soft.gamma_multiply(fill));
    ring(ui, rect, 8, &response);
    let start = pos2(rect.left() + 8., rect.center().y - words.height() / 2.);
    words.paint(ui, start);
    let mark = Rect::from_center_size(rect.right_center() - vec2(12., 0.), Vec2::splat(9.));
    Icon::Close.paint(ui, mark, colors.accent);
    response.on_hover_text(label)
}

/// A box like the one that takes a new task. A press opens the rest.
pub fn list_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), BOX));
    let mut ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
    if !enabled {
        ui.disable();
    }
    let ui = &mut ui;
    let colors = palette(ui.visuals());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let fill = if response.hovered() {
        soft(colors)
    } else {
        colors.surface
    };
    let edge = if response.has_focus() {
        colors.accent
    } else {
        colors.line
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter().rect(rect, 10, fill, line, StrokeKind::Inside);
    // Both stand where the box for a task has them.
    let mark = rect.left_center() + vec2(19., 0.);
    let stroke = Stroke::new(1.5_f32, colors.muted);
    ui.painter()
        .hline(mark.x - 5.5..=mark.x + 5.5, mark.y, stroke);
    ui.painter()
        .vline(mark.x, mark.y - 5.5..=mark.y + 5.5, stroke);
    let font = TextStyle::Body.resolve(ui.style());
    let words = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, colors.muted);
    let start = rect.left_center() + vec2(40., -words.size().y / 2.);
    ui.painter().galley(start, words, colors.muted);
    response
}

fn ring(ui: &Ui, rect: Rect, radius: u8, response: &Response) {
    if response.has_focus() {
        let line = Stroke::new(1_f32, palette(ui.visuals()).accent);
        ui.painter()
            .rect_stroke(rect, radius, line, StrokeKind::Inside);
    }
}
