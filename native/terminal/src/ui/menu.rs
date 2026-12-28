//! The lists of choices that a button or a row opens on the desktop.
use super::{Icon, lines::Passage};
use crate::theme::palette;
use egui::{
    FontId, Frame, Id, Key, Modifiers, Popup, Rect, Response, Sense, Shadow, Stroke, Style,
    TextStyle, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

/// The widest and the narrowest list, without its padding.
const WIDTH: (f32, f32) = (196., 306.);

/// Opens below its button.
pub fn menu<R>(button: &Response, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    show_menu(Popup::menu(button).gap(4.), button, content)
}

/// Opens where the caller placed it. `opener` gets the focus back.
pub fn show_menu<R>(
    popup: Popup<'_>,
    opener: &Response,
    content: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    list(popup, opener, WIDTH.1, content)
}

/// A menu up to this wide.
pub(crate) fn list<R>(
    popup: Popup<'_>,
    opener: &Response,
    widest: f32,
    content: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    show_list(popup, opener, widest, true, content)
}

/// Suggestions belong to an editable field. Keep its keyboard until an
/// arrow key explicitly moves into the list.
pub(crate) fn suggestions<R>(
    popup: Popup<'_>,
    opener: &Response,
    widest: f32,
    content: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    show_list(popup, opener, widest, false, content)
}

fn show_list<R>(
    popup: Popup<'_>,
    opener: &Response,
    widest: f32,
    focus_first: bool,
    content: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let style = opener.ctx.style();
    let colors = palette(&style.visuals);
    let frame = Frame::new()
        .fill(colors.surface)
        .stroke(Stroke::new(1_f32, colors.line))
        .corner_radius(10)
        .inner_margin(6)
        .shadow(Shadow {
            offset: [0, 8],
            blur: 18,
            spread: 0,
            color: style.visuals.popup_shadow.color,
        });
    let output = popup.frame(frame).style(rows).show(|ui| {
        let room = (ui.ctx().content_rect().width() - 30.).max(1.);
        ui.set_min_width(WIDTH.0.min(room));
        ui.set_max_width(ui.available_width().min(widest.min(room)));
        ui.data_mut(|data| data.insert_temp(names(), Vec::<Id>::new()));
        let inner = content(ui);
        keys(ui, opener, focus_first);
        inner
    });
    output.map(|output| output.inner)
}

/// How egui's own buttons look inside a menu.
fn rows(style: &mut Style) {
    let colors = palette(&style.visuals);
    style.spacing.button_padding = vec2(10., 8.);
    style.spacing.interact_size.y = 34.;
    style.spacing.item_spacing = vec2(6., 0.);
    let font = FontId::proportional(13.);
    style.text_styles.insert(TextStyle::Button, font);
    let widgets = &mut style.visuals.widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.weak_bg_fill = colors.raised;
        state.bg_fill = colors.raised;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke.color = colors.ink;
        state.corner_radius = 6.into();
        state.expansion = 0.;
    }
    widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
}

/// Where the rows of the open menu write down their names.
fn names() -> Id {
    Id::new("menu-rows")
}

/// The arrows go through the rows. Escape and Tab close the list.
fn keys(ui: &mut Ui, opener: &Response, focus_first: bool) {
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let [down, up, home, end, escape, tab] = [
        Key::ArrowDown,
        Key::ArrowUp,
        Key::Home,
        Key::End,
        Key::Escape,
        Key::Tab,
    ]
    .map(pressed);
    if escape || tab {
        opener.request_focus();
        ui.close();
        return;
    }
    let rows: Vec<Id> = ui.data(|data| data.get_temp(names())).unwrap_or_default();
    let Some(last) = rows.len().checked_sub(1) else {
        return;
    };
    let focus = ui.memory(|memory| memory.focused());
    let current = focus.and_then(|id| rows.iter().position(|row| *row == id));
    let next = match current {
        _ if home => 0,
        _ if end => last,
        Some(index) if down => (index + 1) % rows.len(),
        Some(index) if up => (index + last) % rows.len(),
        None if up => last,
        // Someone who opened the list with the keyboard starts at its top.
        None if down || (focus_first && opener.has_focus()) => 0,
        _ => return,
    };
    ui.memory_mut(|memory| {
        memory.move_focus(egui::FocusDirection::None);
        memory.request_focus(rows[next]);
    });
}

