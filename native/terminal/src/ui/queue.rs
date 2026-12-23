//! Messages that wait until the agent can take them. The desktop shows them
//! over the reply box, and the phone at the end of the conversation.
use super::{
    Density, Ticks,
    glyph::Glyph,
    lines::{Passage, format},
    page::{ButtonStyle, Compact, Face, Words, button, with_buttons},
};
use crate::theme::{Palette, display, palette, semibold};
use egui::{
    Color32, FontId, Frame, Margin, Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, Ui,
    pos2, text::LayoutJob, vec2,
};

/// One message that the computer holds for its agent.
#[derive(Clone, Copy, Debug)]
pub struct Waiting<'a> {
    pub id: u64,
    pub text: &'a str,
    pub pictures: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAction {
    /// Ends the turn and sends what waits.
    Interrupt,
    Send,
    /// Puts it back into the empty reply box.
    Edit(u64),
    Remove(u64),
    RemoveAll,
}

pub struct MessageQueue<'a> {
    /// The agent on the desktop. On the phone, the computer that holds them.
    pub name: &'a str,
    /// In the agent's own queue. It takes them in as it works.
    pub taken: Vec<&'a str>,
    pub held: Vec<Waiting<'a>>,
    /// They go in only when the person sends them.
    pub paused: bool,
    pub note: Option<&'a str>,
    /// How they can be sent right now.
    pub release: Option<QueueAction>,
    /// The press that is on its way. A message leaves the list as soon as
    /// someone removes it.
    pub busy: Option<QueueAction>,
    /// The reply box is empty, so a message can go back into it.
    pub editable: bool,
    /// Messages can be taken out here.
    pub removable: bool,
    /// All of them can be taken out at once.
    pub clearable: bool,
}

