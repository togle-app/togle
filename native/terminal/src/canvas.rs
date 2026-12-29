mod blink;
mod colors;
mod composed;
mod cursor;
mod links;
mod paint;
mod reflow;
mod scrollback;
pub mod search;
mod selection;
mod shapes;
#[cfg(test)]
use crate::Rgb;
use crate::{Frame, terminal_look::TerminalLook, ui::Density};
pub use colors::{has_solid_canvas, pane_background};
pub(crate) use colors::readable;
pub use composed::{draw_composed, words_at};
use egui::{FontId, Pos2, Vec2};
pub use links::LinkAction;
pub use reflow::Reflow;
pub use scrollback::Motion as TouchMotion;
pub use scrollback::{
    Frozen, KeptScreens, OpenScreen, ScreenPlace, Scrollback, TerminalKey, Turn, Viewed, Viewer,
};
pub use selection::Selection;
use std::time::Duration;
use togle_session::{CursorShape, LARGE_TERMINAL_CELLS, TERMINAL_SIDE, TerminalMarks};

/// The size of the letters and the height of their rows.
#[derive(Clone, Copy)]
struct Letters {
    size: f32,
    row: f32,
}

impl Letters {
    /// The size that someone chose for this device.
    fn of(ui: &egui::Ui, density: Density) -> Self {
        let size = TerminalLook::of(ui.ctx()).size(density);
        let row = match density {
            // Small enough that a program gets about as much room as in
            // other terminals.
            Density::Desktop => 15. / 13.,
            Density::Touch => 19. / 15.,
        };
        Self {
            size,
            row: size * row,
        }
    }

    /// Whole pixels, so that all letters and rows are equally far apart.
    fn cell(self, ui: &egui::Ui) -> Vec2 {
        let font = FontId::monospace(self.size);
        let width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
        // A view can be measured before the monospace font is available.
        // Never divide the viewport by an empty glyph advance.
        let width = if width.is_finite() && width > 0. {
            width
        } else {
            self.size * 0.6
        };
        let scale = ui.pixels_per_point();
        (Vec2::new(width, self.row) * scale)
            .round()
            .max(Vec2::splat(1.))
            / scale
    }

    /// The size of a cell when the whole screen fits the room, and how much
    /// smaller that is.
    fn fitted(self, ui: &egui::Ui, frame: &Frame, room: Option<Vec2>) -> (Vec2, f32) {
        let cell = self.cell(ui);
        let cols = frame.rows.first().map_or(0, Vec::len);
        let needs = cell * Vec2::new(cols as f32, frame.rows.len() as f32);
        let Some(room) = room else {
            return (cell, 1.);
        };
        let available = room / needs.max(Vec2::splat(1.));
        let scale = available.min_elem().clamp(0.2, 1.);
        if room.y.is_finite() && available.x < available.y && scale < 1. {
            // An attached console can be much wider than our pane. Use
            // the spare vertical room for legible rows without resizing
            // the owner's terminal or changing its column addresses.
            let rows = available.y.clamp(scale, 1.).min(scale * 1.45);
            let letters = rows.min(scale * 1.16);
            return (cell * Vec2::new(scale, rows), letters);
        }
        (cell * scale, scale)
    }
}

/// Physical cell spacing for this viewer, independent of a shared PTY size.
pub fn desktop_cell(ui: &egui::Ui) -> Vec2 {
    Letters::of(ui, Density::Desktop).cell(ui)
}

/// The columns and rows that fill the rest of a pane on a computer. A host
/// from before large screens takes fewer.
pub fn fit(ui: &egui::Ui, large: bool) -> (u16, u16) {
    let cell = desktop_cell(ui);
    let room = ui.available_size();
    let count = |room: f32, cell: f32| (room / cell).floor().max(0.) as u16;
    let most = if large { TERMINAL_SIDE } else { 150 };
    let cols = count(room.x, cell.x).clamp(20, most);
    let most = if large {
        TERMINAL_SIDE.min((LARGE_TERMINAL_CELLS / u32::from(cols)) as u16)
    } else {
        32
    };
    (cols, count(room.y, cell.y).clamp(8, most))
}

/// egui subtracts the predicted frame duration. Keep a short poll or the
/// last few milliseconds of a lease from becoming a busy redraw loop.
pub fn after(ctx: &egui::Context, wait: Duration) {
    let frame =
        ctx.input(|input| Duration::try_from_secs_f32(input.predicted_dt).unwrap_or_default());
    ctx.request_repaint_after(wait.saturating_add(frame));
}

/// How far up a screen goes that is taller than its room, to keep the cursor
/// in view. A program that hides its cursor keeps its last words in view.
pub fn overflow(ui: &egui::Ui, frame: &Frame, room: f32) -> f32 {
    let row = Letters::of(ui, Density::Desktop).cell(ui).y;
    let used = |cells: &Vec<crate::Cell>| cells.iter().any(|cell| !cell.text.trim().is_empty());
    let last = match frame.cursor {
        Some((_, y)) => usize::from(y),
        None => frame.rows.iter().rposition(used).unwrap_or_default(),
    };
    ((last + 1) as f32 * row - room).max(0.)
}

