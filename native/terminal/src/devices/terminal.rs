use eframe::egui;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    Frame, Terminal,
    canvas::{Selection, draw_selectable_terminal},
};
use togle_session::{Action, INPUT_BYTES, PairedTerminalRequest, PairedTerminalView, Reply};

const REFRESH: Duration = Duration::from_millis(550);
const HIDDEN_REFRESH: Duration = Duration::from_secs(4);

struct Session<'a> {
    ghostty: &'a Path,
    device: &'a str,
    task: &'a str,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Terminals {
    panes: BTreeMap<Option<String>, Pane>,
}

#[derive(Default)]
struct Pane {
    title: String,
    handle: Option<u64>,
    ticket: Option<u64>,
    frame: Option<Frame>,
    selection: Selection,
    next_poll: Option<Instant>,
    history: u32,
    scroll: Option<u32>,
    input: String,
    composing: bool,
    fault: Option<String>,
    notice: Option<String>,
}

impl Terminals {
    pub fn close(&mut self, client: &mut Client) {
        for (_, mut pane) in std::mem::take(&mut self.panes) {
            pane.close(client);
        }
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        ghostty: &Path,
        device: &str,
        task: &str,
        visible: bool,
    ) {
        if !visible && self.panes.is_empty() {
            return;
        }
        let session = Session {
            ghostty,
            device,
            task,
            visible,
        };
        let primary = self.panes.entry(None).or_insert_with(|| Pane {
            title: "Terminal".into(),
            ..Pane::default()
        });
        let discovered = primary.update(ctx, client, &session, None);
        if primary.fault.is_some() && primary.handle.is_none() {
            self.panes.retain(|id, pane| {
                if id.is_some() {
                    pane.close(client);
                }
                id.is_none()
            });
            return;
        }
        if let Some(view) = discovered {
            self.panes.retain(|id, pane| {
                let keep = id
                    .as_ref()
                    .is_none_or(|id| view.iter().any(|remote| remote.id == *id));
                if !keep {
                    pane.close(client);
                }
                keep
            });
            for (index, remote) in view.into_iter().enumerate() {
                let label = match remote.label.as_str() {
                    "" | "Project shell" => format!("Project shell {}", index + 1),
                    _ => remote.label,
                };
                self.panes.entry(Some(remote.id)).or_default().title = label;
            }
        }
        for (id, pane) in &mut self.panes {
            if id.is_some() {
                pane.update(ctx, client, &session, id.as_deref());
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let columns = if self.panes.len() > 1 && ui.available_width() >= 600.0 {
            2
        } else {
            1
        };
        let width = ui.available_width() / columns as f32 - ui.spacing().item_spacing.x;
        let mut panes = self.panes.iter_mut();
        let mut input_handled = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            while panes.len() > 0 {
                ui.horizontal_top(|ui| {
                    for (id, pane) in panes.by_ref().take(columns) {
                        ui.push_id(id, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_max_width(width);
                                    pane.show(ui, &mut input_handled);
                                },
                            )
                        });
                    }
                });
            }
        });
    }
}

impl Pane {
    fn close(&mut self, client: &mut Client) {
        if let Some(handle) = self.handle.take() {
            let _ = client.call(Action::PairedTerminal {
                handle,
                request: PairedTerminalRequest::Close,
            });
        }
        self.frame = None;
        self.input.clear();
    }

    fn fail(&mut self, client: &mut Client, error: String) {
        self.close(client);
        self.fault = Some(error);
        self.ticket = None;
    }

