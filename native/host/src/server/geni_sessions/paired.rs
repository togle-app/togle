//! The linked agents that run on paired computers. Their computers answer on
//! their own time, so a later request takes what arrived.
use super::{Host, Known, account_name, folder_name, shown};
use crate::{
    cli::goals::clipped,
    geni::{
        goals::{
            act::Act,
            remote::{Fleet, Ordered, Reading},
        },
        team,
    },
};
use anyhow::Result;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use togle_session::{
    AgentStatus,
    geni_work::{Detail, Line},
    goals::{GoalState, GoalTarget, SessionUpdate},
    team::{Agent, Closed, Key, Receipt, Said},
};

/// How old a computer's report may be before it is asked again.
const AGE: Duration = Duration::from_secs(10);

/// How long a message may be in neither the queue nor the conversation. The
/// agent takes it out of the queue before its record of the turn shows it.
const UNSEEN: Duration = Duration::from_secs(60);

/// Who a message to a paired computer is from, as its agent reads it.
const NAME: &str = "Geni";

#[derive(Default)]
pub(super) struct Paired {
    /// The phone that the current request is for. It sees what the other
    /// computers show it, which may be less than this one sees.
    pub(super) phone: Option<String>,
    fleet: Fleet,
    orders: Vec<Order>,
    reads: Vec<Check>,
    unseen: Vec<Missed>,
}

/// A message to an agent that was in neither place at the last look, and
/// since when.
type Missed = (String, Key, Instant);

/// A message on its way to a paired computer.
struct Order {
    lead: u64,
    talk: String,
    key: Key,
    wait: Ordered,
}

/// A look at whether a waiting message arrived.
struct Check {
    lead: u64,
    talk: String,
    key: Key,
    words: String,
    wait: Reading,
    started: Instant,
}

/// The start of a message on one line, as a paired computer shows it.
fn start_of(text: &str) -> String {
    let line = clipped(text, Detail::LINE);
    line.trim_end_matches('…').chars().take(150).collect()
}

/// Whether a line of a paired computer has this message from a Geni session.
/// Its computer writes above it who it is from, and types the messages that
/// waited together as one. The session may have another name by now.
fn has(line: &str, text: &str) -> bool {
    let from = format!("{} Geni · ", togle_session::assistant::on_behalf(NAME));
    let (line, cut) = match line.strip_suffix('…') {
        Some(line) => (line, true),
        None => (line, false),
    };
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    line.match_indices(&from).any(|(at, from)| {
        let rest = line[at + from.len()..].split_once(" › ");
        let said = rest.map_or("", |(_, said)| said);
        said.starts_with(text) || cut && said.chars().count() >= 20 && text.starts_with(said)
    })
}

/// Where a message stands in what its computer says about the agent. `None`
/// when it neither waits there nor arrived.
fn stands(queue: &[String], messages: &[Line], text: &str) -> Option<Receipt> {
    if queue.iter().any(|line| has(line, text)) {
        return Some(Receipt::Queued);
    }
    let mut said = messages.iter().filter(|line| line.user);
    said.any(|line| has(&line.text, text))
        .then_some(Receipt::Received)
}

/// Notes that a message was in neither place, and says whether that has been
/// so for too long.
fn lost(unseen: &mut Vec<Missed>, talk: &str, key: &Key) -> bool {
    let this = |row: &Missed| row.0 == talk && row.1 == *key;
    let Some(at) = unseen.iter().position(this) else {
        unseen.push((talk.to_owned(), key.clone(), Instant::now()));
        return false;
    };
    let over = unseen[at].2.elapsed() >= UNSEEN;
    if over {
        unseen.remove(at);
    }
    over
}

