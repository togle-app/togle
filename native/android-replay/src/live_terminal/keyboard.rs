//! The phone terminal's alternate bottom bar. Tapping a key keeps the
//! editor focused. Changing pane or leaving Terminal releases every modifier.
use super::{Clipboard, LiveTerminal, MAX_TERMINAL_WRITE};
use eframe::egui::{self, Key, Modifiers, Ui};
use togle_native_terminal::{
    keyboard::{self, Held},
    theme::palette,
    ui::{
        Answer, Answers, Density, ToolbarIcon, dialog,
        page::{ButtonStyle, Words},
    },
};

#[derive(Default)]
pub(super) struct Keyboard {
    pub active: bool,
    composing: bool,
    held: Held,
    paste: Option<String>,
}

impl Keyboard {
    pub(super) fn reviewing_input(&self) -> bool {
        self.composing || self.paste.is_some()
    }

    pub(super) fn pending(&self) -> bool {
        self.reviewing_input() || self.held != Held::default()
    }
}

#[derive(Clone, Copy)]
enum Action {
    Key(Key, Modifiers),
    Ctrl,
    Alt,
    Text(&'static str),
    Paste,
    Done,
}

fn key(ui: &mut Ui, label: &str, name: &str, held: bool) -> bool {
    let colors = palette(ui.visuals());
    let arrow = matches!(label, "↑" | "↓" | "←" | "→");
    let font = egui::FontId::monospace(if arrow { 21. } else { 14. });
    let width = (label.chars().count() as f32 * 9. + 14.).max(39.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 42.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), held, name)
    });
    let active = held || response.is_pointer_button_down_on();
    if active {
        ui.painter()
            .rect_filled(rect.shrink(2.), 7, colors.accent_soft);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        if active { colors.accent } else { colors.ink },
    );
    response.clicked()
}

fn row(ui: &mut Ui, held: Held) -> Option<Action> {
    let mut result = None;
    let width = (ui.available_width() - 46.).max(50.);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        egui::ScrollArea::horizontal()
            .id_salt("terminal-keys")
            .max_width(width)
            .max_height(46.)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (name, label, action) in [
                        ("Escape", "Esc", Action::Key(Key::Escape, Modifiers::NONE)),
                        ("Tab", "Tab", Action::Key(Key::Tab, Modifiers::NONE)),
                        ("Shift Tab", "⇧Tab", Action::Key(Key::Tab, Modifiers::SHIFT)),
                        ("Up", "↑", Action::Key(Key::ArrowUp, Modifiers::NONE)),
                        ("Down", "↓", Action::Key(Key::ArrowDown, Modifiers::NONE)),
                        ("Control", "Ctrl", Action::Ctrl),
                        ("Control C", "^C", Action::Key(Key::C, Modifiers::CTRL)),
                        ("Alt", "Alt", Action::Alt),
                        ("Left", "←", Action::Key(Key::ArrowLeft, Modifiers::NONE)),
                        ("Right", "→", Action::Key(Key::ArrowRight, Modifiers::NONE)),
                    ] {
                        let selected = match action {
                            Action::Ctrl => held.ctrl,
                            Action::Alt => held.alt,
                            _ => false,
                        };
                        if key(ui, label, name, selected) {
                            result = Some(action);
                        }
                    }
                    for text in ["|", "/", "-", "~", "_", "\u{60}", "'", "\""] {
                        if key(ui, text, text, false) {
                            result = Some(Action::Text(text));
                        }
                    }
                    if key(ui, "Paste", "Paste", false) {
                        result = Some(Action::Paste);
                    }
                });
            });
        if ToolbarIcon::StopTyping
            .show(ui, Density::Touch, false, "Stop typing")
            .clicked()
        {
            result = Some(Action::Done);
        }
    });
    result
}

impl LiveTerminal {
    pub(super) fn input_id(&self) -> egui::Id {
        egui::Id::new((
            "live-terminal-input",
            &self.host,
            &self.task.key,
            self.selected_pane(),
        ))
    }