impl MessageQueue<'_> {
    /// The message that the Up arrow puts back into the empty box.
    pub fn last(&self) -> Option<u64> {
        self.held
            .last()
            .filter(|_| self.editable)
            .map(|message| message.id)
    }

    pub fn show(mut self, ui: &mut Ui, density: Density) -> Option<QueueAction> {
        match self.busy {
            Some(QueueAction::Remove(gone)) => self.held.retain(|message| message.id != gone),
            Some(QueueAction::RemoveAll) => self.held.clear(),
            _ => {}
        }
        if self.held.is_empty() && self.taken.is_empty() {
            return None;
        }
        match density {
            Density::Desktop => self.card(ui),
            Density::Touch => self.list(ui),
        }
    }

    fn card(self, ui: &mut Ui) -> Option<QueueAction> {
        let colors = palette(ui.visuals());
        let fill = colors.bg.lerp_to_gamma(colors.accent_soft, 0.55);
        let edge = colors.line.lerp_to_gamma(colors.accent, 0.55);
        let mut action = None;
        let card = Frame::new()
            .fill(fill)
            .corner_radius(10)
            .inner_margin(Margin {
                left: 15,
                right: 11,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                self.head(ui, colors);
                ScrollArea::vertical()
                    .id_salt("queued-messages")
                    .max_height(144.)
                    .min_scrolled_height(1.)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.;
                        for (index, text) in self.taken.iter().enumerate() {
                            ui.push_id(("taken", index), |ui| {
                                row(ui, text, 0, Ticks::Queued, Vec::new())
                            });
                        }
                        for (index, message) in self.held.iter().enumerate() {
                            action = self.held_row(ui, index, message).or(action);
                        }
                    });
                action = self.foot(ui, colors).or(action);
            });
        outline(ui.painter(), card.response.rect, fill, edge);
        action
    }

    fn head(&self, ui: &mut Ui, colors: &Palette) {
        let count = self.held.len() + self.taken.len();
        let mut job = LayoutJob::default();
        let mut title = format(semibold(11.), colors.accent, 16.);
        title.extra_letter_spacing = 0.66;
        job.append("QUEUED", 0., title);
        let title = Passage::styled(ui, job, semibold(11.), colors.accent);
        let number = semibold(11.);
        let number = Passage::new(ui, count.to_string(), number, colors.accent, 16., 80.);
        let pill = vec2((number.width() + 10.).max(18.), 16.);
        let width = ui.available_width();
        let (line, response) = ui.allocate_exact_size(vec2(width, 16.), Sense::hover());
        let label = format!("Queued messages, {count}");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
        let place = Rect::from_min_size(line.min + vec2(title.width() + 6., 0.), pill);
        ui.painter().rect_filled(place, 8, colors.accent_soft);
        let inset = (pill.x - number.width()) / 2.;
        number.paint(ui, place.min + vec2(inset, 0.));
        title.paint(ui, line.min);
    }

    fn held_row(&self, ui: &mut Ui, index: usize, message: &Waiting<'_>) -> Option<QueueAction> {
        let place = index + 1;
        let (mut faces, mut actions) = (Vec::new(), Vec::new());
        if self.editable {
            faces.push(
                Face::compact(ui, "Edit", Compact::Row)
                    .named(format!("Edit queued message {place}"))
                    .hint("Put it back in the box to change it"),
            );
            actions.push(QueueAction::Edit(message.id));
        }
        if self.removable {
            faces.push(
                Face::compact(ui, "", Compact::Row)
                    .named(format!("Remove queued message {place}"))
                    .hint("Take it back")
                    .glyph(Glyph::Close),
            );
            actions.push(QueueAction::Remove(message.id));
        }
        let pressed = ui.push_id(("queued", message.id), |ui| {
            row(ui, message.text, message.pictures, Ticks::Waiting, faces)
        });
        pressed.inner.map(|index| actions[index])
    }

    fn foot(&self, ui: &mut Ui, colors: &Palette) -> Option<QueueAction> {
        let name = self.name;
        let (mut text, color) = match (self.note, self.paused) {
            _ if self.held.is_empty() => {
                let them = if self.taken.len() == 1 { "it" } else { "these" };
                (format!("{name} takes {them} in as it works."), colors.muted)
            }
            (Some(note), _) => (format!("It did not go in. {note}"), colors.danger),
            (None, true) => ("Not sent: the task stopped.".to_owned(), colors.muted),
            (None, false) => (
                format!("Goes in when {name} finishes this turn."),
                colors.muted,
            ),
        };
        if self.last().is_some() {
            text.push_str(" Hit ↑ to edit.");
        }
        let mut buttons = Vec::new();
        if !self.held.is_empty() {
            if let Some(release) = self.release {
                let mut face = Face::compact(ui, self.release_label(release), Compact::Plain);
                if release == QueueAction::Interrupt {
                    face = face.hint("Stops the agent and sends what is queued now");
                }
                buttons.push((face, release, self.busy.is_none()));
            }
            if self.held.len() > 1 && self.clearable {
                let face = Face::compact(ui, "Remove all", Compact::Ghost);
                buttons.push((face, QueueAction::RemoveAll, true));
            }
        }
        let words = |ui: &Ui, room| {
            let font = FontId::proportional(12.);
            Passage::new(ui, &text, font, color, 17., room)
        };
        // The words stay on one line as long as they fit beside the buttons.
        let least = words(ui, f32::INFINITY).width() + 4.;
        with_buttons(ui, least, vec2(6., 4.), words, buttons)
    }

    fn release_label(&self, release: QueueAction) -> &'static str {
        match (release, self.busy == Some(release)) {
            (QueueAction::Interrupt, false) => "Interrupt and send",
            (QueueAction::Interrupt, true) => "Interrupting…",
            (_, false) => "Send now",
            (_, true) => "Sending…",
        }
    }

    fn list(self, ui: &mut Ui) -> Option<QueueAction> {
        let density = Density::Touch;
        let colors = palette(ui.visuals());
        let mut action = None;
        Frame::new()
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(8)
            .inner_margin(10)
            .outer_margin(Margin {
                top: 10,
                ..Margin::ZERO
            })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.;
                let title = format!("Queued on {}", self.name);
                super::paragraph(ui, title, display(16.), colors.ink, 20.);
                for (index, message) in self.held.iter().enumerate() {
                    if self.touch_row(ui, colors, index, message) {
                        action = Some(QueueAction::Remove(message.id));
                    }
                }
                if let Some(note) = self.note {
                    Words::Note.show(ui, density, note);
                }
                if let Some(release) = self.release {
                    let label = self.release_label(release);
                    let style = ButtonStyle::Secondary;
                    let ready = self.busy.is_none();
                    if button(ui, density, label, style, ready).clicked() {
                        action = Some(release);
                    }
                }
            });
        action
    }

    fn touch_row(
        &self,
        ui: &mut Ui,
        colors: &Palette,
        index: usize,
        message: &Waiting<'_>,
    ) -> bool {
        let remove = self.removable.then(|| {
            Face::link(ui, Density::Touch, "Remove")
                .named(format!("Remove queued message {}", index + 1))
        });
        let side = remove.as_ref().map_or(0., |face| face.size.x + 8.);
        let tick = Ticks::Waiting.size(Density::Touch);
        let width = ui.available_width();
        let room = width - side - tick.x - 8.;
        let font = FontId::proportional(14.);
        let words = Passage::new(ui, message.text, font, colors.ink, 22., room);
        let least = if remove.is_some() { 48. } else { 0. };
        let height = words.height().max(least).max(tick.y) + 5.;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        ui.painter()
            .hline(rect.x_range(), rect.top() + 0.5, (1_f32, colors.line));
        let middle = rect.center().y + 2.5;
        let id = ui.id().with(("queued", message.id));
        let top = middle - words.height() / 2.;
        words.show(ui, pos2(rect.left(), top), id);
        let place = pos2(rect.left() + room + 8., middle - tick.y / 2.);
        let place = Rect::from_min_size(place, tick);
        let mark = ui.interact(place, id.with("mark"), Sense::hover());
        Ticks::Sent.put(ui, Density::Touch, place, mark);
        remove.is_some_and(|face| {
            let place = pos2(rect.right() - face.size.x, middle - face.size.y / 2.);
            let place = Rect::from_min_size(place, face.size);
            face.place(ui, id.with("remove"), place, self.busy.is_none())
                .clicked()
        })
    }
}

