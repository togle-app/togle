//! Touch scrolling and program clicks share a grid. Only a completed tap
//! on a live cell can become a click.
use super::Touched;
use eframe::egui::{self, Event, PointerButton, Pos2, Rect, Ui, Vec2};
use togle_native_terminal::{
    Frame,
    canvas::{LinkAction, TouchMotion},
};
use togle_session::Wheel;

#[derive(Default)]
pub(super) struct Gestures {
    motion: TouchMotion,
    touch: bool,
    swipe_target: Option<Wheel>,
    reserved: bool,
    caught: bool,
    button: Option<Press>,
    flash: Option<(Rect, f64)>,
}

struct Press {
    mode: Wheel,
    origin: Pos2,
    target: Option<((u16, u16), Rect)>,
}

/// The grid origin can be above the visible area when a question is open.
/// Compute the program's original cell and restrict input to the visible part.
pub(super) fn hit(
    frame: &Frame,
    room: Rect,
    grid: Rect,
    cell: Vec2,
    at: Pos2,
) -> Option<((u16, u16), Rect)> {
    if !room.contains(at) || !grid.contains(at) {
        return None;
    }
    let pos = (at - grid.min) / cell;
    let (x, y) = (pos.x as usize, pos.y as usize);
    frame.rows.get(y)?.get(x)?;
    let origin = grid.min + cell * egui::vec2(x as f32, y as f32);
    Some(((x as u16, y as u16), Rect::from_min_size(origin, cell)))
}

impl Gestures {
    /// A link uses both halves of the click. The finger that stopped a
    /// fling must lift before it can activate anything.
    pub fn link(&mut self, link: LinkAction) -> Option<String> {
        if link.claimed {
            self.button = None;
            self.flash = None;
        }
        link.opened.filter(|_| !self.caught)
    }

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
                    self.caught = self.motion.glides();
                    self.motion = TouchMotion::default();
                    self.swipe_target = self.touch.then_some(wheel);
                    self.button = mouse
                        .filter(|_| {
                            room.contains(*pos)
                                && !self.caught
                                && !modifiers.shift
                                && !modifiers.command
                        })
                        .map(|mode| Press {
                            mode,
                            origin: *pos,
                            target: None,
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
            // A fling through history must never turn into arrow keys for
            // the next program, even if the finger is still on the glass.
            let new_input = i.events.iter().any(|e| match e {
                Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) => true,
                Event::MouseWheel {
                    delta, modifiers, ..
                } => super::motion::wheel_distance(*delta, *modifiers) != 0.,
                _ => false,
            });
            if interrupted
                || new_input
                || self.button.as_ref().is_some_and(|p| Some(p.mode) != mouse)
            {
                self.button = None;
                self.flash = None;
            }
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
        reflow: Option<&togle_native_terminal::canvas::Reflow>,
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
            self.flash = None;
        }
        if let Some(press) = &mut self.button {
            // A narrow TUI can have padding. Anchor both the cell and its
            // geometry on press so a resize cannot redirect a pending tap.
            let hit = |at| hit(frame?, touched.room, response.rect, cell, at);
            let clicked = response.clicked_by(PointerButton::Primary);
            let down = ui.input(|i| i.pointer.primary_pressed());
            if down && (clicked || response.is_pointer_button_down_on()) {
                press.target = hit(press.origin);
            }
            if press.target.is_none() || hit(press.origin) != press.target {
                self.button = None;
                self.flash = None;
            } else if (clicked || down)
                && let Some((target, rect)) = press.target
                && let Some(at) = response.interact_pointer_pos()
                && let Some((end, _)) = hit(at)
                // A small mouse movement can cross a character boundary.
                // Keep the original target. Touch taps still require the same cell.
                && (end == target || (!self.touch && press.origin.distance(at) <= cell.min_elem() / 2.))
                && let Some(source) = reflow
                    .map(|r| r.source_cell(usize::from(target.0), usize::from(target.1)))
                    .unwrap_or(Some(target))
                && let Some(report) = press.mode.click(source)
            {
                if clicked {
                    touched.turns.push_str(&report);
                }
                self.flash = Some((rect, now));
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.button = None;
            self.reserved = false;
            self.touch = false;
            self.caught = false;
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