fn agent(update: &SessionUpdate, computer: &str) -> Known {
    let row = &update.session;
    let status = match row.state {
        GoalState::Waiting => AgentStatus::Waiting,
        GoalState::Working => AgentStatus::Working,
        GoalState::Idle => AgentStatus::Idle,
        GoalState::Terminal => AgentStatus::Ready,
    };
    let marks = update.marks.as_deref();
    let takes = marks.is_some_and(|marks| marks.takes) || row.can_send;
    // A conversation that no agent there runs now, or a Geni session of that
    // computer, takes no messages from this one.
    let running = marks.is_none_or(|marks| !marks.resting);
    let leads = marks.is_some_and(|marks| marks.leads);
    let status = if running {
        status
    } else {
        AgentStatus::Stopped
    };
    let project = row
        .project
        .strip_prefix(&format!("{computer} · "))
        .unwrap_or(&row.project);
    let report = match status {
        AgentStatus::Waiting => Some("Waiting for you in its terminal.".to_owned()),
        _ => update
            .detail
            .as_deref()
            .and_then(|words| shown(words, Agent::REPORT)),
    };
    let agent = Agent {
        key: Key {
            host: row.target.host.clone(),
            session: row.target.session,
        },
        title: shown(&row.title, 180).unwrap_or_else(|| "Agent".into()),
        provider: row.agent,
        account: marks
            .and_then(|marks| marks.account.as_deref())
            .and_then(account_name),
        computer: shown(computer, 120).unwrap_or_else(|| "Computer".into()),
        project: folder_name(Path::new(project)),
        status,
        report,
        closed: if !running {
            Some(Closed::Stopped)
        } else if leads || !takes {
            Some(Closed::Terminal)
        } else {
            None
        },
    };
    Known { agent, running }
}

/// Whether a Geni session here can lead this agent.
fn ordinary(update: &SessionUpdate) -> bool {
    let marks = update.marks.as_deref();
    marks.is_none_or(|marks| !marks.resting && !marks.leads)
}

impl Host {
    pub(super) fn ask_paired(&mut self) {
        let paired = &mut self.leading.paired;
        paired.fleet.settled(paired.phone.as_deref());
        paired
            .fleet
            .refresh(&self.reach_setup, paired.phone.as_deref(), AGE);
    }

    /// Asks again now, after something started there.
    pub(super) fn relist(&mut self) {
        let paired = &mut self.leading.paired;
        let phone = paired.phone.as_deref();
        paired
            .fleet
            .refresh(&self.reach_setup, phone, Duration::ZERO);
    }

    pub(super) fn ask_paired_if_linked(&mut self, lead: u64) -> Result<()> {
        let team = self.leading.book.lead(lead)?;
        if team.is_some_and(|team| team.links.iter().any(|link| link.key.host.is_some())) {
            self.ask_paired();
        }
        Ok(())
    }

    pub(super) fn silent_computers(&mut self) -> Vec<String> {
        let paired = &self.leading.paired;
        paired
            .fleet
            .missing(paired.phone.as_deref())
            .into_iter()
            .filter_map(|name| shown(&name, 120))
            .collect()
    }

    pub(super) fn paired_candidates(&mut self) -> Vec<Known> {
        let paired = &self.leading.paired;
        paired
            .fleet
            .rows(paired.phone.as_deref(), true)
            .iter()
            .filter(|found| ordinary(&found.update))
            .map(|found| agent(&found.update, &found.computer))
            .collect()
    }

    fn paired_row(&self, key: &Key) -> Option<GoalTarget> {
        let paired = &self.leading.paired;
        let rows = paired.fleet.rows(paired.phone.as_deref(), true);
        rows.into_iter()
            .map(|found| found.update.session)
            .find(|row| {
                row.target.session == key.session && row.target.host.as_ref() == key.host.as_ref()
            })
            .map(|row| row.target)
    }

    pub(super) fn known_paired(&mut self, key: &Key) -> Option<Known> {
        let paired = &self.leading.paired;
        let rows = paired.fleet.rows(paired.phone.as_deref(), true);
        rows.iter()
            .map(|found| agent(&found.update, &found.computer))
            .find(|known| known.agent.key == *key)
    }

    /// Sends one message there. `None` while its computer has not answered.
    pub(super) fn deliver_paired(
        &mut self,
        lead: u64,
        talk: &str,
        key: &Key,
        words: String,
    ) -> Option<Receipt> {
        let refused = |text: &str| {
            Some(Receipt::Refused {
                text: team::cut(text, 200),
            })
        };
        let Some(target) = self.paired_row(key) else {
            return refused("That computer did not answer.");
        };
        let host = target.host.clone().unwrap_or_default();
        let paired = &self.leading.paired;
        let phone = paired.phone.as_deref();
        let computer = paired.fleet.computer(phone, &host).cloned();
        let Some(computer) = computer else {
            return refused("That computer did not answer.");
        };
        let act = Act::Send { text: words };
        match Ordered::act(&self.reach_setup, &computer, &target, None, NAME, act) {
            Ok(wait) => {
                self.leading.paired.orders.push(Order {
                    lead,
                    talk: talk.to_owned(),
                    key: key.clone(),
                    wait,
                });
                None
            }
            Err(error) => refused(&crate::credentials::redacted(&error.to_string(), 200)),
        }
    }

