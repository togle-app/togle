use crate::{Frame, Rgb};
use egui::{Color32, FontId, Pos2, Rect, Vec2};

pub fn draw_chat_header(ui: &egui::Ui, viewport: Rect, prompts: &[(Rect, &str)], author: &str) {
    let index = prompts.partition_point(|(rect, _)| rect.top() <= viewport.top());
    let Some((rect, text)) = index.checked_sub(1).and_then(|last| prompts.get(last)) else {
        return;
    };
    if rect.bottom() >= viewport.top() {
        return;
    }
    let next = prompts
        .get(index)
        .map_or(viewport.bottom(), |(rect, _)| rect.top());
    let height = 26.0;
    let header = Rect::from_min_size(
        egui::pos2(viewport.left(), viewport.top().min(next - height)),
        egui::vec2(viewport.width(), height),
    );
    let painter = ui.painter().with_clip_rect(viewport);
    painter.rect_filled(header, 5, ui.visuals().widgets.inactive.bg_fill);
    let title = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let color = ui.visuals().text_color();
    let mut job = egui::text::LayoutJob::simple(
        format!("{author}  {title}"),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
        (header.width() - 16.0).max(1.0),
    );
    job.wrap.max_rows = 1;
    painter.galley(
        header.left_top() + egui::vec2(8.0, 4.0),
        painter.layout_job(job),
        color,
    );
}

pub fn draw_receipt(ui: &mut egui::Ui, delivered: bool) {
    let width = if delivered { 18.0 } else { 12.0 };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
    let label = if delivered {
        "Delivered to agent"
    } else {
        "Received by host"
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, label));
    response.on_hover_text(label);
    let stroke = egui::Stroke::new(1.5_f32, ui.visuals().selection.stroke.color);
    let first = rect.left_top() + egui::vec2(1.0, 6.0);
    ui.painter().add(egui::Shape::line(
        vec![
            first,
            first + egui::vec2(3.0, 3.0),
            first + egui::vec2(9.0, -2.0),
        ],
        stroke,
    ));
    if delivered {
        let second = first + egui::vec2(5.0, 0.0);
        ui.painter().add(egui::Shape::line(
            vec![
                second,
                second + egui::vec2(3.0, 3.0),
                second + egui::vec2(9.0, -2.0),
            ],
            stroke,
        ));
    }
}

fn color(Rgb(r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn draw_terminal(ui: &mut egui::Ui, frame: &Frame, fit_width: bool) -> egui::Response {
    draw(ui, frame, fit_width, None, "Terminal")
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
    draw(ui, frame, fit_width, Some((selection, false)), title)
}

pub fn draw_touch_selection(ui: &mut egui::Ui, frame: &Frame, selection: &mut Selection) {
    draw(ui, frame, true, Some((selection, true)), "Terminal");
}

fn draw(
    ui: &mut egui::Ui,
    frame: &Frame,
    fit_width: bool,
    selection: Option<(&mut Selection, bool)>,
    title: &str,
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
    let size = Vec2::new(width, cell.y * frame.rows.len() as f32);
    let sense = if selection.is_some() {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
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
            response.context_menu(|ui| {
                if ui
                    .add_enabled(!selection.is_empty(), egui::Button::new("Copy selection"))
                    .clicked()
                {
                    ui.ctx().copy_text(selection.text(frame, |_| false));
                    ui.close();
                }
            });
        }
    }
    let selected = |x, y, terminal_selected| {
        terminal_selected
            || selection
                .as_ref()
                .is_some_and(|(selection, _)| selection.selected(y * cols + x))
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, color(frame.background));
    let origin = rect.min;
    let position =
        |x: usize, y: usize| Pos2::new(origin.x + x as f32 * cell.x, origin.y + y as f32 * cell.y);
    for (y, row) in frame.rows.iter().enumerate() {
        for (x, part) in row.iter().enumerate() {
            let pos = position(x, y);
            if selected(x, y, part.selected) || part.background != frame.background {
                let background = if selected(x, y, part.selected) {
                    part.foreground
                } else {
                    part.background
                };
                painter.rect_filled(Rect::from_min_size(pos, cell), 0.0, color(background));
            }
        }
    }
    for (y, row) in frame.rows.iter().enumerate() {
        for (x, part) in row
            .iter()
            .enumerate()
            .filter(|(_, cell)| !cell.text.is_empty())
        {
            let foreground = if selected(x, y, part.selected) {
                part.background
            } else {
                part.foreground
            };
            painter.text(
                position(x, y),
                egui::Align2::LEFT_TOP,
                &part.text,
                font.clone(),
                color(foreground),
            );
        }
    }
    if let Some((x, y)) = frame.cursor {
        let base = position(x.into(), y.into()) + Vec2::new(0.0, cell.y - 2.0);
        let background = frame
            .rows
            .get(usize::from(y))
            .and_then(|row| row.get(usize::from(x)))
            .map_or(frame.background, |cell| cell.background);
        let cursor = if color(background).intensity() > 0.5 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        painter.rect_filled(
            Rect::from_min_size(base, Vec2::new(cell.x, 2.0)),
            0.0,
            cursor,
        );
    }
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
    let mut layout =
        egui::text::LayoutJob::simple(text, font.clone(), Color32::TRANSPARENT, f32::INFINITY);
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
                    ui.set_clip_rect(Rect::from_min_size(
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