/// Under a question, show the bottom of the original terminal at normal
/// size, including the status line. Keep the cursor visible if it moved up.
pub fn below_question(ui: &egui::Ui, frame: &Frame, room: f32) -> f32 {
    let height = Letters::of(ui, Density::Desktop).cell(ui).y;
    let offset = (frame.rows.len() as f32 * height - room).max(0.);
    frame
        .cursor
        .map_or(offset, |(_, y)| offset.min(f32::from(y) * height))
}

/// The same when a certain row has to be in view as well.
pub fn reveal(ui: &egui::Ui, up: f32, row: usize, room: f32) -> f32 {
    let height = Letters::of(ui, Density::Desktop).cell(ui).y;
    let (top, bottom) = (row as f32 * height, (row + 1) as f32 * height);
    up.min(top).max(bottom - room)
}

/// A program's screen in a pane of the desktop.
pub struct Grid<'a> {
    pub frame: &'a Frame,
    pub marks: &'a TerminalMarks,
    /// Shrinks a screen that needs more than this.
    pub room: Option<Vec2>,
    pub title: &'a str,
    /// Keys go to this program.
    pub typing: bool,
    pub cursor: CursorShape,
}

impl Grid<'_> {
    /// The size of a cell of this screen.
    pub fn cell(&self, ui: &egui::Ui) -> Vec2 {
        let letters = Letters::of(ui, Density::Desktop);
        letters.fitted(ui, self.frame, self.room).0
    }
}

struct Drawing<'a> {
    frame: &'a Frame,
    density: Density,
    room: Option<Vec2>,
    title: &'a str,
    min_height: f32,
    cursor: CursorShape,
    typing: bool,
}

/// What a person can do with the screen besides reading it.
enum Hands<'a> {
    None,
    Touch(&'a mut Selection),
    Desk {
        selection: &'a mut Selection,
        marks: &'a TerminalMarks,
        /// Unmodified clicks belong to this pane. Mouse drags always mark text.
        local: bool,
        /// The row being edited ahead of confirmation from a remote host.
        preview: Option<usize>,
        /// More choices under Copy selection.
        menu: &'a mut dyn FnMut(&mut egui::Ui),
        link: &'a mut LinkAction,
    },
}

impl Hands<'_> {
    fn selection(&self) -> Option<&Selection> {
        match self {
            Self::None => None,
            Self::Touch(selection) | Self::Desk { selection, .. } => Some(selection),
        }
    }
}

/// The second column of a wide character belongs to the same glyph.
fn wide_tail(row: &[crate::Cell], x: usize) -> bool {
    x > 0
        && row.get(x).is_some_and(|cell| cell.text.is_empty())
        && row[x - 1]
            .text
            .chars()
            .next()
            .is_some_and(|glyph| unicode_width::UnicodeWidthChar::width(glyph) == Some(2))
}

/// Copy and screen readers see the same cells. A concealed wide glyph
/// leaves two spaces, even if the peer sent text for its leading cell.
fn cell_text(row: &[crate::Cell], x: usize) -> &str {
    use togle_session::CellStyle;
    let part = &row[x];
    if part.style.has(CellStyle::HIDDEN) {
        return " ";
    }
    if !part.text.is_empty() {
        return &part.text;
    }
    if x > 0 && !row[x - 1].style.has(CellStyle::HIDDEN) && wide_tail(row, x) {
        ""
    } else {
        " "
    }
}

fn row_text(row: &[crate::Cell], include: impl Fn(usize) -> bool) -> String {
    let mut text = String::with_capacity(row.len());
    for x in (0..row.len()).filter(|&x| include(x)) {
        text.push_str(cell_text(row, x));
    }
    text
}

/// Also returns the web address that a person pressed. `menu` adds choices
/// under Copy selection.
pub fn draw_selectable_terminal(
    ui: &mut egui::Ui,
    grid: &Grid<'_>,
    selection: &mut Selection,
    menu: impl FnMut(&mut egui::Ui),
) -> (egui::Response, Option<String>) {
    draw_terminal_with_pointer(ui, grid, selection, menu, true)
}

/// While the program takes clicks, keep mouse selection, the context
/// menu, clipboard and web links local to the window.
pub fn draw_terminal_with_pointer(
    ui: &mut egui::Ui,
    grid: &Grid<'_>,
    selection: &mut Selection,
    menu: impl FnMut(&mut egui::Ui),
    local: bool,
) -> (egui::Response, Option<String>) {
    let (response, link) = draw_interactive_terminal(ui, grid, selection, menu, local, None);
    (response, link.opened)
}

/// A pane that also forwards mouse reports needs to know which presses
/// belong to a link before the user releases the button.
pub fn draw_interactive_terminal(
    ui: &mut egui::Ui,
    grid: &Grid<'_>,
    selection: &mut Selection,
    mut menu: impl FnMut(&mut egui::Ui),
    local: bool,
    preview: Option<usize>,
) -> (egui::Response, LinkAction) {
    let mut link = LinkAction::default();
    let drawing = Drawing {
        frame: grid.frame,
        density: Density::Desktop,
        room: grid.room,
        title: grid.title,
        min_height: 0.,
        cursor: grid.cursor,
        typing: grid.typing,
    };
    let hands = Hands::Desk {
        selection,
        marks: grid.marks,
        local,
        preview,
        menu: &mut menu,
        link: &mut link,
    };
    let response = drawing.show(ui, hands);
    (response, link)
}