    pub(super) fn settle_paired(&mut self, lead: u64) -> Result<()> {
        let mut settled = Vec::new();
        self.leading.paired.orders.retain(|order| {
            let Some(answer) = order.wait.poll() else {
                return true;
            };
            // Its computer took it. A look there says when the agent has it.
            let receipt = match answer {
                Ok(_) => Receipt::Queued,
                Err(_) => Receipt::Unconfirmed { dismissed: false },
            };
            settled.push((order.lead, order.talk.clone(), order.key.clone(), receipt));
            false
        });
        let Paired { reads, unseen, .. } = &mut self.leading.paired;
        reads.retain(|check| {
            let found = match check.wait.poll() {
                None if check.started.elapsed() < Duration::from_secs(30) => return true,
                Some(Ok(detail)) => stands(&detail.queue, &detail.messages, &check.words),
                _ => None,
            };
            let receipt = match found {
                Some(receipt) => {
                    unseen.retain(|row| row.0 != check.talk || row.1 != check.key);
                    receipt
                }
                None if lost(unseen, &check.talk, &check.key) => {
                    Receipt::Unconfirmed { dismissed: false }
                }
                None => return false,
            };
            settled.push((check.lead, check.talk.clone(), check.key.clone(), receipt));
            false
        });
        for (lead, talk, key, receipt) in settled {
            // Settling takes only what still waited.
            self.leading.book.edit(lead, &talk, |talk| {
                let entry = talk.entries.iter_mut().find(|row| row.item.key == key);
                if let Some(Said::Sent { receipt: now, .. }) =
                    entry.map(|entry| &mut entry.item.said)
                    && matches!(now, Receipt::Sending | Receipt::Queued)
                {
                    *now = receipt;
                }
            })?;
        }
        self.look_after_paired(lead)
    }

