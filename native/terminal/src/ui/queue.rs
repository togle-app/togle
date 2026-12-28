//! Messages that wait until the agent can take them. The desktop shows them
//! over the reply box, and the phone at the end of the conversation.
use super::{Density, Symbol, Ticks, banner::place};
use crate::{
    theme::Palette,
    view::{self, *},
};
use egui::Ui;
use taffy::prelude::AlignItems;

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
        let p = view::colors(ui);
        let card = block()
            .pad((12., 14.))
            .radius(13.)
            .border(1., p.line)
            .fill(p.paper);
        let card = match density {
            Density::Desktop => self.card(p, card),
            Density::Touch => self.list(p, card),
        };
        place(ui, "queue", card)
    }

    fn card<'b>(&self, p: &'static Palette, card: El<'b, QueueAction>) -> El<'b, QueueAction> {
        let count = self.held.len() + self.taken.len();
        let number = flex()
            .center()
            .min_w(19.)
            .h(19.)
            .pad((0., 5.))
            .radius(10.)
            .fill(p.tint)
            .ink(p.accent)
            .font(11., 610)
            .line(1.)
            .kid(text(count.to_string()));
        let title = row()
            .gap(7.)
            .kids([strong(p, "Queued").px(13.), number])
            .label(format!("Queued messages, {count}"));
        let taken = self.taken.iter().enumerate().map(|(index, text)| {
            let row = message(p, text, 0, (Ticks::Queued, Density::Desktop));
            row.id(("taken", index))
        });
        let held = self.held.iter().enumerate().map(|(index, waits)| {
            let place = index + 1;
            message(
                p,
                waits.text,
                waits.pictures,
                (Ticks::Waiting, Density::Desktop),
            )
            .kid_if(self.editable, || {
                btn(p, Look::Quiet, "Edit")
                    .min_h(26.)
                    .pad((3., 7.))
                    .label(format!("Edit queued message {place}"))
                    .tip("Put it back in the box to change it")
                    .on(QueueAction::Edit(waits.id))
            })
            .kid_if(self.removable, || {
                let label = format!("Remove queued message {place}");
                btn_icon(p, Look::Quiet, Symbol::SmallX, 15., label)
                    .square(26.)
                    .min_h(26.)
                    .tip("Take it back")
                    .on(QueueAction::Remove(waits.id))
            })
            .id(("queued", waits.id))
        });
        let list = col()
            .align(AlignItems::STRETCH)
            .gap(4.)
            .mt(8.)
            .max_h(144.)
            .scroll()
            .id("queued-messages")
            .kids(taken)
            .kids(held);
        card.kids([title, list, self.foot(p)])
    }

    /// When they go in, and what someone can do about that.
    fn foot<'b>(&self, p: &'static Palette) -> El<'b, QueueAction> {
        let name = self.name;
        let (mut words, ink) = match (self.note, self.paused) {
            _ if self.held.is_empty() => {
                let them = if self.taken.len() == 1 { "it" } else { "these" };
                (format!("{name} takes {them} in as it works."), p.muted)
            }
            (Some(note), _) => (note.to_owned(), p.muted),
            (None, true) => ("Not sent: the task stopped.".to_owned(), p.muted),
            (None, false) => (format!("Goes in when {name} finishes this turn."), p.muted),
        };
        if self.last().is_some() {
            words.push_str(" Press ↑ to edit.");
        }
        let release = self.release.filter(|_| !self.held.is_empty());
        let release = release.map(|release| {
            let stops = release == QueueAction::Interrupt;
            self.release(p, release).when(stops, |el| {
                el.tip("Stops the agent and sends what is queued now")
            })
        });
        let all = self.held.len() > 1 && self.clearable;
        row()
            .wrap()
            .gaps(4., 8.)
            .mt(8.)
            // Below this width the buttons get a row of their own.
            .kid(
                text(words)
                    .px(12.)
                    .line(1.5)
                    .ink(ink)
                    .flexes(1., 1., 240.)
                    .min_w(0.),
            )
            .maybe(release.map(|el| el.min_h(28.).pad((4., 10.)).px(12.5)))
            .kid_if(all, || {
                btn(p, Look::Quiet, "Remove all")
                    .min_h(28.)
                    .on(QueueAction::RemoveAll)
            })
    }

    /// The button that sends what waits.
    fn release<'b>(&self, p: &'static Palette, release: QueueAction) -> El<'b, QueueAction> {
        let label = match (release, self.busy == Some(release)) {
            (QueueAction::Interrupt, false) => "Interrupt and send",
            (QueueAction::Interrupt, true) => "Interrupting…",
            (_, false) => "Send now",
            (_, true) => "Sending…",
        };
        btn(p, Look::Outline, label)
            .disabled(self.busy.is_some())
            .on(release)
    }

    fn list<'b>(&self, p: &'static Palette, card: El<'b, QueueAction>) -> El<'b, QueueAction> {
        let rows = self.held.iter().enumerate().map(|(index, waits)| {
            message(p, waits.text, waits.pictures, (Ticks::Sent, Density::Touch))
                .kid_if(self.removable, || {
                    btn(p, Look::Text, "Remove")
                        .min_h(44.)
                        .label(format!("Remove queued message {}", index + 1))
                        .disabled(self.busy.is_some())
                        .on(QueueAction::Remove(waits.id))
                })
                .id(("queued", waits.id))
        });
        let title = strong(p, format!("Queued on {}", self.name)).px(14.);
        card.mt(10.)
            .kid(title)
            .kid(col().align(AlignItems::STRETCH).gap(4.).mt(6.).kids(rows))
            .maybe(self.note.map(|note| small(p, note).mt(6.)))
            .maybe(self.release.map(|release| {
                let button = self.release(p, release).min_h(44.);
                row().mt(8.).kid(button)
            }))
    }
}

/// A message, what it quotes and its mark. Its buttons come after that.
fn message<'a>(
    p: &'static Palette,
    all: &str,
    pictures: usize,
    (mark, density): (Ticks, Density),
) -> El<'a, QueueAction> {
    let (quote, reply) = match togle_session::quote::split_quote(all) {
        Some((quote, reply)) => (Some(quote), reply),
        None => (None, all.trim()),
    };
    let count = match pictures {
        0 => None,
        1 => Some("1 picture".to_owned()),
        many => Some(format!("{many} pictures")),
    };
    let count = count.map(|count| match reply {
        "" => count,
        _ => format!(" · {count}"),
    });
    let count = count.map(|count| span(count).ink(p.muted));
    let words = rich([span(reply)].into_iter().chain(count))
        .px(13.)
        .line(1.5)
        .ink(p.ink);
    let quote = quote.map(|quote| {
        small(p, quote)
            .pad((0., 0., 0., 9.))
            .border_l(2., p.accent_line)
            .mb(3.)
    });
    let size = mark.size(density);
    let tick = widget(move |ui: &mut Ui| {
        mark.show(ui, density);
    });
    row()
        .gap(8.)
        .kid(block().grow().maybe(quote).kid(words))
        .kid(tick.w(size.x).h(size.y).fixed())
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
        assert!(!removing.says("First") && removing.says("Second"));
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
        assert!(calm.has("Goes in when Claude Code finishes this turn. Press ↑ to edit."));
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
        assert!(failed.says("The agent asks something."));
        assert!(!failed.says("It did not go in."));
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