/// A message, its mark and its buttons. Returns which button was pressed.
fn row(ui: &mut Ui, text: &str, pictures: usize, mark: Ticks, buttons: Vec<Face>) -> Option<usize> {
    let colors = palette(ui.visuals());
    let density = Density::Desktop;
    // Two points between two buttons and eight before the first.
    let actions: f32 = buttons.iter().map(|face| face.size.x + 2.).sum();
    let actions = if buttons.is_empty() { 0. } else { actions + 6. };
    let tick = mark.size(density);
    let width = ui.available_width();
    let room = (width - tick.x - 10. - actions).max(40.);
    let (quote, reply) = match togle_session::quote::split_quote(text) {
        Some((quote, reply)) => (Some(quote), reply),
        None => (None, text),
    };
    let quote = quote.map(|quote| {
        let font = FontId::proportional(12.);
        Passage::new(ui, quote, font, colors.muted, 17., room - 10.)
    });
    let words = words(ui, colors, reply, pictures, room);
    let above = quote.as_ref().map_or(0., |quote| quote.height() + 3.);
    let high = buttons.iter().map(|f| f.size.y).fold(tick.y, f32::max);
    let height = (above + words.height()).max(high);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let id = response.id;
    if let Some(quote) = quote {
        let bar = Rect::from_min_size(rect.min, vec2(2., quote.height()));
        let ink = colors.accent.gamma_multiply(0.6);
        ui.painter().rect_filled(bar, 0, ink);
        quote.show(ui, rect.min + vec2(10., 0.), id.with("quote"));
    }
    words.show(ui, rect.min + vec2(0., above), id.with("words"));
    let place = pos2(rect.left() + room + 10., rect.center().y - tick.y / 2.);
    let place = Rect::from_min_size(place, tick);
    let seen = ui.interact(place, id.with("mark"), Sense::hover());
    mark.put(ui, density, place, seen);
    let mut left = rect.right() - actions + 8.;
    let mut pressed = None;
    for (index, face) in buttons.into_iter().enumerate() {
        let place = Rect::from_min_size(pos2(left, rect.top()), face.size);
        left = place.right() + 2.;
        if face
            .place(ui, id.with(("button", index)), place, true)
            .clicked()
        {
            pressed = Some(index);
        }
    }
    pressed
}

