//! What stands in the conversation: what a model answered with everything
//! that came along, the answers of the window, and what Geni does now.
use super::{Act, Destination, Drawing, Geni, Surroundings, assistant, context};
use crate::geni::{Client, Pending, facts::Thing, screen_name};
use assistant::{
    Past, ScheduleReview, runs_on,
    work::{self, Pick, Work},
};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::geni::{Answer, Button, Choice, End, Mark, Part, Review, Row, Step, Turn, plain},
    ui::{AgentMark, Symbol, title_without_provider},
    view::{self, Look},
};
use togle_session::{
    GeniScreen,
    geni_work::{self, Outcome, Show},
};

pub(super) type Parts<'a> = Vec<Part<'a, Act>>;

/// The question as the conversation shows it.
pub(super) fn asked(sent: &str) -> String {
    assistant::display_input(context::question(sent)).to_owned()
}

impl Geni {
    /// The oldest turn comes first, and the last one stands open. Its form
    /// changes `time`.
    pub(super) fn turns<'a>(
        &self,
        draw: &Drawing<'_>,
        host: &str,
        time: &'a mut String,
    ) -> Vec<Turn<'a, Act>> {
        let count = self.messages.past().len();
        let mut time = Some(time);
        let mut turns = Vec::with_capacity(count + 1);
        for (index, past) in self.messages.past().enumerate() {
            let last = !self.waits_here() && index + 1 == count;
            let shown = last || past.known.is_none() && self.sight.unfolded.contains(&past.key);
            let answer = match past.known {
                Some(_) if !shown => Answer::Folded("Show current result".to_owned()),
                None if !shown => Answer::Folded("Show answer".to_owned()),
                Some(known) => Answer::Open(self.local(draw, known, past.key, time.take())),
                None => Answer::Open(self.told(draw, host, &past, last)),
            };
            turns.push(Turn {
                question: Some(asked(past.question)),
                answer,
                copy: shown && !past.answer.trim().is_empty(),
            });
        }
        if let Some(pending) = self.pending.as_ref().filter(|_| self.waits_here()) {
            turns.push(Turn {
                question: Some(asked(&pending.message)),
                answer: Answer::Open(working(pending)),
                copy: false,
            });
        }
        turns
    }

    fn told<'a>(&self, draw: &Drawing<'_>, host: &str, past: &Past<'_>, last: bool) -> Parts<'a> {
        let mut parts = Vec::new();
        if !past.answer.trim().is_empty() {
            parts.push(Part::Prose(past.key, past.answer.to_owned()));
        }
        if let Some(topic) = self.topic(draw.around.around)
            && let Thing::Letter(key) = &topic.thing
            && let Some(reply) = reply_in(past.answer)
        {
            let words = match topic.drafted {
                true => "Replace my draft",
                false => "Use draft",
            };
            let take = Act::go(Destination::UseReply(key.clone(), reply));
            parts.push(Part::Button(Button::new(Look::Soft, words, take)));
        }
        if let Some(status) = past.status {
            let review = self.messages.schedule_review().filter(|_| last);
            parts.extend(self.schedule_answer(host, status, review));
        }
        if let Some((outcome, fresh)) = past.outcome {
            self.outcome(host, outcome, fresh, &mut parts);
            if last && draw.blank {
                parts.extend(outcome.replies.iter().map(|words| {
                    Part::Step(Step {
                        words: words.clone(),
                        symbol: Symbol::ArrowRight,
                        size: 14.,
                        press: Act::Pick(Pick::Draft(words.clone())),
                    })
                }));
            }
        }
        if let Some(screen) = self.offered_screen.filter(|_| last) {
            let words = match screen {
                GeniScreen::AiConnection => "Set up AI".to_owned(),
                screen => format!("Open {}", screen_name(screen)),
            };
            let button = Button::new(Look::Soft, words, Act::Screen(screen));
            parts.push(Part::Button(button));
        }
        parts
    }

    /// Someone chose a worker in the review that is open.
    pub(super) fn mark_worker(&mut self, worker: String) {
        let ticket = self.messages.schedule_ticket().map(str::to_owned);
        self.sight.worker = ticket.map(|ticket| (ticket, worker));
    }

    /// What the host says about a schedule. It takes the answer to the last
    /// question only.
    fn schedule_answer<'a>(
        &self,
        host: &str,
        status: &str,
        review: Option<ScheduleReview<'_>>,
    ) -> Parts<'a> {
        let Some(review) = review else {
            let view = Button::new(Look::Soft, "View schedule", Act::go(Destination::Scheduled));
            return vec![
                Part::Title("Scheduled tasks".to_owned()),
                plain(status),
                Part::Button(view),
            ];
        };
        if review.expired {
            let words = "This schedule review expired. Request a new review.";
            return vec![plain(status), Part::Warning(words.to_owned())];
        }
        let marked = self.sight.worker.as_ref();
        let marked =
            marked.filter(|(ticket, _)| self.messages.schedule_ticket() == Some(ticket.as_str()));
        let place = |(_, worker): &(String, String)| {
            let mut options = review.options.iter();
            options.position(|one| one == worker)
        };
        let chosen = marked.and_then(place).unwrap_or(0);
        let choices = review.options.iter().enumerate();
        let choices = choices.map(|(index, worker)| Choice {
            words: worker.clone(),
            on: index == chosen,
            press: Act::Worker(worker.clone()),
        });
        let yes = match review.confirm {
            Some(words) => (words, words.to_owned()),
            None => ("Use this agent", (chosen + 1).to_string()),
        };
        vec![Part::Review(Review {
            title: format!("Schedule on {host}"),
            facts: vec![status.to_owned()],
            choices: choices.collect(),
            buttons: vec![
                Button::new(Look::Primary, yes.0, Act::Answer(yes.1)),
                Button::new(Look::Text, "Cancel", Act::Answer("Cancel".to_owned())),
            ],
        })]
    }

    /// The sessions behind an answer, the page that shows more, and what
    /// Geni can do after a yes.
    fn outcome(&self, host: &str, outcome: &Outcome, fresh: bool, parts: &mut Parts<'_>) {
        if !outcome.missing.is_empty() {
            let names = outcome.missing.join(", ");
            parts.push(Part::Small(format!("No reply from {names}")));
        }
        parts.extend(outcome.sources.iter().map(|row| {
            let title = title_without_provider(&row.title, Some(row.agent));
            let target = row.target.clone();
            Part::Row(Row {
                mark: Mark::Tool(AgentMark::from(row.agent)),
                title: title.to_owned(),
                strong: false,
                detail: runs_on(row, title, host),
                end: End::Arrow(14.),
                press: Act::Pick(Pick::Show(Show::Session { target })),
            })
        }));
        if fresh {
            parts.extend(outcome.reviews.iter().map(|review| self.offer(review)));
        } else if !outcome.reviews.is_empty() {
            let words = "This review expired. Ask for a new one.";
            parts.push(Part::Small(words.to_owned()));
        }
        if let Some(show) = &outcome.show
            && let Some(words) = work::link(show)
        {
            let press = Act::Pick(Pick::Show(show.clone()));
            parts.push(Part::Button(Button::new(Look::Soft, words, press)));
        }
    }

    /// A review that the answer shows as a whole takes the yes right there.
    /// Any other one has a page of its own.
    fn offer<'a>(&self, review: &geni_work::Review) -> Part<'a, Act> {
        let free = !self.work.writing();
        if !Work::plain(review) || review.confirm.is_empty() {
            let press = Act::Pick(Pick::Review(Box::new(review.clone())));
            let button = Button::new(Look::Soft, review.button.clone(), press);
            return Part::Button(button.enabled(free));
        }
        let facts = review.facts.iter().map(|fact| {
            if fact.label.is_empty() {
                fact.value.clone()
            } else {
                format!("{}: {}", fact.label, fact.value)
            }
        });
        let mut facts: Vec<_> = facts.collect();
        if !review.runs_on.is_empty() {
            facts.push(format!("Runs on {}", review.runs_on));
        }
        let yes = if self.work.approving() == Some(&review.ticket) {
            format!("Waiting for {}…", review.runs_on)
        } else {
            review.confirm.clone()
        };
        let no = review.cancel.clone().unwrap_or_else(|| "Not now".into());
        Part::Review(Review {
            title: review.title.clone(),
            facts,
            choices: Vec::new(),
            buttons: vec![
                Button::new(Look::Primary, yes, Act::Approve(Box::new(review.clone())))
                    .enabled(free),
                Button::new(Look::Text, no, Act::Decline(review.ticket.clone())).enabled(free),
            ],
        })
    }

    /// Opens an earlier answer again. One of the window tells what is true
    /// now, so it is asked anew.
    pub(super) fn unfold(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        index: usize,
    ) -> Option<Destination> {
        let past = self.messages.past().nth(index)?;
        if past.known.is_some() {
            let words = past.question.to_owned();
            return self.say(client, around, words, None);
        }
        let key = past.key;
        self.sight.unfolded.insert(key);
        None
    }
}

