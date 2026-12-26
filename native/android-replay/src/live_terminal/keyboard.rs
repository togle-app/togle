//! The keys in the place of the line below the terminal. Tapping a key keeps
//! the editor focused. Changing pane or leaving Terminal releases every
//! modifier.
use super::{LiveTerminal, MAX_TERMINAL_WRITE};
use eframe::egui::{self, Key, Modifiers, Ui};
use togle_native_terminal::{
    keyboard::{self, Held},
    pages::terminal::{BESIDE_KEYS, FOOT, FootPress, beside_keys},
    theme::palette,
    ui::Edges,
    view::{self, Look},
};

#[derive(Default)]
pub(super) struct Keyboard {
    pub active: bool,
    saw_keyboard: bool,
    composing: bool,
    held: Held,
    repeat: Option<Repeat>,
    paste: Option<String>,
}

/// Repetition starts only after a stationary hold. A horizontal swipe
/// through the shortcuts must never send a key to the program.
struct Repeat {
    key: Key,
    next: f64,
    sent: bool,
}

const FIRST_REPEAT: f64 = 0.36;
const REPEAT: f64 = 0.075;

impl Keyboard {
    pub(super) fn reviewing_input(&self) -> bool {
        self.composing || self.paste.is_some()
    }

    pub(super) fn pending(&self) -> bool {
        self.reviewing_input() || self.held != Held::default()
    }

    /// Android Back dismisses the keyboard without clearing terminal focus.
    /// The next tap reopens it. A hardware keyboard never covered the screen.
    pub(super) fn accepts_clicks(&mut self, ctx: &egui::Context) -> bool {
        let open = Edges::keyboard_open(ctx);
        self.saw_keyboard |= self.active && open;
        self.active && !self.pending() && (open || !self.saw_keyboard)
    }

