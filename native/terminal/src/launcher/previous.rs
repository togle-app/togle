//! A local, preview-first copy from the earlier Togle Dev workspace.
use super::{Action, Client, Reply, refresh::Errand};
use togle_native_terminal::{
    pages::settings::{Block, Button, End, Line, Row},
    view::Look,
};

/// What someone does with the earlier tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Counts them, or copies them when they were counted.
    Go,
    Cancel,
}

#[derive(Default)]
pub(super) struct PreviousTasks {
    review: Option<String>,
    status: Option<String>,
    error: Option<String>,
    /// What the host still does, and whether it copies the tasks.
    sent: Option<(Errand, bool)>,
}

fn summary(new: usize, existing: usize, linked: usize, missing: usize, applied: bool) -> String {
    let tasks = if new == 1 { "task" } else { "tasks" };
    let mut status = match (new, existing, applied) {
        (0, 0, _) => "There are no earlier tasks to copy.".to_owned(),
        (0, _, _) => "These tasks are already here.".to_owned(),
        (_, _, true) => format!("Copied {new} {tasks} to Tasks."),
        _ => format!("{new} {tasks} ready to copy."),
    };
    if existing > 0 && new > 0 {
        status.push_str(&format!(" {existing} already here."));
    }
    if linked > 0 {
        let noun = if linked == 1 {
            "agent link"
        } else {
            "agent links"
        };
        status.push_str(&format!(" {linked} matching {noun}."));
    }
    if missing > 0 {
        let noun = if missing == 1 {
            "task needs"
        } else {
            "tasks need"
        };
        status.push_str(&format!(" {missing} {noun} an agent linked by hand."));
    }
    status
}

impl PreviousTasks {
    /// Its part of a page.
    pub(super) fn block<K>(&self, of: impl Fn(Step) -> K) -> Block<'static, K> {
        let row = Row::new("Copy earlier tasks").note(
            "Copy tasks and matching agent links from this computer. The original list stays unchanged.",
        );
        let row = if let Some((_, copies)) = &self.sent {
            let words = if *copies {
                "Copying the tasks…"
            } else {
                "Looking for tasks…"
            };
            row.button(Button::new(Look::Text, words, of(Step::Go)).when(false))
        } else if self.review.is_some() {
            row.end(End::Group(vec![
                End::Button(Button::new(Look::Plain, "Cancel", of(Step::Cancel))),
                End::Button(Button::new(Look::Soft, "Copy tasks", of(Step::Go))),
            ]))
        } else {
            row.button(Button::new(Look::Text, "Review tasks", of(Step::Go)))
        };
        Block::new("Earlier Togle Dev tasks")
            .line(row)
            .lines(self.status.clone().map(Line::Small))
            .lines(self.error.clone().map(Line::Problem))
    }

    /// Asks the host once. [`PreviousTasks::settle`] takes its answer.
    pub(super) fn act(&mut self, client: &mut Client, step: Step) {
        if self.sent.is_some() {
            return;
        }
        let review = self.review.take();
        *self = Self::default();
        if step == Step::Cancel {
            return;
        }
        let copies = review.is_some();
        let action = Action::PreviousTasks { review };
        let sent = match copies {
            true => Errand::start(client, action),
            false => Errand::read(client, action),
        };
        self.sent = Some((sent, copies));
    }

    /// Takes the answer once it is there. Says whether tasks were copied.
    pub(super) fn settle(&mut self, client: &Client) -> bool {
        let sent = self.sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return false;
        };
        let copies = self.sent.take().is_some_and(|(_, copies)| copies);
        match reply {
            Ok(Reply::PreviousTasks {
                new,
                existing,
                linked,
                missing,
                review,
                applied,
            }) => {
                self.status = Some(summary(new, existing, linked, missing, applied));
                self.review = (!applied && new > 0).then_some(review);
                return applied;
            }
            Ok(Reply::Error(error)) => self.error = Some(error),
            _ if copies => {
                let words = "Togle did not confirm the copy. Review the tasks again.";
                self.error = Some(words.into());
            }
            _ => self.error = Some("Could not check the earlier tasks. Try again.".into()),
        }
        false
    }
}

#[test]
fn earlier_tasks_are_copied_once_and_hold_no_frame() {
    use crate::made_up_host::Held;
    let host = Held::start(|action| {
        let Action::PreviousTasks { review } = action else {
            panic!("another request")
        };
        Some(Reply::PreviousTasks {
            new: 2,
            existing: 0,
            linked: 0,
            missing: 0,
            applied: review.is_some(),
            review: "r1".into(),
        })
    });
    let (mut client, _window) = host.client();
    let mut tasks = PreviousTasks::default();
    for copied in [false, true] {
        host.hold(true);
        for _ in 0..3 {
            tasks.act(&mut client, Step::Go);
            assert!(!tasks.settle(&client));
        }
        // It can't be called off any more.
        tasks.act(&mut client, Step::Cancel);
        host.hold(false);
        let done = Held::until(|| {
            let done = tasks.settle(&client);
            tasks.sent.is_none().then_some(done)
        });
        assert_eq!(done, copied);
        assert_eq!(tasks.review.is_some(), !copied);
    }
    assert_eq!(tasks.status.as_deref(), Some("Copied 2 tasks to Tasks."));
    assert_eq!(host.asked(), ["PreviousTasks"; 2]);
}

#[test]
fn review_distinguishes_new_tasks_duplicates_and_missing_agents() {
    assert_eq!(summary(0, 1, 0, 0, false), "These tasks are already here.");
    let text = summary(2, 1, 1, 1, false);
    assert!(text.contains("2 tasks ready") && text.contains("1 already here"));
    assert!(text.contains("1 matching agent link.") && text.contains("1 task needs"));
    assert!(summary(1, 0, 0, 0, true).starts_with("Copied 1 task"));
}
