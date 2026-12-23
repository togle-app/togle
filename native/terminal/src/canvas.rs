mod colors;
mod paint;
mod reflow;
use crate::Frame;
#[cfg(test)]
use crate::Rgb;
use egui::{FontId, Pos2, Vec2};
pub use reflow::Reflow;

pub use crate::ui::draw_chat_header;

pub fn draw_terminal(ui: &mut egui::Ui, frame: &Frame, fit_width: bool) -> egui::Response {
    draw(ui, frame, fit_width, None, "Terminal", 0.0)
}

#[derive(Default)]
pub struct Selection {
    cells: Option<(usize, usize)>,
}

impl Selection {
    pub fn clear(&mut self) {
        self.cells = None;
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_none()
    }

    fn selected(&self, index: usize) -> bool {
        self.cells
            .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&index))
    }

    pub fn text(&self, frame: &Frame, continues: impl Fn(usize) -> bool) -> String {
        let cols = frame.rows.first().map_or(0, Vec::len);
        let Some((a, b)) = self.cells.filter(|_| cols > 0) else {
            return String::new();
        };
        let last_row = a.max(b) / cols;
        let mut output = String::new();
        for (y, row) in frame.rows.iter().enumerate() {
            if !(a.min(b) / cols..=last_row).contains(&y) {
                continue;
            }
            let line = row_text(row, |x| self.selected(y * cols + x));
            if continues(y) && y < last_row {
                output.push_str(&line);
            } else {
                output.push_str(line.trim_end_matches(' '));
                if y < last_row {
                    output.push('\n');
                }
            }
        }
        output
    }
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

pub fn draw_selectable_terminal(
    ui: &mut egui::Ui,
    frame: &Frame,
    fit_width: bool,
    selection: &mut Selection,
    title: &str,
) -> egui::Response {
    draw(ui, frame, fit_width, Some((selection, false)), title, 0.0)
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
    draw(
        ui,
        frame,
        true,
        selection.map(|sel| (sel, true)),
        "Terminal",
        height,
    )
}

fn draw(
    ui: &mut egui::Ui,
    frame: &Frame,
    fit_width: bool,
    selection: Option<(&mut Selection, bool)>,
    title: &str,
    min_height: f32,
) -> egui::Response {
    let cols = frame.rows.first().map_or(0, Vec::len);
    let mut font = FontId::monospace(15.0);
    let width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let scale = if fit_width && cols > 0 {
        (ui.available_width() / (width * cols as f32)).clamp(0.2, 1.0)
    } else {
        1.0
    };
    font.size *= scale;
    let cell = Vec2::new(width * scale, 19.0 * scale);
    let grid_width = cell.x * cols as f32;
    let width = if fit_width {
        ui.available_width().max(grid_width)
    } else {
        grid_width
    };
    let size = Vec2::new(width, (cell.y * frame.rows.len() as f32).max(min_height));
    let sense = if selection.is_some() {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    // A notice or history control can appear before the grid while the
    // user types. Keep the input target scoped to the pane, independent of
    // those siblings' positions in the widget list.
    let (rect, response) = if matches!(selection, Some((_, false))) {
        let (_, rect) = ui.allocate_space(size);
        let bounds = ui.layout().align_size_within_rect(size, rect);
        (
            bounds,
            ui.interact(rect, ui.make_persistent_id("terminal-grid"), sense),
        )
    } else {
        ui.allocate_exact_size(size, sense)
    };
    if matches!(selection, Some((_, false))) && response.has_focus() {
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
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, title));
    #[cfg(feature = "terminal-accessibility")]
    describe_terminal(ui, &response, frame, &font, cell);
    let mut copied = false;
    if let Some((selection, false)) = selection.as_ref()
        && response.has_focus()
        && ui.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy))
        })
        && selection.cells.is_some()
        && cols > 0
    {
        ui.ctx().copy_text(selection.text(frame, |_| false));
        copied = true;
    }
    let mut selection = selection;
    if let Some((selection, touch)) = &mut selection
        && cols != 0
        && !frame.rows.is_empty()
    {
        let index = |point: Pos2| {
            let x = ((point.x - rect.left()) / cell.x).floor() as usize;
            let y = ((point.y - rect.top()) / cell.y).floor() as usize;
            y.min(frame.rows.len() - 1) * cols + x.min(cols - 1)
        };
        if response.clicked() && !copied {
            if *touch && let Some(point) = response.interact_pointer_pos() {
                let row = index(point) / cols;
                let first = row * cols;
                let last = first + frame.rows[row].len().saturating_sub(1);
                selection.cells = Some((first, last));
            } else {
                selection.clear();
            }
        } else if response.drag_started()
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            response.request_focus();
            selection.cells = Some((index(start), index(start)));
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(point) = response.interact_pointer_pos()
            && let Some((_, last)) = &mut selection.cells
        {
            *last = index(point);
        }
        if !*touch {
            crate::ui::show_menu(egui::Popup::context_menu(&response), &response, |ui| {
                let copy = crate::ui::MenuItem::new("Copy selection");
                if copy.show(ui, !selection.is_empty()) {
                    ui.ctx().copy_text(selection.text(frame, |_| false));
                }
            });
        }
    }
    #[cfg(feature = "window")]
    if let Some((selection, false)) = selection.as_ref() {
        let focused = response.has_focus();
        ui.data_mut(|data| {
            if selection.is_empty() && focused {
                data.insert_temp(response.id, eframe::RawControlKeys);
            } else {
                data.remove::<eframe::RawControlKeys>(response.id);
            }
        });
    }
    let selected = |x, y, terminal_selected| {
        terminal_selected
            || selection
                .as_ref()
                .is_some_and(|(selection, _)| selection.selected(y * cols + x))
    };
    paint::grid(ui, rect, frame, &font, cell, selected);
    response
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
    layout.sections[0].format.line_height = Some(cell.y);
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
                        let response = draw_selectable_terminal(
                            &mut ui,
                            &frame,
                            true,
                            &mut Selection::default(),
                            "CLI",
                        );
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
        let selection = Selection {
            cells: Some((9, 0)),
        };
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
                    let cell_width =
                        ui.fonts_mut(|fonts| fonts.glyph_width(&FontId::monospace(15.0), 'M'));
                    ui.set_clip_rect(egui::Rect::from_min_size(
                        ui.cursor().min + egui::vec2(left * cell_width, 0.0),
                        egui::vec2((right - left) * cell_width, 38.0),
                    ));
                    draw_selectable_terminal(
                        ui,
                        &frame,
                        false,
                        &mut Selection::default(),
                        "Project shell 1",
                    );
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