/// The reply that an answer holds: the words of its only quote.
fn reply_in(answer: &str) -> Option<String> {
    let quoted = |line: &str| {
        let words = line.trim().strip_prefix('>')?;
        Some(words.trim().to_owned())
    };
    let mut lines = answer.lines().skip_while(|line| quoted(line).is_none());
    let mut reply = Vec::new();
    for line in lines.by_ref() {
        match quoted(line) {
            Some(words) => reply.push(words),
            // A gap between two paragraphs of the same reply.
            None if line.trim().is_empty() => reply.push(String::new()),
            None => break,
        }
    }
    // Two quotes leave open which one is the reply.
    if lines.any(|line| quoted(line).is_some()) {
        return None;
    }
    let reply = reply.join("\n").trim().to_owned();
    (!reply.is_empty()).then_some(reply)
}

/// What Geni does now, below the part of the answer that exists.
fn working<'a>(pending: &Pending) -> Parts<'a> {
    let progress = pending.progress.as_ref();
    let text = progress.map_or("", |now| now.text.trim());
    let words = match pending
        .says()
        .or(progress.and_then(|now| now.stage.words()))
    {
        Some(words) => words,
        None if text.is_empty() => "Working",
        None => "Writing",
    };
    let now = Part::Working {
        words: format!("{words}…"),
        phase: view::phase(pending.ticket.unwrap_or_default()),
    };
    if text.is_empty() {
        return vec![now];
    }
    let key = Id::new(("preview", pending.ticket));
    vec![Part::Prose(key, text.to_owned()), now]
}