/// One choice of a menu.
pub struct MenuItem<'a> {
    label: &'a str,
    /// A list with a choice in use keeps a column for its tick.
    checked: Option<bool>,
    icon: Option<Icon>,
    danger: bool,
    label_for: Option<&'a str>,
    /// A few words more, under the label.
    note: &'a str,
    /// What belongs to it, at the end of the row, such as a path.
    detail: &'a str,
    stays: bool,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            checked: None,
            icon: None,
            danger: false,
            label_for: None,
            note: "",
            detail: "",
            stays: false,
        }
    }

    pub fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// The label takes at most two thirds of the row beside it.
    pub fn detail(mut self, detail: &'a str) -> Self {
        self.detail = detail;
        self
    }

    /// The list stays open and shows what comes next.
    pub fn stays(mut self) -> Self {
        self.stays = true;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// What a screen reader says in place of the label.
    pub fn label_for(mut self, words: &'a str) -> Self {
        self.label_for = Some(words);
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Returns true once someone chose it. The menu then closes.
    pub fn show(self, ui: &mut Ui, enabled: bool) -> bool {
        let colors = palette(ui.visuals());
        let ink = if self.danger {
            colors.danger
        } else {
            colors.ink
        };
        let mark = if self.checked.is_some() || self.icon.is_some() {
            20.
        } else {
            0.
        };
        let pad = vec2(10., 8.);
        let room = ui.available_width() - 2. * pad.x - mark;
        let font = FontId::proportional(13.);
        let small = || FontId::proportional(11.);
        let most = if self.detail.is_empty() {
            room
        } else {
            room * 0.62
        };
        let words = Passage::new(ui, self.label, font, ink, 18., most);
        let note = (!self.note.is_empty())
            .then(|| Passage::new(ui, self.note, small(), colors.muted, 15., most));
        let first = note
            .as_ref()
            .map_or(words.width(), |note| words.width().max(note.width()));
        let detail = (!self.detail.is_empty()).then(|| {
            let left = (room - first - 6.).max(24.);
            Passage::clamped(ui, self.detail, small(), colors.muted, 15., left, 1)
        });
        let width = if ui.is_sizing_pass() {
            let detail = detail.as_ref().map_or(0., |detail| detail.width() + 12.);
            (first + detail).ceil() + 2. * pad.x + mark
        } else {
            ui.available_width()
        };
        let tall = words.height() + note.as_ref().map_or(0., Passage::height);
        let (id, rect) = ui.allocate_space(vec2(width, (tall + 2. * pad.y).max(34.)));
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
        if !enabled {
            row.disable();
        }
        let response = row.interact(rect, id, Sense::click());
        let name = self.label_for.unwrap_or(self.label);
        response.widget_info(|| match self.checked {
            Some(checked) => WidgetInfo::selected(WidgetType::RadioButton, enabled, checked, name),
            None => WidgetInfo::labeled(WidgetType::Button, enabled, name),
        });
        if enabled {
            ui.data_mut(|data| {
                data.get_temp_mut_or_default::<Vec<Id>>(names())
                    .push(response.id);
            });
        }
        if row.is_rect_visible(rect) {
            if enabled && (response.hovered() || response.has_focus()) {
                row.painter().rect_filled(rect, 6, colors.raised);
            }
            let middle = rect.center().y;
            let icon = if self.checked == Some(true) {
                Some((Icon::Check, colors.accent, 12.))
            } else {
                self.icon.map(|icon| (icon, ink, 14.))
            };
            if let Some((icon, color, size)) = icon {
                let center = pos2(rect.left() + pad.x + 7., middle);
                icon.paint(
                    &row,
                    Rect::from_center_size(center, Vec2::splat(size)),
                    color,
                );
            }
            let start = pos2(rect.left() + pad.x + mark, middle - tall / 2.);
            if let Some(note) = note {
                note.paint(&row, start + vec2(0., words.height()));
            }
            if let Some(detail) = detail {
                let at = pos2(rect.right() - pad.x - detail.width(), middle);
                let half = detail.height() / 2.;
                detail.paint(&row, at - vec2(0., half));
            }
            words.paint(&row, start);
        }
        let response = if self.detail.is_empty() {
            response
        } else {
            response.on_hover_text(self.detail)
        };
        let chosen = response.clicked();
        if chosen && !self.stays {
            ui.close();
        }
        chosen
    }
}

/// The name of a part of the list.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let color = palette(ui.visuals()).muted;
    let room = ui.available_width() - 20.;
    let words = Passage::new(ui, text, crate::theme::semibold(11.), color, 15., room);
    let width = if ui.is_sizing_pass() {
        words.width().ceil() + 20.
    } else {
        ui.available_width()
    };
    let (id, rect) = ui.allocate_space(vec2(width, words.height() + 8.));
    words.show(ui, rect.min + vec2(10., 5.), id);
}

/// A line between two parts of the list.
pub fn menu_divider(ui: &mut Ui) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width().min(WIDTH.0), 11.));
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    let across = ui.max_rect().x_range().shrink(2.);
    ui.painter().hline(across, rect.center().y, line);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use egui::{Context, Event, Pos2, RawInput};

    struct Screen {
        ctx: Context,
        chosen: Vec<&'static str>,
        open: bool,
    }

    impl Screen {
        fn frame(&mut self, events: Vec<Event>) {
            let size = Rect::from_min_size(Pos2::ZERO, vec2(500., 400.));
            let input = RawInput {
                screen_rect: Some(size),
                events,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let button = ui.button("Options");
                    if ui.memory(|memory| memory.focused().is_none()) {
                        button.request_focus();
                    }
                    let shown = menu(&button, |ui| {
                        for label in ["First", "Second"] {
                            if MenuItem::new(label).show(ui, true) {
                                self.chosen.push(label);
                            }
                        }
                        MenuItem::new("Off").show(ui, false);
                    });
                    self.open = shown.is_some();
                });
            });
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
            self.frame(vec![]);
        }
    }

    #[test]
    fn the_keys_open_walk_choose_and_leave_a_menu() {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let mut screen = Screen {
            ctx,
            chosen: Vec::new(),
            open: false,
        };
        screen.frame(vec![]);
        screen.frame(vec![]);
        screen.key(Key::Enter);
        assert!(screen.open);
        screen.key(Key::ArrowDown);
        screen.key(Key::Enter);
        assert_eq!(screen.chosen, ["Second"]);
        assert!(!screen.open);
        screen.chosen.clear();
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        screen.key(Key::Enter);
        // A disabled row is skipped, so the list starts again at its top.
        screen.key(Key::ArrowUp);
        screen.key(Key::ArrowDown);
        screen.key(Key::Enter);
        assert_eq!(screen.chosen, ["First"]);
        screen.key(Key::Enter);
        assert!(screen.open);
        screen.key(Key::Escape);
        assert!(!screen.open);
    }
}