    fn arrow(&mut self, response: &egui::Response, key: Key, free: bool) -> bool {
        let (now, pressed, down, moved) = response.ctx.input(|i| {
            let pointer = &i.pointer;
            let moved = !i.focused
                || (pointer.primary_down() && !pointer.has_pointer())
                || i.multi_touch().is_some()
                || pointer
                    .total_drag_delta()
                    .is_some_and(|delta| delta.length() > 6.);
            (
                i.time,
                pointer.primary_pressed(),
                pointer.primary_down(),
                moved,
            )
        });
        if pressed && response.is_pointer_button_down_on() && !self.pending() {
            self.repeat = Some(Repeat {
                key,
                next: now + FIRST_REPEAT,
                sent: false,
            });
        }
        let Some(held) = self.repeat.as_mut().filter(|r| r.key == key) else {
            return response.clicked();
        };
        if !down || moved || self.composing || self.paste.is_some() {
            let clicked = response.clicked() && !held.sent && !moved;
            self.repeat = None;
            return clicked;
        }
        // Under backpressure, skip ticks. Never catch up in a burst.
        let due = now >= held.next;
        if due {
            held.next = now + REPEAT;
        }
        response
            .ctx
            .request_repaint_after_secs((held.next - now) as f32);
        held.sent |= due && free;
        due && free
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

fn key(ui: &mut Ui, label: &str, name: &str, held: bool) -> egui::Response {
    let colors = palette(ui.visuals());
    let arrow = matches!(label, "↑" | "↓" | "←" | "→");
    let font = egui::FontId::monospace(if arrow { 21. } else { 14. });
    let width = (label.chars().count() as f32 * 9. + 14.).max(39.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, FOOT), egui::Sense::click());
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
    response
}

fn row(ui: &mut Ui, keys: &mut Keyboard, free: bool) -> Option<Action> {
    let mut result = None;
    let p = palette(ui.visuals());
    let (_, place) = ui.allocate_space(egui::vec2(ui.available_width(), FOOT));
    ui.painter().rect_filled(place, 0, p.list);
    let line = egui::Stroke::new(1_f32, p.line);
    ui.painter().hline(place.x_range(), place.top() + 0.5, line);
    let beside = egui::pos2(place.right() - BESIDE_KEYS, place.top());
    let beside = egui::Rect::from_min_max(beside, place.max);
    let mut line = ui.new_child(egui::UiBuilder::new().max_rect(place));
    line.spacing_mut().item_spacing.x = 0.;
    egui::ScrollArea::horizontal()
        .id_salt("terminal-keys")
        .max_width((beside.left() - place.left()).max(50.))
        .max_height(FOOT)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut line, |ui| {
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
                    ("Home", "Home", Action::Key(Key::Home, Modifiers::NONE)),
                    ("End", "End", Action::Key(Key::End, Modifiers::NONE)),
                    ("Page up", "PgUp", Action::Key(Key::PageUp, Modifiers::NONE)),
                    (
                        "Page down",
                        "PgDn",
                        Action::Key(Key::PageDown, Modifiers::NONE),
                    ),
                    ("Delete", "Del", Action::Key(Key::Delete, Modifiers::NONE)),
                ] {
                    let selected = match action {
                        Action::Ctrl => keys.held.ctrl,
                        Action::Alt => keys.held.alt,
                        _ => false,
                    };
                    let button = key(ui, label, name, selected);
                    let pressed = match action {
                        Action::Key(
                            direction @ (Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight),
                            _,
                        ) => keys.arrow(&button, direction, free),
                        _ => button.clicked(),
                    };
                    if pressed {
                        result = Some(action);
                    }
                }
                for text in ["|", "/", "-", "~", "_", "\u{60}", "'", "\""] {
                    if key(ui, text, text, false).clicked() {
                        result = Some(Action::Text(text));
                    }
                }
            });
        });
    match view::show(ui, beside, beside_keys(p)).actions.first() {
        Some(FootPress::Paste) => Some(Action::Paste),
        Some(FootPress::Rest) => Some(Action::Done),
        _ => result,
    }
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

    /// Returns whether the keys took the place of the line below the terminal.
    pub(super) fn keyboard(
        &mut self,
        ui: &mut Ui,
        paste: bool,
        clipboard: impl FnOnce() -> anyhow::Result<String>,
    ) -> bool {
        if !self.writable()
            || self.details
            || self.marking.is_some()
            || self.yolo_control.is_open()
            || self.requested_pane.is_some()
            || (self.keys.paste.is_none()
                && (!ui.is_enabled()
                    || egui::Popup::is_any_open(ui.ctx())
                    || ui.memory(|memory| memory.top_modal_layer().is_some())))
        {
            self.stop_typing(ui);
            return false;
        }
        let activate = std::mem::take(&mut self.wants_keys);
        #[cfg(target_os = "android")]
        if !activate
            && !paste
            && self.keys.paste.is_none()
            && ui.memory(|memory| {
                memory
                    .focused()
                    .is_some_and(|focus| focus != self.input_id())
            })
        {
            self.stop_typing(ui);
            return false;
        }
        self.keys.active |= activate || paste;
        if !self.keys.active {
            #[cfg(target_os = "android")]
            if !self.editing && self.requested_pane.is_none() {
                self.hardware_keyboard(ui);
            }
            return false;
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
        if self.keys.paste.is_none()
            && (response.has_focus() || response.lost_focus())
            && (!cfg!(target_os = "android") || !activate && !paste && !navigating(ui))
        {
            let captured = ui.input(|input| {
                keyboard::capture(
                    &input.raw.events,
                    &mut self.keys.composing,
                    &mut self.keys.held,
                )
            });
            match captured {
                Ok(text) => self.queue_input(&text),
                Err(error) => self.shared.say(error.to_string()),
            }
        }
        let free = self.takes_swipes();
        let pressed = row(ui, &mut self.keys, free);
        let action = if paste { Some(Action::Paste) } else { pressed };
        if self.keys.paste.is_some() {
            self.confirm_paste(ui);
        } else if let Some(action) = action {
            match action {
                Action::Done => {
                    self.stop_typing(ui);
                    return true;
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
                    match clipboard() {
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
                        _ => self.shared.say("Paste up to 4 KB of plain text."),
                    }
                }
            }
        }
        if self.keys.paste.is_none() {
            keep_focus(&response);
            ui.ctx().output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput {
                    rect,
                    cursor_rect: rect,
                });
            });
        } else {
            response.surrender_focus();
        }
        true
    }

    /// Physical keys go to the live pane also while the line shows below it.
    /// Keep the key lock for arrows, Tab and Ctrl+C without asking Android to
    /// show its on-screen keyboard. A tap still opens the ordinary touch row.
    #[cfg(target_os = "android")]
    fn hardware_keyboard(&mut self, ui: &mut Ui) {
        if navigating(ui) {
            return;
        }
        let id = self.input_id();
        let rect = egui::Rect::from_min_size(ui.min_rect().min, egui::vec2(1., 1.));
        let response = ui.interact(rect, id, egui::Sense::focusable_noninteractive());
        keep_focus(&response);
        let marked = crate::android_ime::hardware_input(ui.ctx());
        let keys = ui.input(|input| hardware_keys(&input.raw.events, marked));
        match keys {
            Ok(text) => self.queue_input(&text),
            Err(error) => self.shared.say(error.to_string()),
        }
    }

    fn confirm_paste(&mut self, ui: &mut Ui) {
        let p = palette(ui.visuals());
        let answer =
            |look, words: &str, pastes: bool| view::btn(p, look, words).reach(44.).on(pastes);
        let question = view::Dialog {
            title: "Paste several lines?".to_owned(),
            width: 478.,
            body: view::para("The terminal may run each line as a command."),
            footer: vec![
                answer(Look::Plain, "Cancel", false),
                answer(Look::Primary, "Paste", true),
            ],
            close: false,
        };
        let id = egui::Id::new("terminal-paste");
        let seen = view::dialog(ui.ctx(), id, true, question);
        // The user's decision applies only to the reviewed clipboard value.
        // Never read a possibly changed clipboard again here.
        if let Some(pastes) = seen.actions.into_iter().next()
            && let Some(text) = self.keys.paste.take()
            && pastes
        {
            self.queue_input(&text.replace("\r\n", "\r").replace('\n', "\r"));
        }
    }
}