/// As wide as the page, and as high as it needs to be.
fn across(ui: &egui::Ui) -> Vec2 {
    Vec2::new(ui.available_width(), f32::INFINITY)
}

pub fn draw_touch_terminal(
    ui: &mut egui::Ui,
    frame: &Frame,
    selection: Option<&mut Selection>,
    height: f32,
) -> egui::Response {
    let drawing = Drawing::touch(frame, Some(across(ui)), height, false);
    drawing.show(ui, selection.map_or(Hands::None, Hands::Touch))
}

impl<'a> Drawing<'a> {
    fn touch(frame: &'a Frame, room: Option<Vec2>, min_height: f32, typing: bool) -> Self {
        Self {
            frame,
            density: Density::Touch,
            room,
            title: "Terminal",
            min_height,
            cursor: CursorShape::Block,
            typing,
        }
    }

    fn show(self, ui: &mut egui::Ui, mut hands: Hands<'_>) -> egui::Response {
        let frame = self.frame;
        let desk = matches!(hands, Hands::Desk { .. });
        let cols = frame.rows.first().map_or(0, Vec::len);
        let letters = Letters::of(ui, self.density);
        let (cell, scale) = letters.fitted(ui, frame, self.room);
        let font = FontId::monospace(letters.size * scale);
        let grid_width = cell.x * cols as f32;
        let width = if self.room.is_some() {
            ui.available_width().max(grid_width)
        } else {
            grid_width
        };
        let height = (cell.y * frame.rows.len() as f32).max(self.min_height);
        let size = Vec2::new(width, height);
        let sense = if matches!(hands, Hands::None) {
            egui::Sense::click()
        } else {
            egui::Sense::click_and_drag()
        };
        // A notice or history control can appear before the grid while the
        // user types. Keep the input target scoped to the pane, independent of
        // those siblings' positions in the widget list.
        let (rect, response) = if desk {
            let (_, rect) = ui.allocate_space(size);
            let bounds = ui.layout().align_size_within_rect(size, rect);
            (
                bounds,
                ui.interact(rect, ui.make_persistent_id("terminal-grid"), sense),
            )
        } else {
            ui.allocate_exact_size(size, sense)
        };
        if desk && response.has_focus() {
            // Arrow, completion and cancel belong to the program in this pane.
            // Moving keyboard focus here would send the next key to a toolbar.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        tab: true,
                        escape: true,
                    },
                )
            });
        }
        let title = self.title;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, title));
        #[cfg(feature = "terminal-accessibility")]
        describe_terminal(ui, &response, frame, &font, cell);
        let mut link = None;
        if cols != 0 && !frame.rows.is_empty() {
            let index = |point: Pos2| {
                let at = (point - rect.min) / cell;
                let (x, y) = (at.x as usize, at.y as usize);
                // A drag can run past the edge, but padding is never a link
                // or a word at the last column of the screen.
                let inside =
                    at.x >= 0. && at.y >= 0. && frame.rows.get(y).is_some_and(|row| x < row.len());
                (y.min(frame.rows.len() - 1) * cols + x.min(cols - 1), inside)
            };
            link = hands.act(ui, &response, frame, index);
        }
        #[cfg(feature = "window")]
        if let Hands::Desk { selection, .. } = &hands {
            let raw = selection.is_empty() && response.has_focus();
            ui.data_mut(|data| {
                if raw {
                    data.insert_temp(response.id, eframe::RawControlKeys);
                } else {
                    data.remove::<eframe::RawControlKeys>(response.id);
                }
            });
        }
        let selection = hands.selection();
        let selected = |x, y, terminal_selected| {
            terminal_selected || selection.is_some_and(|marked| marked.selected(y * cols + x))
        };
        // On a computer, only the pane with the keyboard has a solid cursor.
        let solid = self.typing
            && ui.is_enabled()
            && (!desk || response.has_focus())
            && ui.input(|input| input.focused);
        // Stabilize only the pixels. The real frame remains the authority for
        // input, selection, accessibility, and the IME.
        let position = cursor::position(ui, &response, frame, title, self.typing, cell);
        let show_cursor = blink::visible(ui, &response, position, rect, cell, solid);
        let style = paint::Style {
            palette: TerminalLook::of(ui.ctx()).palette(ui.visuals()),
            font,
            cell,
            shape: self.cursor,
            solid,
            show_cursor,
        };
        paint::grid(ui, rect, frame, position, &style, selected);
        if let Some(link) = link {
            paint::underline(ui, rect, cols, &style, link.cells);
        }
        response
    }
}

/// Take only the terminal's exact shortcuts. Plain Ctrl+A goes to the program.
fn select_screen(ui: &egui::Ui) -> bool {
    use egui::{Event, Key, Modifiers, Popup};
    if Popup::is_any_open(ui.ctx()) {
        return false;
    }
    ui.input_mut(|input| {
        let before = input.events.len();
        input.events.retain(|event| {
            !matches!(event, Event::Key { key: Key::A, pressed: true, modifiers, .. }
                if modifiers.matches_exact(Modifiers::MAC_CMD)
                    || (!modifiers.mac_cmd && modifiers.matches_exact(Modifiers::CTRL | Modifiers::SHIFT)))
        });
        input.events.len() != before
    })
}

