//! Touch scrolling and program clicks share a grid. Only a completed tap
//! on a live cell can become a click.
use super::Touched;
use eframe::egui::{self, Event, PointerButton, Pos2, Rect, Ui, Vec2};
use togle_native_terminal::{Frame, canvas::TouchMotion};
use togle_session::Wheel;

#[derive(Default)]
pub(super) struct Gestures {
    motion: TouchMotion,
    touch: bool,
    swipe_target: Option<Wheel>,
    reserved: bool,
    button: Option<Wheel>,
    flash: Option<(Rect, f64)>,
}

impl Gestures {
    /// Decide who owns this press once. Moving across a pane or releasing
    /// Shift mid-drag must never turn a selection into program input.
    pub fn begin(&mut self, ui: &Ui, room: Rect, mouse: Option<Wheel>, wheel: Wheel) -> bool {
        ui.input(|i| {
            let finger = i.events.iter().any(|e| matches!(e, Event::Touch { .. }));
            let mut local = mouse.is_none() || i.modifiers.shift || i.modifiers.command;
            for event in &i.events {
                if let Event::PointerButton {
                    pos,
                    pressed: true,
                    button: PointerButton::Primary,
                    modifiers,
                } = event
                {
                    self.touch = finger && room.contains(*pos);
                    let catch = self.motion.glides();
                    self.motion = TouchMotion::default();
                    self.swipe_target = self.touch.then_some(wheel);
                    self.button = mouse.filter(|_| {
                        room.contains(*pos) && !catch && !modifiers.shift && !modifiers.command
                    });
                    self.reserved = self.button.is_some();
                }
            }
            let interrupted = !i.focused
                || i.multi_touch().is_some()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        Event::Touch {
                            phase: egui::TouchPhase::Cancel,
                            ..
                        }
                    )
                });
            if interrupted || self.button != mouse {
                self.button = None;
            }
            // A fling through history must never turn into arrow keys for
            // the next program, even if the finger is still on the glass.
            let new_input = i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key { pressed: true, .. }
                        | Event::Text(_)
                        | Event::Paste(_)
                        | Event::MouseWheel { .. }
                )
            });
            if interrupted || new_input || self.swipe_target.is_some_and(|target| target != wheel) {
                self.motion = TouchMotion::default();
                self.swipe_target = None;
            }
            if i.pointer.primary_down() || i.pointer.primary_released() {
                local = !self.reserved;
            }
            !self.touch && local
        })
    }

    pub fn update(
        &mut self,
        ui: &Ui,
        touched: &mut Touched,
        cell: Vec2,
        frame: Option<&Frame>,
        mouse: Option<Wheel>,
    ) -> f32 {
        let response = &touched.response;
        let now = ui.input(|i| i.time);
        let mut swipe = 0.;
        if self.swipe_target.is_some() && (self.touch || self.motion.glides()) {
            swipe = self.motion.step(ui, response);
            if self.motion.glides() {
                ui.ctx().request_repaint();
            }
        }
        if response.dragged() || self.motion.caught() {
            self.button = None;
        }
        let clicked = response.clicked_by(PointerButton::Primary);
        if let Some(wheel) = self.button
            && (clicked
                || (response.is_pointer_button_down_on()
                    && ui.input(|i| i.pointer.primary_pressed())))
            && let Some(at) = response.interact_pointer_pos()
            && touched.room.contains(at)
            && let Some(frame) = frame
        {
            let pos = (at - response.rect.min) / cell;
            let (x, y) = (pos.x.floor() as usize, pos.y.floor() as usize);
            // The grid can contain padding to the right of a narrow TUI.
            if frame.rows.get(y).is_some_and(|row| x < row.len())
                && let Some(report) = wheel.click((x as u16, y as u16))
            {
                if clicked {
                    touched.turns.push_str(&report);
                }
                let origin = response.rect.min + cell * egui::vec2(x as f32, y as f32);
                self.flash = Some((Rect::from_min_size(origin, cell), now));
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.button = None;
            self.reserved = false;
            self.touch = false;
        }
        // A momentary highlight acknowledges the local gesture without
        // altering a host cell, advancing the cursor, or assuming a result.
        if let Some((rect, at)) = self.flash {
            let opacity = 1. - ((now - at) / 0.16) as f32;
            if opacity > 0. && mouse.is_some() {
                let color = ui.visuals().hyperlink_color.gamma_multiply(0.45 * opacity);
                ui.painter_at(touched.room).rect_filled(rect, 2., color);
                ui.ctx().request_repaint();
            } else {
                self.flash = None;
            }
        }
        swipe
    }

    pub fn place(&self) -> Option<Pos2> {
        self.motion.place
    }

    pub fn stop(&mut self) {
        self.motion.stop();
    }
}
