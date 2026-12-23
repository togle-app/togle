mod colors;
mod links;
mod paint;
mod reflow;
mod scrollback;
mod selection;
mod shapes;
#[cfg(test)]
use crate::Rgb;
use crate::{Frame, terminal_look::TerminalLook, ui::Density};
pub(crate) use colors::readable;
use egui::{FontId, Pos2, Vec2};
pub use reflow::Reflow;
pub use scrollback::{
    Frozen, KeptScreens, OpenScreen, ScreenPlace, Scrollback, TerminalKey, Turn, Viewed, Viewer,
};
pub use selection::Selection;
use togle_session::{CursorShape, LARGE_TERMINAL_CELLS, TERMINAL_SIDE, TerminalMarks};

pub use crate::ui::draw_chat_header;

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
        let scale = ui.pixels_per_point();
        (Vec2::new(width, self.row) * scale).round() / scale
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

/// The columns and rows that fill the rest of a pane on a computer. A host
/// from before large screens takes fewer.
pub fn fit(ui: &egui::Ui, large: bool) -> (u16, u16) {
    let cell = Letters::of(ui, Density::Desktop).cell(ui);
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
        /// More choices under Copy selection.
        menu: &'a mut dyn FnMut(&mut egui::Ui),
        /// The address that was pressed.
        opened: &'a mut Option<String>,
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

pub fn draw_terminal(ui: &mut egui::Ui, frame: &Frame, fit_width: bool) -> egui::Response {
    let room = fit_width.then(|| across(ui));
    Drawing::touch(frame, room, 0.).show(ui, Hands::None)
}

fn row_text(row: &[crate::Cell], include: impl Fn(usize) -> bool) -> String {
    let mut text = String::new();
    for (x, cell) in row.iter().enumerate().filter(|(x, _)| include(*x)) {
        if cell.text.is_empty()
            && !row[..x].last().is_some_and(|previous| {
                previous
                    .text
                    .chars()
                    .next()
                    .is_some_and(|glyph| unicode_width::UnicodeWidthChar::width(glyph) == Some(2))
            })
        {
            text.push(' ');
        } else {
            text.push_str(&cell.text);
        }
    }
    text
}

/// Also returns the web address that a person pressed. `menu` adds choices
/// under Copy selection.
pub fn draw_selectable_terminal(
    ui: &mut egui::Ui,
    grid: &Grid<'_>,
    selection: &mut Selection,
    mut menu: impl FnMut(&mut egui::Ui),
) -> (egui::Response, Option<String>) {
    let mut opened = None;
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
        menu: &mut menu,
        opened: &mut opened,
    };
    let response = drawing.show(ui, hands);
    if grid.typing && response.has_focus() {
        words_at_cursor(ui, grid, response.rect);
    }
    (response, opened)
}

/// Where the system shows the words that a person is still composing.
fn words_at_cursor(ui: &egui::Ui, grid: &Grid<'_>, rect: egui::Rect) {
    let Some((x, y)) = grid.frame.cursor else {
        return;
    };
    let cell = grid.cell(ui);
    let place = rect.min + Vec2::new(f32::from(x), f32::from(y)) * cell;
    ui.ctx().output_mut(|output| {
        output.ime = Some(egui::output::IMEOutput {
            rect,
            cursor_rect: egui::Rect::from_min_size(place, Vec2::new(1., cell.y)),
        });
    });
}

/// As wide as the page, and as high as it needs to be.
fn across(ui: &egui::Ui) -> Vec2 {
    Vec2::new(ui.available_width(), f32::INFINITY)
}

pub fn draw_touch_selection(ui: &mut egui::Ui, frame: &Frame, selection: &mut Selection) {
    draw_touch_terminal(ui, frame, Some(selection), 0.0);
}

pub fn draw_touch_terminal(
    ui: &mut egui::Ui,
    frame: &Frame,
    selection: Option<&mut Selection>,
    height: f32,
) -> egui::Response {
    let drawing = Drawing::touch(frame, Some(across(ui)), height);
    drawing.show(ui, selection.map_or(Hands::None, Hands::Touch))
}