fn words(ui: &Ui, colors: &Palette, text: &str, pictures: usize, room: f32) -> Passage {
    let font = FontId::proportional(13.);
    let mut job = LayoutJob::default();
    let text = text.trim();
    job.append(text, 0., format(font.clone(), colors.ink, 19.));
    if pictures > 0 {
        let count = match pictures {
            1 => "1 picture".to_owned(),
            count => format!("{count} pictures"),
        };
        let count = if text.is_empty() {
            count
        } else {
            format!(" · {count}")
        };
        job.append(&count, 0., format(font.clone(), colors.muted, 19.));
    }
    job.wrap.max_width = room;
    Passage::styled(ui, job, font, colors.ink)
}

/// Dashes on three sides, because the messages have not gone in yet. On the
/// left, the solid edge of the person's own words.
fn outline(painter: &Painter, rect: Rect, fill: Color32, ink: Color32) {
    const RADIUS: f32 = 10.;
    let line = rect.shrink(0.5);
    let left = rect.left() + RADIUS;
    let corner = |center: Pos2, from: f32| {
        (0..=8).map(move |step| {
            let angle = (from + step as f32 * 90. / 8.).to_radians();
            center + vec2(angle.cos(), angle.sin()) * (RADIUS - 0.5)
        })
    };
    let mut path = vec![pos2(left, line.top())];
    path.extend(corner(rect.right_top() + vec2(-RADIUS, RADIUS), -90.));
    path.extend(corner(rect.max - vec2(RADIUS, RADIUS), 0.));
    path.push(pos2(left, line.bottom()));
    painter.extend(Shape::dashed_line(&path, Stroke::new(1_f32, ink), 3., 3.));
    let side = Rect::from_min_max(rect.min, pos2(left, rect.bottom()));
    let side = painter.with_clip_rect(side.intersect(painter.clip_rect()));
    side.rect_filled(rect, RADIUS, ink);
    let mut inside = rect.shrink2(vec2(0., 1.));
    inside.min.x += 3.;
    side.rect_filled(inside, RADIUS - 1., fill);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    fn waits(count: usize) -> MessageQueue<'static> {
        let texts = ["First", "Second", "Third"].into_iter().enumerate();
        let held = texts.take(count).map(|(index, text)| Waiting {
            id: index as u64 + 10,
            text,
            pictures: index,
        });
        MessageQueue {
            name: "Claude Code",
            taken: Vec::new(),
            held: held.collect(),
            paused: false,
            note: None,
            release: Some(QueueAction::Interrupt),
            busy: None,
            editable: true,
            removable: true,
            clearable: true,
        }
    }

    #[test]
    fn a_removed_message_leaves_at_once_and_the_rest_waits() {
        let queue = |busy| {
            move |ui: &mut Ui| {
                let queue = MessageQueue {
                    name: "Studio Laptop",
                    release: Some(QueueAction::Send),
                    paused: true,
                    editable: false,
                    clearable: false,
                    busy,
                    ..waits(2)
                };
                queue.show(ui, Density::Touch)
            }
        };
        let stage = Stage::new(360.);
        let calm = stage.show(queue(None));
        assert!(calm.has("Queued on Studio Laptop"));
        let first = ("Remove queued message 1", true);
        let second = ("Remove queued message 2", true);
        assert_eq!(calm.buttons(), [first, second, ("Send now", true)]);
        let pressed = stage.press(second.0, queue(None));
        assert_eq!(pressed, Some(QueueAction::Remove(11)));
        let pressed = stage.press("Send now", queue(None));
        assert_eq!(pressed, Some(QueueAction::Send));
        let sending = stage.show(queue(Some(QueueAction::Send)));
        assert!(sending.has("Sending…") && sending.buttons().iter().all(|(_, ready)| !ready));
        let removing = stage.show(queue(Some(QueueAction::Remove(10))));
        assert_eq!(removing.buttons(), [(first.0, false), ("Send now", false)]);
        assert!(!removing.has("First") && removing.has("Second"));
    }

    #[test]
    fn a_computer_shows_what_waits_and_what_can_be_done_about_it() {
        let stage = Stage::new(620.);
        let card = |change: fn(&mut MessageQueue)| {
            move |ui: &mut Ui| {
                let mut queue = waits(2);
                change(&mut queue);
                queue.show(ui, Density::Desktop)
            }
        };
        let calm = stage.show(card(|_| ()));
        assert!(calm.has("Queued messages, 2") && calm.has("First"));
        assert!(calm.has("Second · 1 picture"));
        assert!(calm.has("Goes in when Claude Code finishes this turn. Hit ↑ to edit."));
        for (name, action) in [
            ("Edit queued message 1", QueueAction::Edit(10)),
            ("Remove queued message 2", QueueAction::Remove(11)),
            ("Interrupt and send", QueueAction::Interrupt),
            ("Remove all", QueueAction::RemoveAll),
        ] {
            assert_eq!(stage.press(name, card(|_| ())), Some(action));
        }
        // The key was pressed, and the turn has not ended yet.
        let stops: fn(&mut MessageQueue) = |queue| queue.busy = Some(QueueAction::Interrupt);
        let buttons = stage.show(card(stops));
        assert!(buttons.buttons().contains(&("Interrupting…", false)));
        assert_eq!(stage.press("Interrupting…", card(stops)), None);
        let stopped = stage.show(card(|queue| {
            queue.paused = true;
            queue.editable = false;
            queue.release = Some(QueueAction::Send);
        }));
        assert!(stopped.has("Not sent: the task stopped.") && stopped.has("Send now"));
        assert!(!stopped.has("Edit queued message 1"));
        let failed = stage.show(card(|queue| {
            queue.note = Some("The agent asks something.");
            queue.held.truncate(1);
            queue.release = None;
        }));
        assert!(failed.says("It did not go in. The agent asks something."));
        assert!(!failed.has("Remove all") && !failed.has("Send now"));
    }

    #[test]
    fn what_the_agent_took_itself_has_no_buttons() {
        let stage = Stage::new(620.);
        let taken = |words: &'static [&'static str]| {
            move |ui: &mut Ui| {
                let queue = MessageQueue {
                    taken: words.to_vec(),
                    ..waits(0)
                };
                queue.show(ui, Density::Desktop)
            }
        };
        let one = stage.show(taken(&["Use the new names"]));
        assert!(one.has("Claude Code takes it in as it works."));
        assert!(one.has("Use the new names") && one.buttons().is_empty());
        let two = stage.show(taken(&["Use the new names", "And the docs"]));
        assert!(two.has("Claude Code takes these in as it works."));
        let none = stage.show(taken(&[]));
        assert!(!none.says("Queued") && none.buttons().is_empty());
        assert_eq!(waits(3).last(), Some(12));
        let fixed = MessageQueue {
            editable: false,
            ..waits(3)
        };
        assert_eq!(fixed.last(), None);
    }
}