    fn update(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        session: &Session<'_>,
        pane: Option<&str>,
    ) -> Option<Vec<togle_session::SharedTerminalPane>> {
        let visible = session.visible;
        if !visible {
            self.input.clear();
            self.composing = false;
        }
        if let Some(ticket) = self.ticket {
            match client.call(Action::DeviceRead { ticket }) {
                Ok(Reply::DeviceReadPending) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
                Ok(Reply::PairedTerminal(view)) => {
                    self.ticket = None;
                    match self.install(session.ghostty, view) {
                        Ok(panes) => {
                            if self.scroll.is_some() || !self.input.is_empty() {
                                ctx.request_repaint();
                            } else {
                                ctx.request_repaint_after(if visible {
                                    REFRESH
                                } else {
                                    HIDDEN_REFRESH
                                });
                            }
                            return panes;
                        }
                        Err(error) => self.fail(client, error.to_string()),
                    }
                }
                Ok(Reply::Error(error)) => self.fail(client, error),
                _ => self.fail(client, "The paired terminal disconnected.".into()),
            }
            return None;
        }
        if self.fault.is_some() {
            return None;
        }
        let action = if let Some(handle) = self.handle {
            let request = if let Some(rows) = self.scroll.take() {
                PairedTerminalRequest::History { rows }
            } else if visible && self.history == 0 && !self.input.is_empty() {
                let end = self
                    .input
                    .floor_char_boundary(self.input.len().min(INPUT_BYTES));
                PairedTerminalRequest::Input {
                    text: self.input.drain(..end).collect(),
                }
            } else {
                if let Some(wait) = self
                    .next_poll
                    .and_then(|at| at.checked_duration_since(Instant::now()))
                {
                    ctx.request_repaint_after(wait);
                    return None;
                }
                if self.history == 0 {
                    PairedTerminalRequest::Read
                } else {
                    PairedTerminalRequest::History { rows: self.history }
                }
            };
            Action::PairedTerminal { handle, request }
        } else if visible {
            Action::OpenPairedTerminal {
                device: session.device.to_owned(),
                task: session.task.to_owned(),
                pane: pane.map(str::to_owned),
            }
        } else {
            return None;
        };
        self.next_poll = Some(Instant::now() + if visible { REFRESH } else { HIDDEN_REFRESH });
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Ok(Reply::Error(error)) => self.fail(client, error),
            _ => self.fail(client, "The paired host could not open Terminal.".into()),
        }
        None
    }

    fn install(
        &mut self,
        ghostty: &Path,
        view: PairedTerminalView,
    ) -> anyhow::Result<Option<Vec<togle_session::SharedTerminalPane>>> {
        self.handle = Some(view.handle);
        if let Some(screen) = view.screen {
            // The host owns the authoritative screen and answers terminal queries.
            let mut decoder = unsafe { Terminal::load(ghostty, screen.cols, screen.rows)? };
            decoder.write(screen.ansi.as_bytes());
            self.frame = Some(decoder.frame()?);
            self.history = screen.history;
            self.selection.clear();
        }
        Ok(view.panes)
    }

    fn show(&mut self, ui: &mut egui::Ui, input_handled: &mut bool) {
        ui.horizontal(|ui| {
            ui.strong(&self.title);
            if self.history > 0 && ui.button("Live").clicked() {
                self.scroll = Some(0);
            }
        });
        if let Some(fault) = &self.fault {
            ui.label(fault);
            if ui.button("Reconnect Terminal").clicked() {
                self.fault = None;
                self.next_poll = None;
                ui.ctx().request_repaint();
            }
            return;
        }
        if let Some(notice) = &self.notice {
            ui.label(notice);
        }
        let Some(frame) = &self.frame else {
            ui.spinner();
            return;
        };
        let response = draw_selectable_terminal(ui, frame, true, &mut self.selection, &self.title);
        if response.hovered() && self.input.is_empty() {
            let amount = ui.input(|input| input.smooth_scroll_delta.y);
            if amount.abs() >= 1.0 {
                ui.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
                let rows = (amount / 16.0).round() as i32;
                let rows = if rows == 0 {
                    amount.signum() as i32
                } else {
                    rows
                };
                self.scroll = Some(
                    self.scroll
                        .unwrap_or(self.history)
                        .saturating_add_signed(rows)
                        .min(50_000),
                );
                ui.ctx().request_repaint();
            }
        }
        if response.clicked() {
            response.request_focus();
        }
        if !*input_handled && response.has_focus() && self.history == 0 && self.scroll.is_none() {
            *input_handled = true;
            if let Some((x, y)) = frame.cursor {
                let rect = response.rect;
                let cols = frame.rows.first().map_or(1, |row| row.len().max(1)) as f32;
                let row_height = rect.height() / frame.rows.len().max(1) as f32;
                let pos = rect.min
                    + egui::vec2(
                        f32::from(x) * rect.width() / cols,
                        f32::from(y) * row_height,
                    );
                ui.ctx().output_mut(|output| {
                    output.ime = Some(egui::output::IMEOutput {
                        rect,
                        cursor_rect: egui::Rect::from_min_size(pos, egui::vec2(1.0, row_height)),
                    })
                });
            }
            if ui.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy))
            }) {
                let text = self.selection.text(frame, |_| false);
                if !text.is_empty() {
                    ui.ctx().copy_text(text);
                    return;
                }
            }
            match crate::input_bytes(ui.ctx(), &mut self.composing) {
                Ok(bytes) if !bytes.is_empty() => {
                    if let Ok(text) = String::from_utf8(bytes)
                        && self.input.len() + text.len() <= INPUT_BYTES * 4
                    {
                        self.notice = None;
                        self.input.push_str(&text);
                        ui.ctx().request_repaint();
                    } else {
                        self.notice =
                            Some("Wait for Terminal to finish sending the previous keys.".into());
                    }
                }
                Err(error) => self.notice = Some(error.to_string()),
                _ => {}
            }
        } else {
            self.composing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::{Cell, Rgb};

    #[test]
    fn all_paired_panes_draw_and_only_the_focused_pane_buffers_keys() {
        let pane = |title: &str, marker: &str| Pane {
            title: title.into(),
            frame: Some(Frame {
                rows: vec![vec![Cell {
                    text: marker.into(),
                    foreground: Rgb(250, 250, 250),
                    background: Rgb(20, 20, 20),
                    selected: false,
                }]],
                background: Rgb(20, 20, 20),
                cursor: Some((0, 0)),
            }),
            ..Pane::default()
        };
        let mut group = Terminals {
            panes: BTreeMap::from([
                (None, pane("Primary", "p")),
                (Some("first".into()), pane("First split", "q")),
                (Some("second".into()), pane("Second split", "r")),
            ]),
        };
        let ctx = egui::Context::default();
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 500.0),
                    )),
                    events,
                    ..egui::RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| group.show(ui));
                },
            )
        };
        let output = draw(vec![]);
        let position = |marker| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    (text.galley.text() == marker).then(|| text.visual_bounding_rect().center())
                })
                .expect("each pane rendered")
        };
        let primary = position("p");
        let first = position("q");
        let second = position("r");
        assert!(first.x > primary.x && second.y > primary.y);
        let button = |pressed| egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(first), button(true)]);
        draw(vec![button(false)]);
        draw(vec![egui::Event::Text("hello".into())]);
        assert_eq!(group.panes[&Some("first".into())].input, "hello");
        assert!(group.panes[&None].input.is_empty());
        assert!(group.panes[&Some("second".into())].input.is_empty());
    }
}