    pub(super) fn stop_typing(&mut self, ui: &Ui) {
        let id = self.input_id();
        self.keys = Keyboard::default();
        ui.memory_mut(|memory| memory.surrender_focus(id));
        ui.data_mut(|data| data.remove::<eframe::RawControlKeys>(id));
    }

    pub(super) fn keyboard(
        &mut self,
        ui: &mut Ui,
        clipboard: &Clipboard,
        activate: bool,
        paste: bool,
    ) {
        self.keys.active |= activate || paste;
        if !self.keys.active {
            self.tabs(ui);
            return;
        }
        // The grid already paints the cursor. Anchor the system keyboard at
        // its bottom edge without a second text editor or a second copy of
        // terminal input in the editor's undo history.
        let id = self.input_id();
        let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1., 1.));
        let response = ui.interact(rect, id, egui::Sense::focusable_noninteractive());
        if activate || paste {
            response.request_focus();
            #[cfg(target_os = "android")]
            crate::android_ime::tapped(ui.ctx(), id);
        }
        if self.keys.paste.is_none() && (response.has_focus() || response.lost_focus()) {
            let captured = ui.input(|input| {
                keyboard::capture(
                    &input.raw.events,
                    &mut self.keys.composing,
                    &mut self.keys.held,
                )
            });
            match captured {
                Ok(text) => self.queue_input(&text),
                Err(error) => *self.notice.lock().unwrap() = Some(error.to_string()),
            }
        }
        let action = if paste {
            Some(Action::Paste)
        } else {
            row(ui, self.keys.held)
        };
        if self.keys.paste.is_some() {
            self.confirm_paste(ui);
        } else if let Some(action) = action {
            match action {
                Action::Done => {
                    self.stop_typing(ui);
                    return;
                }
                Action::Ctrl => self.keys.held.ctrl = !self.keys.held.ctrl,
                Action::Alt => self.keys.held.alt = !self.keys.held.alt,
                Action::Key(key, modifiers) => {
                    let bytes = self.keys.held.press(key, modifiers);
                    self.queue_input(&bytes);
                }
                Action::Text(text) => {
                    let bytes = self.keys.held.text(text);
                    self.queue_input(&bytes);
                }
                Action::Paste => {
                    self.keys.held = Held::default();
                    match clipboard.paste() {
                        Ok(text)
                            if !text.is_empty()
                                && text.len() <= MAX_TERMINAL_WRITE
                                && !text.chars().any(|ch| {
                                    ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')
                                }) =>
                        {
                            if text.contains(['\r', '\n', '\t']) {
                                self.keys.paste = Some(text);
                            } else {
                                self.queue_input(&text);
                            }
                        }
                        _ => {
                            *self.notice.lock().unwrap() =
                                Some("Paste up to 4 KB of plain text.".into())
                        }
                    }
                }
            }
        }
        if self.keys.paste.is_none() {
            response.request_focus();
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        tab: true,
                        escape: true,
                    },
                )
            });
            ui.data_mut(|data| data.insert_temp(id, eframe::RawControlKeys));
            ui.ctx().output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput {
                    rect,
                    cursor_rect: rect,
                });
            });
        } else {
            response.surrender_focus();
        }
    }

    fn confirm_paste(&mut self, ui: &mut Ui) {
        let density = Density::Touch;
        let id = egui::Id::new("terminal-paste");
        let modal = dialog(ui.ctx(), id, density, |ui| {
            Words::Heading.show(ui, density, "Paste several lines?");
            let risk = "The terminal may run each line as a command.";
            Words::Body.show(ui, density, risk);
            let answer = Answers::new("Paste", ButtonStyle::Secondary).show(ui, density);
            // The user's decision applies only to the reviewed clipboard
            // value. Never read a possibly changed clipboard again here.
            if let Some(answer) = answer
                && let Some(text) = self.keys.paste.take()
                && answer == Answer::Confirm
            {
                self.queue_input(&text.replace("\r\n", "\r").replace('\n', "\r"));
            }
        });
        if modal.should_close() {
            self.keys.paste = None;
        }
    }
}