/// The native event loop decides whether Ctrl+C means interrupt using the
/// previous frame. Selection and copy can both happen before the next paint.
/// Only consume the shortcut when this focused grid actually has text marked.
fn take_copy(ui: &egui::Ui) -> bool {
    use egui::{Event, Key};
    ui.input_mut(|input| {
        let before = input.events.len();
        input.events.retain(|event| {
            !matches!(event, Event::Copy)
                && !matches!(event, Event::Key { key: Key::C, pressed: true, modifiers, .. }
                    if modifiers.ctrl && !modifiers.mac_cmd && !modifiers.alt)
        });
        before != input.events.len()
    })
}

impl Hands<'_> {
    /// Marks cells, copies them and opens addresses. Returns the address
    /// under the pointer.
    fn act(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        frame: &Frame,
        index: impl Fn(Pos2) -> (usize, bool),
    ) -> Option<links::Link> {
        let cols = frame.rows.first().map_or(0, Vec::len);
        let (selection, desk, local) = match self {
            Self::None => return None,
            Self::Touch(selection) => (&mut **selection, None, true),
            Self::Desk {
                selection,
                marks,
                local,
                preview,
                menu,
                link,
            } => (
                &mut **selection,
                Some((*marks, menu, link, *preview)),
                *local,
            ),
        };
        let wraps = |marks: &TerminalMarks, row: usize| marks.wrapped.contains(&(row as u16));
        let all = |selection: &mut Selection| selection.start(0, frame.rows.len() * cols - 1);
        let primary = egui::PointerButton::Primary;
        if desk.is_some() && response.enabled() && response.has_focus() && select_screen(ui) {
            all(selection);
        }
        let marked = desk.is_some() && selection.mouse_drag(response, &index);
        let shift = desk.is_some() && ui.input(|input| input.modifiers.shift);
        if !marked
            && response.clicked_by(primary)
            && let Some(point) = response.interact_pointer_pos()
        {
            if desk.is_some() {
                response.request_focus();
            }
            let (at, inside) = index(point);
            if !local || (!inside && desk.is_some() && !shift) {
                // A click back in the program gives Ctrl+C back to it too.
                selection.clear();
            } else if shift {
                selection.begin(at, true);
            } else if let Some((marks, ..)) = &desk {
                let repeated = response.double_clicked() || response.triple_clicked();
                selection.click(frame, at, |row| wraps(marks, row), repeated);
            } else {
                let row = at / cols;
                let first = row * cols;
                let last = first + frame.rows[row].len().saturating_sub(1);
                selection.start(first, last);
            }
        } else if desk.is_none()
            && response.drag_started_by(primary)
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            response.request_focus();
            selection.begin(index(start).0, shift);
        }
        if desk.is_none()
            && (response.dragged_by(primary) || response.drag_stopped_by(primary))
            && let Some(point) = response.interact_pointer_pos()
        {
            selection.end_at(index(point).0);
        }
        let (marks, menu, link, preview) = desk?;
        let copied = response.has_focus() && !selection.is_empty() && take_copy(ui);
        if copied {
            let words = selection.text(frame, |row| wraps(marks, row));
            ui.ctx().copy_text(words);
            if selection.cells.is_none() {
                // Nobody sees it any more. The next Ctrl+C is for the program.
                selection.clear();
            }
        }
        // The look of the terminals can change while the list stays open.
        let popup = egui::Popup::context_menu(response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let selected = crate::ui::show_menu(popup, response, |ui| {
            let copy = crate::ui::MenuItem::new("Copy selection");
            if copy.show(ui, !selection.is_empty()) {
                let words = selection.text(frame, |row| wraps(marks, row));
                ui.ctx().copy_text(words);
            }
            let select = crate::ui::MenuItem::new("Select all on screen").show(ui, true);
            menu(ui);
            select
        });
        if selected == Some(true) {
            all(selection);
            // Restore focus after the popup has finished handling its own keys.
            response.request_focus();
        }
        let hit = |point| {
            let (at, inside) = index(point);
            if shift || !inside {
                return None;
            }
            links::at(frame, marks, at, preview)
        };
        if marked || response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let hovered = link.desktop(response, hit, !marked && !copied && selection.is_empty());
        // A fast drag may look like a click to the windowing backend.
        // Suppress both the program report and any pending link activation.
        link.claimed |= marked;
        hovered
    }
}