impl<'a> Drawing<'a> {
    fn touch(frame: &'a Frame, room: Option<Vec2>, min_height: f32) -> Self {
        Self {
            frame,
            density: Density::Touch,
            room,
            title: "Terminal",
            min_height,
            cursor: CursorShape::Block,
            typing: true,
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
                let x = ((point.x - rect.left()) / cell.x).floor() as usize;
                let y = ((point.y - rect.top()) / cell.y).floor() as usize;
                y.min(frame.rows.len() - 1) * cols + x.min(cols - 1)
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
        let here = !desk || (response.has_focus() && ui.input(|input| input.focused));
        let style = paint::Style {
            palette: TerminalLook::of(ui.ctx()).palette(ui.visuals()),
            font,
            cell,
            shape: self.cursor,
            solid: self.typing && here,
        };
        paint::grid(ui, rect, frame, &style, selected);
        if let Some(link) = link {
            paint::underline(ui, rect, cols, &style, link.cells);
        }
        response
    }
}

impl Hands<'_> {
    /// Marks cells, copies them and opens addresses. Returns the address
    /// under the pointer.
    fn act(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        frame: &Frame,
        index: impl Fn(Pos2) -> usize,
    ) -> Option<links::Link> {
        let cols = frame.rows.first().map_or(0, Vec::len);
        let (selection, desk) = match self {
            Self::None => return None,
            Self::Touch(selection) => (&mut **selection, None),
            Self::Desk {
                selection,
                marks,
                menu,
                opened,
            } => (&mut **selection, Some((*marks, menu, opened))),
        };
        let wraps = |marks: &TerminalMarks, row: usize| marks.wrapped.contains(&(row as u16));
        let mut copied = false;
        if let Some((marks, ..)) = &desk
            && response.has_focus()
            && !selection.is_empty()
            && ui.input(|input| {
                let mut events = input.events.iter();
                events.any(|event| matches!(event, egui::Event::Copy))
            })
        {
            let words = selection.text(frame, |row| wraps(marks, row));
            ui.ctx().copy_text(words);
            copied = true;
            if selection.cells.is_none() {
                // Nobody sees it any more. The next Ctrl+C is for the program.
                selection.clear();
            }
        }
        if response.clicked() && !copied {
            if desk.is_none()
                && let Some(point) = response.interact_pointer_pos()
            {
                let row = index(point) / cols;
                let first = row * cols;
                let last = first + frame.rows[row].len().saturating_sub(1);
                selection.start(first, last);
            } else {
                selection.clear();
            }
        } else if response.drag_started()
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            response.request_focus();
            selection.start(index(start), index(start));
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(point) = response.interact_pointer_pos()
        {
            selection.end_at(index(point));
        }
        let (marks, menu, opened) = desk?;
        // The look of the terminals can change while the list stays open.
        let popup = egui::Popup::context_menu(response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        crate::ui::show_menu(popup, response, |ui| {
            let copy = crate::ui::MenuItem::new("Copy selection");
            if copy.show(ui, !selection.is_empty()) {
                let words = selection.text(frame, |row| wraps(marks, row));
                ui.ctx().copy_text(words);
            }
            menu(ui);
        });
        let point = response.hover_pos().filter(|_| !response.dragged())?;
        let link = links::at(frame, marks, index(point))?;
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            **opened = Some(link.url.to_string());
        }
        Some(link)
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
    let columns = start_col..end_col;
    let text = frame.rows[start_row..end_row]
        .iter()
        .map(|row| {
            let mut line = row_text(row, |col| columns.contains(&col));
            line.truncate(line.trim_end_matches(' ').len());
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut layout = egui::text::LayoutJob::simple(
        text,
        font.clone(),
        egui::Color32::TRANSPARENT,
        f32::INFINITY,
    );
    // As far apart as the letters that a person sees.
    let advance = ctx.fonts_mut(|fonts| fonts.glyph_width(font, 'M'));
    let format = &mut layout.sections[0].format;
    format.extra_letter_spacing = cell.x - advance;
    format.line_height = Some(cell.y);
    let galley = ctx.fonts_mut(|fonts| fonts.layout_job(layout));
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
                opened: Vec::new(),
                chosen: 0,
                cell: Vec2::ZERO,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::splat(600.))),
                events,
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
                    let (_, link) = draw_selectable_terminal(ui, &grid, selection, |ui| {
                        if crate::ui::MenuItem::new("Paste").show(ui, true) {
                            *chosen += 1;
                        }
                    });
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
        // Copy selection is off, so Paste is the second row of the list.
        let paste = at + Vec2::new(40., 6. + 34. + 17.);
        desk.click(paste, Primary);
        assert_eq!(desk.chosen, 1);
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
                assert!(draw_terminal(ui, &frame, true).sense.senses_click());
                draw_touch_selection(ui, &frame, &mut Selection::default());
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