    /// Looks again at what waits on a paired computer. A message that nobody
    /// follows any more has an unknown end.
    fn look_after_paired(&mut self, lead: u64) -> Result<()> {
        let Some(team) = self.leading.book.lead(lead)?.cloned() else {
            return Ok(());
        };
        let mut waiting = Vec::new();
        for talk in self.leading.book.talks(lead)? {
            for entry in &talk.entries {
                let Said::Sent { text, receipt } = &entry.item.said else {
                    continue;
                };
                let open = matches!(receipt, Receipt::Sending | Receipt::Queued);
                if open && entry.item.key.host.is_some() {
                    let words = start_of(text);
                    waiting.push((
                        talk.id.clone(),
                        entry.item.key.clone(),
                        words,
                        receipt.clone(),
                    ));
                }
            }
        }
        for (talk, key, words, receipt) in waiting {
            let paired = &self.leading.paired;
            let followed = |other: &str, theirs: &Key| other == talk && *theirs == key;
            if paired.orders.iter().any(|o| followed(&o.talk, &o.key))
                || paired.reads.iter().any(|c| followed(&c.talk, &c.key))
            {
                continue;
            }
            let allowed = !team.paused && team.link(&key).is_some_and(|link| !link.read_only);
            // A message that was still on its way when this computer started
            // again may or may not have arrived.
            let gone = !allowed || receipt == Receipt::Sending;
            let row = self.paired_row(&key);
            let host = key.host.clone().unwrap_or_default();
            let phone = self.leading.paired.phone.as_deref();
            let computer = self.leading.paired.fleet.computer(phone, &host).cloned();
            let wait = match (gone, &row, &computer) {
                (false, Some(target), Some(computer)) => {
                    Reading::start(&self.reach_setup, computer, target, None).ok()
                }
                _ => None,
            };
            match wait {
                Some(wait) => self.leading.paired.reads.push(Check {
                    lead,
                    talk,
                    key,
                    words,
                    wait,
                    started: Instant::now(),
                }),
                // Its computer may still answer the next time.
                None if !gone && !lost(&mut self.leading.paired.unseen, &talk, &key) => {}
                None => {
                    self.leading.book.settle(
                        lead,
                        &talk,
                        &key,
                        Receipt::Unconfirmed { dismissed: false },
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::scripted::{Cli, Mode},
        server::geni_sessions::said_by,
    };
    use togle_session::{Provider, geni_work::Marks, goals::GoalSession};

    fn update(marks: Marks) -> SessionUpdate {
        SessionUpdate {
            updated_at: 1,
            session: GoalSession {
                target: GoalTarget {
                    host: Some("b".repeat(32)),
                    session: 7,
                    version: "1".into(),
                },
                title: "Release checks".into(),
                project: "Remote PC · Shop".into(),
                agent: Provider::Codex,
                state: GoalState::Working,
                review: None,
                can_send: true,
            },
            detail: None,
            marks: Some(Box::new(marks)),
        }
    }

    /// GEN-11: a Geni session of that computer and a conversation that no
    /// agent runs there are no children here.
    #[test]
    fn only_running_agents_of_a_paired_computer_can_be_led() {
        let taking = || Marks {
            takes: true,
            ..Marks::default()
        };
        let plain = update(taking());
        assert!(ordinary(&plain) && ordinary(&update(Marks::default())));
        let known = agent(&plain, "Remote PC");
        assert!(known.running && known.agent.closed.is_none());
        let lead = update(Marks {
            leads: true,
            ..taking()
        });
        assert!(!ordinary(&lead));
        assert_eq!(
            agent(&lead, "Remote PC").agent.closed,
            Some(Closed::Terminal)
        );
        let resting = update(Marks {
            resting: true,
            ..taking()
        });
        assert!(!ordinary(&resting));
        let known = agent(&resting, "Remote PC");
        assert!(!known.running);
        assert_eq!(known.agent.closed, Some(Closed::Stopped));
    }

    /// MSG-05, MSG-06: a message to a busy agent of a paired computer waits,
    /// then arrives. What that computer says about it is the real thing.
    #[test]
    fn a_paired_computer_tells_where_a_message_stands() {
        let long = format!("Check the release {}", "again and again ".repeat(40));
        for text in ["Run the checks,\n  then stop.", &long] {
            let cli = Cli::new(Mode::Asking);
            let look = |cli: &Cli| {
                let mut detail = Detail {
                    session: update(Marks::default()).session,
                    host: "Remote PC".into(),
                    updated_at: 1,
                    marks: Marks::default(),
                    messages: Vec::new(),
                    earlier: None,
                    queue: Vec::new(),
                    context: None,
                };
                cli.journal.excerpt(None, &mut detail);
                stands(&detail.queue, &detail.messages, &start_of(text))
            };
            assert_eq!(look(&cli), None);
            let words = said_by("Friday release", text);
            let send = Act::Send { text: words };
            cli.journal.act(&send, NAME, None, Vec::new()).unwrap();
            assert_eq!(look(&cli), Some(Receipt::Queued));
            cli.act(|script| script.mode = Mode::Idle);
            cli.later(5);
            cli.until(|script| script.sent.len() == 1);
            // The agent's own record confirms it a moment later.
            assert_eq!(look(&cli), None);
            cli.recorded();
            assert_eq!(look(&cli), Some(Receipt::Received));
        }
        // Another message, and words of the agent, are not this one.
        let line = |user, text: &str| Line {
            user,
            text: text.into(),
            sender: None,
        };
        let from = togle_session::assistant::on_behalf(NAME);
        let other = format!("{from} Geni · Release › Run the tests");
        let same = format!("{from} Geni · Release › Run the checks");
        let messages = [line(true, &other), line(false, &same)];
        assert_eq!(stands(&[], &messages, "Run the checks"), None);
        assert_eq!(
            stands(&[same], &messages, "Run the checks"),
            Some(Receipt::Queued)
        );
    }

    #[test]
    fn a_message_is_unsure_only_after_a_while() {
        let key = Key::here(7);
        let mut unseen = Vec::new();
        assert!(!lost(&mut unseen, "a", &key));
        assert!(!lost(&mut unseen, "a", &key));
        assert_eq!(unseen.len(), 1);
        unseen[0].2 = Instant::now().checked_sub(UNSEEN).unwrap();
        assert!(!lost(&mut unseen, "b", &key));
        assert!(lost(&mut unseen, "a", &key));
        assert_eq!(unseen.len(), 1);
    }
}