#[cfg(feature = "terminal-accessibility")]
fn describe_terminal(
    ui: &egui::Ui,
    response: &egui::Response,
    frame: &Frame,
    font: &FontId,
    cell: Vec2,
) {
    if !ui.is_visible() {
        return;
    }
    let ctx = ui.ctx();
    let enabled = ctx.accesskit_node_builder(response.id, |node| node.set_read_only());
    let visible = response.rect.intersect(ui.clip_rect());
    let cols = frame.rows.first().map_or(0, Vec::len);
    if enabled.is_none() || !visible.is_positive() || cols == 0 {
        return;
    }

    let start = visible.min - response.rect.min;
    let end = visible.max - response.rect.min;
    let start_row = (start.y / cell.y).floor() as usize;
    let end_row = ((end.y / cell.y).ceil() as usize).min(frame.rows.len());
    let start_col = (start.x / cell.x).floor() as usize;
    let end_col = ((end.x / cell.x).ceil() as usize).min(cols);
    if start_row >= end_row || start_col >= end_col {
        return;
    }
    // Only the visible cells belong to assistive technology. Build one
    // buffer, preserving blank rows and gaps left by concealed words.
    let rows = &frame.rows[start_row..end_row];
    let capacity = (end_col - start_col + 1).saturating_mul(rows.len());
    let mut text = String::with_capacity(capacity.min(LARGE_TERMINAL_CELLS as usize));
    for (y, row) in rows.iter().enumerate() {
        if y != 0 {
            text.push('\n');
        }
        let hidden = |part: &crate::Cell| part.style.has(togle_session::CellStyle::HIDDEN);
        let visible = &row[start_col.min(row.len())..end_col.min(row.len())];
        let Some(last) = visible
            .iter()
            .rposition(|part| !hidden(part) && !matches!(part.text.as_str(), "" | " "))
        else {
            continue;
        };
        for x in start_col..=start_col + last {
            text.push_str(cell_text(row, x));
        }
        text.truncate(text.trim_end_matches(' ').len());
    }
    if crate::ui::reader::waits(ctx, response.id, &text) {
        return;
    }
    let galley = ctx.fonts_mut(|fonts| {
        let mut layout = egui::text::LayoutJob::simple(
            text,
            font.clone(),
            egui::Color32::TRANSPARENT,
            f32::INFINITY,
        );
        // As far apart as the letters that a person sees.
        let format = &mut layout.sections[0].format;
        format.extra_letter_spacing = cell.x - fonts.glyph_width(font, 'M');
        format.line_height = Some(cell.y);
        fonts.layout_job(layout)
    });
    let origin =
        response.rect.min + egui::vec2(start_col as f32 * cell.x, start_row as f32 * cell.y);
    let transform = ctx
        .layer_transform_to_global(ui.layer_id())
        .unwrap_or_default()
        * egui::emath::TSTransform::from_translation(origin.to_vec2());
    egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
        ctx,
        response.id,
        None,
        egui::accesskit::Role::Terminal,
        transform,
        &galley,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(text: &str) -> crate::Cell {
        crate::Cell {
            text: text.into(),
            foreground: Rgb(255, 255, 255),
            background: Rgb(0, 0, 0),
            selected: false,
            style: Default::default(),
        }
    }

    #[test]
    fn transient_notices_and_sibling_panes_do_not_move_keyboard_focus() {
        let ctx = egui::Context::default();
        let frame = Frame {
            rows: vec![vec![cell("p")]],
            cursor: None,
            background: Rgb(0, 0, 0),
        };
        let mut selected = None;
        for (pass, order) in [[1, 2], [2, 1], [1, 2]].into_iter().enumerate() {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    for pane in order {
                        let mut ui = ui.new_child(egui::UiBuilder::new().id(("pane", pane)));
                        if pass == 1 {
                            ui.label("Check this terminal");
                        }
                        let grid = Grid {
                            frame: &frame,
                            marks: &TerminalMarks::default(),
                            room: Some(ui.available_size()),
                            title: "CLI",
                            typing: false,
                            cursor: CursorShape::Block,
                        };
                        let selection = &mut Selection::default();
                        let (response, _) =
                            draw_selectable_terminal(&mut ui, &grid, selection, |_| {});
                        if pane == 1 && pass == 0 {
                            selected = Some(response.id);
                            response.request_focus();
                        }
                        assert_eq!(response.has_focus(), pane == 1);
                        assert_eq!(Some(response.id) == selected, pane == 1);
                    }
                });
            });
        }
    }

    /// Draws one pane over and over, as a window does.
    struct Desk {
        ctx: egui::Context,
        frame: Frame,
        marks: TerminalMarks,
        selection: Selection,
        local: bool,
        modifiers: egui::Modifiers,
        opened: Vec<String>,
        chosen: usize,
        cell: Vec2,
    }

    impl Desk {
        fn new(rows: &[&str], width: usize) -> Self {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let row = |text: &&str| {
                let letters = format!("{text:<width$}");
                letters.chars().map(|c| cell(&c.to_string())).collect()
            };
            Self {
                ctx,
                frame: Frame {
                    rows: rows.iter().map(row).collect(),
                    cursor: None,
                    background: Rgb(0, 0, 0),
                },
                marks: TerminalMarks::default(),
                selection: Selection::default(),
                local: true,
                modifiers: egui::Modifiers::NONE,
                opened: Vec::new(),
                chosen: 0,
                cell: Vec2::ZERO,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::splat(600.))),
                events,
                modifiers: self.modifiers,
                ..Default::default()
            };
            let (frame, marks) = (&self.frame, &self.marks);
            let (selection, opened) = (&mut self.selection, &mut self.opened);
            let (chosen, cell) = (&mut self.chosen, &mut self.cell);
            self.ctx.run(input, |ctx| {
                let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
                panel.show(ctx, |ui| {
                    let grid = Grid {
                        frame,
                        marks,
                        room: Some(ui.available_size()),
                        title: "CLI",
                        typing: true,
                        cursor: CursorShape::Block,
                    };
                    *cell = grid.cell(ui);
                    let menu = |ui: &mut egui::Ui| {
                        if crate::ui::MenuItem::new("Paste").show(ui, true) {
                            *chosen += 1;
                        }
                    };
                    let (response, link) =
                        draw_terminal_with_pointer(ui, &grid, selection, menu, self.local);
                    if response.clicked() {
                        response.request_focus();
                    }
                    opened.extend(link);
                });
            })
        }

        /// The middle of a cell.
        fn at(&self, row: usize, col: usize) -> Pos2 {
            (self.cell * Vec2::new(col as f32 + 0.5, row as f32 + 0.5)).to_pos2()
        }

        fn button(at: Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
            egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Default::default(),
            }
        }

        fn click(&mut self, at: Pos2, button: egui::PointerButton) {
            self.frame(vec![
                egui::Event::PointerMoved(at),
                Self::button(at, button, true),
            ]);
            self.frame(vec![Self::button(at, button, false)]);
        }

        fn copied(output: &egui::FullOutput) -> Option<&str> {
            let mut commands = output.platform_output.commands.iter();
            commands.find_map(|command| match command {
                egui::OutputCommand::CopyText(words) => Some(words.as_str()),
                _ => None,
            })
        }
    }

    #[test]
    fn words_can_be_copied_while_the_program_prints() {
        use egui::PointerButton::Primary;
        let mut desk = Desk::new(&["one", "two words", "three", ""], 12);
        desk.frame(vec![]);
        let (from, to) = (desk.at(1, 0), desk.at(1, 8));
        desk.frame(vec![
            egui::Event::PointerMoved(from),
            Desk::button(from, Primary, true),
        ]);
        desk.frame(vec![egui::Event::PointerMoved(to)]);
        desk.frame(vec![Desk::button(to, Primary, false)]);
        // The screen moves up twice before the person copies.
        for rows in [
            ["two words", "three", "four", ""],
            ["five", "six", "seven", ""],
        ] {
            let next = Desk::new(&rows, 12).frame;
            desk.selection.follow(&desk.frame, &next, |_| false);
            desk.frame = next;
            desk.frame(vec![]);
        }
        assert!(desk.selection.cells.is_none());
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(Desk::copied(&output), Some("two words"));
        // The next Ctrl+C belongs to the program again.
        assert!(desk.selection.is_empty());
    }

    #[test]
    fn clicks_select_a_path_then_the_whole_wrapped_command() {
        use egui::PointerButton::Primary;
        let mut desk = Desk::new(&["echo src/mai", "n.rs -q", "other output"], 12);
        desk.marks.wrapped.push(0);
        desk.frame(vec![]);
        let at = desk.at(1, 1);
        desk.click(at, Primary);
        assert!(desk.selection.is_empty());
        desk.click(at, Primary);
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(Desk::copied(&output), Some("src/main.rs"));
        desk.click(at, Primary);
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(Desk::copied(&output), Some("echo src/main.rs -q"));
        // A fast click elsewhere starts a new gesture.
        desk.click(desk.at(2, 2), Primary);
        assert!(desk.selection.is_empty());
    }

    #[test]
    fn shift_extends_from_the_first_click_without_opening_a_link() {
        use egui::PointerButton::Primary;
        let mut desk = Desk::new(&["see https://example.test now"], 32);
        desk.frame(vec![]);
        desk.click(desk.at(0, 0), Primary);
        desk.modifiers = egui::Modifiers::SHIFT;
        desk.click(desk.at(0, 23), Primary);
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(Desk::copied(&output), Some("see https://example.test"));
        assert!(desk.opened.is_empty());
        desk.click(desk.at(0, 2), Primary);
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(Desk::copied(&output), Some("see"));
    }

    #[test]
    fn select_screen_shortcuts_belong_only_to_the_focused_terminal() {
        use egui::{Event, Key, Modifiers as M, PointerButton};
        let mut desk = Desk::new(&["a", "b"], 8);
        let press = |desk: &mut Desk, modifiers| {
            desk.frame(vec![Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                modifiers,
                repeat: false,
            }]);
            desk.ctx.input(|input| input.key_pressed(Key::A))
        };
        let ctrl = M::CTRL | M::COMMAND;
        assert!(press(&mut desk, ctrl | M::SHIFT));
        assert!(desk.selection.is_empty());
        desk.click(desk.at(0, 0), PointerButton::Primary);
        assert!(press(&mut desk, ctrl));
        assert!(press(&mut desk, ctrl | M::SHIFT | M::ALT));
        assert!(desk.selection.is_empty());
        for keys in [ctrl | M::SHIFT, M::MAC_CMD | M::COMMAND] {
            assert!(!press(&mut desk, keys));
            let output = desk.frame(vec![Event::Copy]);
            assert_eq!(Desk::copied(&output), Some("a\nb"));
            desk.selection.clear();
        }
        desk.click(desk.at(0, 2), PointerButton::Secondary);
        assert!(press(&mut desk, ctrl | M::SHIFT));
        assert!(desk.selection.is_empty());
    }

    #[test]
    fn a_program_taking_the_pointer_still_offers_local_copy_actions() {
        use egui::PointerButton::{Primary, Secondary};
        let mut desk = Desk::new(&["https://example.test", "next line"], 22);
        desk.local = false;
        desk.frame(vec![]);
        let at = desk.at(0, 2);
        desk.click(at, Primary);
        desk.click(at, Primary);
        assert_eq!(desk.opened, ["https://example.test/"]);
        assert!(desk.selection.is_empty());
        desk.click(at, Secondary);
        desk.frame(vec![]);
        desk.click(at + Vec2::new(40., 6. + 34. + 17.), Primary);
        assert_eq!(desk.selection.cells, Some((0, 43)));
        let output = desk.frame(vec![egui::Event::Copy]);
        assert_eq!(
            Desk::copied(&output),
            Some("https://example.test\nnext line")
        );
    }

    #[test]
    fn a_repaint_cannot_redirect_a_link_after_pointer_down() {
        use egui::PointerButton::Primary;
        let mut desk = Desk::new(&["Docs"], 22);
        desk.marks.links.push(togle_session::TerminalLink {
            row: 0,
            from: 0,
            to: 4,
            url: "https://first.test".into(),
        });
        desk.frame(vec![]);
        let at = desk.at(0, 2);
        desk.frame(vec![
            egui::Event::PointerMoved(at),
            Desk::button(at, Primary, true),
        ]);
        desk.marks.links[0].url = "https://second.test".into();
        desk.frame(vec![Desk::button(at, Primary, false)]);
        assert!(desk.opened.is_empty());
    }

    #[test]
    fn padding_after_a_link_is_not_the_last_cell() {
        use egui::PointerButton::Primary;
        let mut desk = Desk::new(&["https://example.test"], 20);
        desk.frame(vec![]);
        desk.click(desk.at(0, 35), Primary);
        assert!(desk.opened.is_empty());
        desk.click(desk.at(0, 19), Primary);
        assert_eq!(desk.opened, ["https://example.test/"]);
    }

    #[test]
    fn a_press_opens_an_address_and_the_menu_has_more_choices() {
        use egui::PointerButton::{Primary, Secondary};
        let mut desk = Desk::new(&["go to https://example.test/a now"], 34);
        desk.frame(vec![]);
        desk.click(desk.at(0, 2), Primary);
        assert!(desk.opened.is_empty());
        desk.click(desk.at(0, 12), Primary);
        assert_eq!(desk.opened, ["https://example.test/a"]);

        let at = desk.at(0, 2);
        desk.click(at, Secondary);
        desk.frame(vec![]);
        // Paste follows Copy selection and Select all on screen.
        let paste = at + Vec2::new(40., 6. + 2. * 34. + 17.);
        desk.click(paste, Primary);
        assert_eq!(desk.chosen, 1);
    }

    #[test]
    fn a_missing_font_still_gives_a_usable_terminal_grid() {
        let ctx = egui::Context::default();
        ctx.set_fonts(egui::FontDefinitions::empty());
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for density in [Density::Touch, Density::Desktop] {
                    let cell = Letters::of(ui, density).cell(ui);
                    assert!(cell.is_finite() && cell.min_elem() >= 1.);
                    assert!((20.0..100.0).contains(&(360. / cell.x)));
                }
            });
        });
    }

    #[test]
    fn a_pane_offers_as_many_cells_as_its_host_can_take() {
        let ctx = egui::Context::default();
        let mut fits = Vec::new();
        for (width, height) in [(3840., 2100.), (700., 640.), (40., 10.)] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(width, height),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
                panel.show(ctx, |ui| fits.push((fit(ui, true), fit(ui, false))));
            });
        }
        let (large, before) = fits[0];
        assert!(large.0 > 450 && large.1 == 140, "{large:?}");
        assert_eq!(before, (150, 32));
        let (pane, _) = fits[1];
        assert!((85..95).contains(&pane.0) && pane.1 == 42, "{pane:?}");
        assert_eq!(fits[2], ((20, 8), (20, 8)));
    }

    #[test]
    fn copying_concealed_cells_keeps_the_columns_but_never_their_contents() {
        let mut row = ["A", "private", "雪", "", "B", "雪", "", "C"].map(cell);
        row[1].style.flags = togle_session::CellStyle::HIDDEN;
        row[2].style.flags = togle_session::CellStyle::HIDDEN;
        assert_eq!(row_text(&row, |_| true), "A   B雪C");
        assert_eq!(row_text(&row, |x| (3..=4).contains(&x)), " B");
    }

    #[test]
    fn copies_wrapped_rows_and_wide_cells_without_adding_line_breaks() {
        let row = |glyphs: &[&str]| glyphs.iter().map(|text| cell(text)).collect();
        let frame = Frame {
            rows: vec![
                row(&["中", "", " "]),
                row(&["e\u{301}", " ", " "]),
                row(&["n", "e", "x"]),
                row(&["t"]),
            ],
            cursor: None,
            background: Rgb(0, 0, 0),
        };
        let mut selection = Selection::default();
        selection.start(9, 0);
        assert_eq!(selection.text(&frame, |y| y % 2 == 0), "中 e\u{301}\nnext");
        assert_eq!(selection.text(&frame, |_| false), "中\ne\u{301}\nnex\nt");
    }

    #[cfg(feature = "terminal-accessibility")]
    #[test]
    fn desktop_terminal_exposes_visible_text_and_can_be_focused() {
        use egui::accesskit::{Action, Role};

        let frame = Frame {
            rows: vec![
                vec![cell("中"), cell(""), cell("a")],
                vec![cell("e\u{301}"), cell("t"), cell(" ")],
                vec![cell("h"), cell("i"), cell("d")],
            ],
            cursor: None,
            background: Rgb(0, 0, 0),
        };
        for (left, right, expected) in [(0.0, 1.75, "中\ne\u{301}t"), (1.25, 2.75, "a\nt")] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let cell = Letters::of(ui, Density::Desktop).cell(ui);
                    ui.set_clip_rect(egui::Rect::from_min_size(
                        ui.cursor().min + egui::vec2(left * cell.x, 0.0),
                        egui::vec2((right - left) * cell.x, 2. * cell.y),
                    ));
                    let grid = Grid {
                        frame: &frame,
                        marks: &TerminalMarks::default(),
                        room: None,
                        title: "Project shell 1",
                        typing: false,
                        cursor: CursorShape::Block,
                    };
                    draw_selectable_terminal(ui, &grid, &mut Selection::default(), |_| {});
                });
            });
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            let terminal = nodes.iter().find(|(_, node)| node.role() == Role::Terminal);
            let (_, terminal) = terminal.expect("Terminal accessibility node");
            assert_eq!(terminal.label(), Some("Project shell 1"));
            assert!(terminal.is_read_only());
            assert!(terminal.supports_action(Action::Focus));
            assert!(!terminal.supports_action(Action::SetValue));
            let text: String = terminal
                .children()
                .iter()
                .map(|id| &nodes.iter().find(|(child, _)| child == id).unwrap().1)
                .map(|node| {
                    assert_eq!(node.role(), Role::TextRun);
                    node.value().unwrap()
                })
                .collect();
            assert_eq!(text, expected);
        }
    }

    #[cfg(feature = "terminal-accessibility")]
    #[test]
    fn accessible_terminal_omits_concealed_and_offscreen_cells_in_ragged_rows() {
        let hidden = |text| {
            let mut concealed = cell(text);
            concealed.style.flags = togle_session::CellStyle::HIDDEN;
            concealed
        };
        let frame = Frame {
            rows: vec![
                vec![cell("above"); 8],
                vec![
                    cell("left"),
                    cell("A"),
                    hidden("secret"),
                    cell("B"),
                    cell(""),
                    hidden("trailing"),
                    cell("right"),
                ],
                vec![],
                vec![cell("left"), cell("雪"), cell(""), cell("C")],
                vec![cell("left"), cell("D"), hidden("雪"), cell(""), cell("E")],
                vec![cell("below"); 8],
            ],
            cursor: None,
            background: Rgb::default(),
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let size = Letters::of(ui, Density::Touch).cell(ui);
                ui.set_clip_rect(egui::Rect::from_min_size(
                    ui.cursor().min + size,
                    size * egui::vec2(5., 4.),
                ));
                Drawing::touch(&frame, None, 0., false).show(ui, Hands::None);
            });
        });
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let terminal = nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::Terminal)
            .unwrap();
        let words = terminal
            .1
            .children()
            .iter()
            .map(|id| {
                nodes
                    .iter()
                    .find(|(child, _)| child == id)
                    .unwrap()
                    .1
                    .value()
                    .unwrap()
            })
            .collect::<String>();
        assert_eq!(words, "A B\n\n雪C\nD  E");

        let hidden = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_invisible();
                Drawing::touch(&frame, None, 0., false).show(ui, Hands::None);
            });
        });
        let nodes = hidden.platform_output.accesskit_update.unwrap().nodes;
        assert!(
            nodes
                .iter()
                .all(|(_, node)| node.role() != egui::accesskit::Role::TextRun)
        );
    }

    #[cfg(feature = "terminal-accessibility")]
    #[test]
    fn mobile_terminal_and_touch_selection_expose_read_only_text() {
        use egui::accesskit::{Action, Role};

        let frame = Frame {
            rows: vec![vec![cell("x"), cell("y")]],
            cursor: None,
            background: Rgb(0, 0, 0),
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(
                    draw_touch_terminal(ui, &frame, None, 0.)
                        .sense
                        .senses_click()
                );
                draw_touch_terminal(ui, &frame, Some(&mut Selection::default()), 0.);
            });
        });
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let terminals = nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Terminal)
            .collect::<Vec<_>>();
        assert_eq!(terminals.len(), 2);
        for (_, terminal) in terminals {
            assert_eq!(terminal.label(), Some("Terminal"));
            assert!(terminal.is_read_only());
            assert!(terminal.supports_action(Action::Click));
            assert!(!terminal.supports_action(Action::SetValue));
            let (_, row) = nodes
                .iter()
                .find(|(id, _)| terminal.children().contains(id))
                .unwrap();
            assert_eq!(row.value(), Some("xy"));
        }
    }
}
