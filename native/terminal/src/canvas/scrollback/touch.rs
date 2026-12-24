//! One contact starts typing, clicks a live program, or marks a word.
use super::{Scrollback, Viewed, Viewer, page::Target};
use crate::canvas::links::Link;
use egui::{Event, InputState, Pos2, Rect, Response, TouchPhase, Ui, Vec2};

const HOLD: f64 = 0.45;
const PULSE: f64 = 0.18;

struct Press {
    at: Pos2,
    since: f64,
    link: Option<Link>,
    target: Option<Target>,
}

/// A system gesture can take the finger away without a button-up event.
/// An ordinary touch-up also removes the pointer, but the button is then up.
pub(super) fn cancelled(input: &InputState) -> bool {
    !input.focused
        || (input.pointer.primary_down() && !input.pointer.has_pointer())
        || input.events.iter().any(|event| {
            matches!(
                event,
                Event::Touch {
                    phase: TouchPhase::Cancel,
                    ..
                }
            )
        })
}

#[derive(Default)]
pub(super) struct Touch {
    press: Option<Press>,
    pulse: Option<(Pos2, f64)>,
    blocked: bool,
}

impl Scrollback {
    pub(super) fn contact(
        &mut self,
        ui: &Ui,
        tap: &Response,
        area: Rect,
        cell: Vec2,
        viewer: Viewer,
        viewed: &mut Viewed,
    ) {
        let (now, pressed, down, moved) = ui.input(|i| {
            (
                i.time,
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                cancelled(i) || i.pointer.is_decidedly_dragging() || i.multi_touch().is_some(),
            )
        });
        let index = |at: Pos2| {
            let point = (at - tap.rect.min) / cell;
            (point.x.floor() as usize, point.y.floor() as usize)
        };
        let target = |at: Pos2| {
            if !viewer.clicks || !viewer.types || viewer.away || !area.contains(at) {
                return None;
            }
            let (x, y) = index(at);
            self.page.click_at(x, y)
        };
        let link = |at: Pos2| {
            if !tap.enabled() || !area.contains(at) || !tap.rect.contains(at) {
                return None;
            }
            let (x, y) = index(at);
            self.page.link_at(x, y)
        };
        let touch = &mut self.touch;
        if pressed {
            touch.blocked = false;
            touch.press = tap.interact_pointer_pos().map(|at| {
                // A fast tap can arrive in one input batch. Anchor it at
                // the actual press, even when the release shifted a cell.
                let at = ui
                    .input(|input| {
                        input.events.iter().rev().find_map(|event| match event {
                            Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                ..
                            } => Some(*pos),
                            _ => None,
                        })
                    })
                    .unwrap_or(at);
                let link = link(at);
                Press {
                    at,
                    since: now,
                    target: if link.is_none() { target(at) } else { None },
                    link,
                }
            });
        }
        // A finger that stops momentum, zooms or starts a swipe cannot
        // also send a click, even if the second finger has already lifted.
        if self.motion.caught() || self.pinch.is_some() || moved {
            touch.blocked = true;
            touch.press = None;
        }
        if let Some(press) = &mut touch.press {
            if !pressed && press.target.is_some() && press.target != target(press.at) {
                press.target = None;
                touch.blocked = true;
            }
            let left = press.since + HOLD - now;
            if left <= 0. && (tap.is_pointer_button_down_on() || tap.clicked()) {
                let (x, y) = index(press.at);
                viewed.held = self.page.copy_index(x, y);
                touch.blocked = true;
                touch.press = None;
                ui.ctx().request_repaint();
            } else if down && left > 0. {
                ui.ctx().request_repaint_after_secs(left as f32);
            }
        }
        if tap.clicked()
            && !touch.blocked
            && let Some(press) = &touch.press
            && press.link == tap.interact_pointer_pos().and_then(link)
        {
            viewed.link = press.link.as_ref().map(|link| link.url.to_string());
            viewed.click = press
                .target
                .as_ref()
                .and_then(|target| target.mode.click(target.cell));
            viewed.tapped = viewed.click.is_none() && viewed.link.is_none();
            if let Some(at) = tap.interact_pointer_pos() {
                touch.pulse = Some((at, now));
            }
        }
        if !down {
            touch.press = None;
            touch.blocked = false;
        }
        // This acknowledges the touch locally. Only a host frame may show
        // the program's response to the click.
        if let Some((at, start)) = touch.pulse {
            let progress = ((now - start) / PULSE) as f32;
            if progress < 1. {
                let color = crate::theme::palette(ui.visuals()).accent;
                ui.painter_at(area).circle_filled(
                    at,
                    8. + progress * 12.,
                    color.gamma_multiply(0.35 * (1. - progress)),
                );
                ui.ctx().request_repaint();
            } else {
                touch.pulse = None;
            }
        }
    }
}