#[cfg(test)]
mod tests {
    use super::{Geni, Part, reply_in};
    use togle_session::{
        geni_workspace::{Answer, Control},
        schedules::chat::Reply,
    };

    /// The host asks which worker takes a schedule, and later asks again.
    #[test]
    fn a_marked_worker_belongs_to_its_own_review() {
        let ask = |geni: &mut Geni, ticket: &str, workers: [&str; 2]| {
            let answer = Answer {
                text: "Choose one".into(),
                control: Control::Schedule,
                schedule: Some(Reply::Choose {
                    ticket: ticket.into(),
                    description: "Every day at 9".into(),
                    workers: workers.map(str::to_owned).to_vec(),
                }),
            };
            let prompt = "Check my email every day".to_owned();
            geni.messages.workspace_answer(prompt, answer, None);
        };
        let marked = |geni: &Geni| {
            let review = geni.messages.schedule_review();
            let parts = geni.schedule_answer("VEGA", "Every day at 9", review);
            let review = parts.into_iter().find_map(|part| match part {
                Part::Review(review) => Some(review),
                _ => None,
            });
            let mut choices = review.expect("a review").choices.into_iter();
            choices.find(|one| one.on).map(|one| one.words)
        };
        let mut geni = Geni::default();
        ask(&mut geni, "one", ["Codex · Work", "Claude Code · Home"]);
        assert_eq!(marked(&geni).as_deref(), Some("Codex · Work"));
        geni.mark_worker("Claude Code · Home".into());
        assert_eq!(marked(&geni).as_deref(), Some("Claude Code · Home"));
        ask(&mut geni, "two", ["Codex · Work", "Claude Code · Home"]);
        assert_eq!(marked(&geni).as_deref(), Some("Codex · Work"));
    }

    #[test]
    fn a_reply_is_the_only_quote_of_an_answer() {
        let answer =
            "Avery asks about Friday.\n\n> Hi Avery,\n>\n> Friday sounds great.\n\nShorter?";
        assert_eq!(
            reply_in(answer).as_deref(),
            Some("Hi Avery,\n\nFriday sounds great.")
        );
        let gap = "> Hi Avery,\n\n> Friday sounds great.";
        assert_eq!(
            reply_in(gap).as_deref(),
            Some("Hi Avery,\n\nFriday sounds great.")
        );
        for answer in [
            "Avery asks about Friday.",
            "> Avery wrote this.\n\nYour reply:\n\n> Yes.",
            ">",
            "",
        ] {
            assert_eq!(reply_in(answer), None, "{answer}");
        }
    }
}