fn navigating(ui: &Ui) -> bool {
    ui.input(|i| {
        !i.focused
            || i.pointer.any_down()
            || i.pointer.any_released()
            || i.raw.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Touch { .. } | egui::Event::WindowFocused(_)
                )
            })
    })
}

fn keep_focus(response: &egui::Response) {
    response.request_focus();
    let id = response.id;
    response.ctx.memory_mut(|memory| {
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
    response
        .ctx
        .data_mut(|data| data.insert_temp(id, eframe::RawControlKeys));
}

/// The native event loop places the printable character directly after its
/// key. Only Android's explicit hardware marker can authorize text without
/// that key. A late composition or paste belongs to the previous editor.
#[cfg(target_os = "android")]
fn hardware_keys(events: &[egui::Event], marked: bool) -> anyhow::Result<String> {
    use egui::Event;
    let mut keys = Vec::new();
    let mut follows_press = false;
    for event in events {
        let paired = std::mem::take(&mut follows_press);
        match event {
            Event::Key {
                physical_key,
                pressed,
                ..
            } if physical_key.is_some() || marked => {
                follows_press = *pressed;
                keys.push(event.clone());
            }
            Event::Text(_) if paired || marked => keys.push(event.clone()),
            _ => {}
        }
    }
    keyboard::capture(&keys, &mut false, &mut Held::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput, pos2};

    #[cfg(target_os = "android")]
    #[test]
    fn only_the_android_hardware_marker_can_send_unpaired_characters() {
        let events = [
            Event::Text("ä".into()),
            Event::Ime(egui::ImeEvent::Commit("old".into())),
            Event::Paste("previous clipboard".into()),
        ];
        assert_eq!(hardware_keys(&events, false).unwrap(), "");
        assert_eq!(hardware_keys(&events, true).unwrap(), "ä");
    }

    #[test]
    fn arrow_holds_repeat_only_while_still_and_do_not_build_a_backlog() {
        let ctx = egui::Context::default();
        let mut keys = Keyboard::default();
        let at = pos2(20., 20.);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut draw = |time, events, free| {
            let mut sent = false;
            let _ = ctx.run(
                RawInput {
                    time: Some(time),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let arrow = key(ui, "↑", "Up", false);
                            sent |= keys.arrow(&arrow, Key::ArrowUp, free);
                        });
                },
            );
            sent
        };
        assert!(!draw(0., vec![], true));
        assert!(!draw(
            0.1,
            vec![Event::PointerMoved(at), button(true)],
            true
        ));
        assert!(draw(0.2, vec![button(false)], true));
        assert!(!draw(0.3, vec![button(true)], true));
        assert!(!draw(0.55, vec![], true));
        assert!(draw(0.67, vec![], true));
        assert!(!draw(0.76, vec![], false));
        assert!(!draw(0.77, vec![], true));
        assert!(draw(0.85, vec![], true));
        assert!(!draw(0.9, vec![button(false)], true));
        assert!(!draw(1., vec![button(true)], true));
        assert!(!draw(1.1, vec![Event::PointerMoved(pos2(0., 20.))], true));
        assert!(!draw(1.4, vec![], true));
        assert!(!draw(1.5, vec![button(false)], true));
        // Android may take over the pointer for a system gesture. winit
        // reports cancellation + PointerGone without a button release.
        assert!(!draw(2., vec![Event::PointerMoved(at), button(true)], true));
        assert!(!draw(2.1, vec![Event::PointerGone], true));
        assert!(!draw(2.5, vec![], true), "cancelled hold repeated");
        assert!(!draw(
            2.6,
            vec![Event::PointerMoved(at), button(true)],
            true
        ));
        assert!(draw(2.7, vec![button(false), Event::PointerGone], true));
    }
}
