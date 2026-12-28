//! What this computer still does for an agent that someone changed: the agent
//! gets a tool, looks right away or takes a pause. The host can start a CLI for
//! it, so the pages go on meanwhile. Each agent has one change out at a time,
//! and it goes on when its dialog closes.
use super::ServicePanel;
use crate::launcher::refresh::Course;
use std::{collections::BTreeMap, io};
use togle_native_host::Client;
use togle_native_terminal::pages::status::CHANGED;
use togle_session::{Action, Reply, service_agents::Response};

const REFUSED: &str = "Could not update the service connection.";
const UNREACHED: &str = "Togle did not answer, so nothing changed. Try again.";
/// It can have made the change without saying so.
const UNCONFIRMED: &str = "The change is unconfirmed. Check the agent before you try again.";
const UNREMOVED: &str = "Could not confirm the removal. Check the list before you try again.";
/// What an agent says until the host confirms that it is gone.
pub(super) const REMOVING: &str = "Removing…";
/// What the form for a new agent says meanwhile.
pub(super) const CONNECTS: &str = "Connecting. The first check starts next…";
pub(super) const BUSY: &str = "Another change is still on its way. Try again when it is done.";
/// So many ends stay for dialogs that did not look yet.
const KEPT: usize = 8;

pub(super) enum Step {
    Ask(Action),
    /// Saves a schedule with another agent, which then looks right away.
    Replace(Action),
    /// Says which account a schedule reads, which then looks right away.
    Choose(u64, Action),
    /// Takes the agent away.
    Remove(Action),
}

/// A change with everything that belongs to it.
pub(super) struct Order {
    pub steps: Vec<Step>,
    /// The schedule whose dialog says what goes on.
    pub job: Option<u64>,
    pub says: &'static str,
    /// What the Inbox says once it is done.
    pub done: Option<String>,
}

impl Order {
    /// One change of the agent with this schedule.
    pub fn of(job: u64, action: Action) -> Self {
        let says = match action {
            Action::RunScheduledJob { .. } => "Starting the check…",
            _ => "Saving the change…",
        };
        Self {
            steps: vec![Step::Ask(action)],
            job: Some(job),
            says,
            done: None,
        }
    }

    /// The person's choice of an account, followed by the check.
    pub fn choose(job: u64, action: Action) -> Self {
        Self {
            steps: vec![Step::Choose(job, action)],
            job: Some(job),
            says: "Starting the check…",
            done: None,
        }
    }

    /// The agent with this schedule leaves. It stays on the page until then.
    pub fn remove(job: u64, action: Action, done: Option<String>) -> Self {
        Self {
            steps: vec![Step::Remove(action)],
            job: Some(job),
            says: REMOVING,
            done,
        }
    }

    fn removes(&self) -> bool {
        matches!(self.steps[..], [Step::Remove(_)])
    }

    /// The schedules that get another agent.
    fn replaces(&self) -> Vec<u64> {
        let steps = self.steps.iter().filter_map(|step| match step {
            Step::Replace(Action::SaveScheduledJob { id, .. }) => *id,
            _ => None,
        });
        steps.collect()
    }
}

struct Sent {
    number: u64,
    course: Course<Vec<io::Result<Reply>>>,
    /// The schedules that get another agent.
    replaced: Vec<u64>,
    job: Option<u64>,
    /// The agent of the schedule leaves.
    removes: bool,
    says: &'static str,
    done: Option<String>,
}

impl Sent {
    fn touches(&self, job: u64) -> bool {
        self.job == Some(job) || self.replaced.contains(&job)
    }
}

/// How a change ended.
pub(super) struct End {
    pub job: Option<u64>,
    /// The host has the new agent, also when its first check did not start.
    pub connected: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct Changes {
    sent: Vec<Sent>,
    last: u64,
    ended: BTreeMap<u64, End>,
}

impl Changes {
    pub fn busy(&self) -> bool {
        !self.sent.is_empty()
    }

    /// A new agent gets its first tool now, so the next one waits.
    pub fn connects(&self) -> bool {
        self.sent.iter().any(|sent| sent.job.is_none())
    }

    /// Whether the change with this number is still out.
    pub fn sends(&self, number: Option<u64>) -> bool {
        number.is_some_and(|number| self.sent.iter().any(|sent| sent.number == number))
    }

    /// How the change with this number ended, once.
    pub fn end(&mut self, number: Option<u64>) -> Option<End> {
        self.ended.remove(&number?)
    }

    /// This agent leaves as soon as the host confirms it.
    pub fn removes(&self, job: u64) -> bool {
        let mut sent = self.sent.iter();
        sent.any(|sent| sent.removes && sent.job == Some(job))
    }

    /// Why the agent with this schedule can't change now.
    pub fn waits(&self, job: u64) -> Option<&'static str> {
        let sent = self.sent.iter().find(|sent| sent.touches(job))?;
        Some(if sent.job == Some(job) {
            sent.says
        } else {
            BUSY
        })
    }
}

impl ServicePanel {
    /// Sends a change once. Returns its number for [`Changes::end`], or
    /// nothing while another one of the same agent is still out.
    pub(super) fn apply(&mut self, client: &mut Client, order: Order) -> Option<u64> {
        let replaced = order.replaces();
        let mut jobs = order.job.iter().chain(&replaced);
        let taken = order.job.is_none() && self.changes.connects();
        if taken || jobs.any(|job| self.changes.waits(*job).is_some()) {
            return None;
        }
        let removes = order.removes();
        let Order {
            steps,
            job,
            says,
            done,
        } = order;
        self.error = None;
        self.changes.last += 1;
        let number = self.changes.last;
        self.changes.sent.push(Sent {
            number,
            course: Course::start(client, |host| go(host, steps)),
            replaced,
            job,
            removes,
            says,
            done,
        });
        self.applied(client);
        Some(number)
    }

    /// Takes the ends of the changes. Every frame looks for them, whatever page
    /// is open.
    pub(super) fn applied(&mut self, client: &Client) {
        for sent in std::mem::take(&mut self.changes.sent) {
            match sent.course.take(client) {
                Some(end) => self.finished(sent, end),
                None => self.changes.sent.push(sent),
            }
        }
        self.settle_retries();
        self.take_opening(client);
    }

    fn finished(&mut self, sent: Sent, end: io::Result<Vec<io::Result<Reply>>>) {
        self.refreshed = None;
        self.inbox.stale();
        let (mut connected, mut gone, mut error) = (false, false, None);
        match end {
            Err(_) => error = Some(UNREACHED.to_owned()),
            Ok(replies) => {
                for reply in replies {
                    error = match reply {
                        Ok(Reply::ServiceConnected { run, .. }) => {
                            connected = true;
                            run.notice
                        }
                        Ok(Reply::ScheduledJob(job)) => {
                            // What the other agent found is not for this one.
                            if sent.replaced.contains(&job.id) {
                                self.inbox.reports.remove(&job.id);
                            }
                            None
                        }
                        Ok(
                            Reply::JobRun(_)
                            | Reply::SourceLink(_)
                            | Reply::ServiceAgent(Response::Accepted(_)),
                        ) => None,
                        Ok(Reply::Ok) if sent.removes => {
                            gone = true;
                            None
                        }
                        Ok(Reply::ServiceAgent(Response::Changed)) => Some(CHANGED.into()),
                        Ok(Reply::Error(words)) => Some(words),
                        Ok(_) => Some(REFUSED.into()),
                        Err(_) if sent.removes => Some(UNREMOVED.into()),
                        Err(_) => Some(UNCONFIRMED.into()),
                    };
                }
            }
        }
        if let Some(job) = sent.job.filter(|_| gone) {
            self.removed(job);
        }
        if let Some(words) = sent.done.filter(|_| error.is_none()) {
            self.desk.say(words);
        }
        // One that worked leaves the words about another one.
        if error.is_some() {
            self.error.clone_from(&error);
        }
        let end = End {
            job: sent.job,
            connected,
            error,
        };
        self.changes.ended.insert(sent.number, end);
        while self.changes.ended.len() > KEPT {
            self.changes.ended.pop_first();
        }
    }
}

/// Goes through the steps in their order. After one that did not work, the
/// rest stays as it is.
fn go(host: &mut Client, steps: Vec<Step>) -> Vec<io::Result<Reply>> {
    let mut replies = Vec::new();
    for step in steps {
        let (action, looks, chose) = match step {
            Step::Ask(action) | Step::Remove(action) => (action, false, None),
            Step::Replace(action) => (action, true, None),
            Step::Choose(job, action) => (action, false, Some(job)),
        };
        let reply = host.call(action);
        let check = match &reply {
            Ok(Reply::ScheduledJob(job)) if looks => Some(Action::RunScheduledJob {
                id: job.id,
                version: job.version,
            }),
            // The choice can change the version of the schedule.
            Ok(Reply::SourceLink(_)) => chose.and_then(|id| {
                let Ok(Reply::ScheduledJobs(jobs)) = host.call(Action::ScheduledJobs) else {
                    return None;
                };
                let job = jobs.jobs.iter().find(|job| job.id == id)?;
                let version = job.version;
                Some(Action::RunScheduledJob { id, version })
            }),
            _ => None,
        };
        replies.push(reply);
        if let Some(check) = check {
            replies.push(host.call(check));
        }
        if replies.last().is_some_and(failed) {
            break;
        }
    }
    replies
}

fn failed(reply: &io::Result<Reply>) -> bool {
    match reply {
        Err(_) | Ok(Reply::Error(_)) => true,
        Ok(Reply::ServiceConnected { run, .. }) => run.notice.is_some(),
        Ok(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        made_up_host::Held,
        services::{found::tests::panel, tests::report, tests::source},
    };
    use togle_session::{JobRun, JobState, Service};

    fn replace(job: u64) -> Order {
        let schedule = source(job, Service::Email).schedule;
        Order {
            steps: vec![Step::Replace(Action::SaveScheduledJob {
                id: Some(job),
                version: Some(1),
                schedule,
            })],
            job: Some(job),
            says: "Giving the tool to this agent…",
            done: None,
        }
    }

    fn finish(panel: &mut ServicePanel, client: &Client, number: Option<u64>) -> End {
        Held::until(|| {
            panel.applied(client);
            panel.changes.end(number)
        })
    }

    #[test]
    fn a_tool_goes_to_another_agent_once_and_holds_no_frame() {
        let host = Held::start(|action| {
            Some(match action {
                Action::SaveScheduledJob { .. } => Reply::ScheduledJob(source(3, Service::Email)),
                _ => Reply::JobRun(JobRun {
                    id: 1,
                    at: 0,
                    state: JobState::Working,
                    session: None,
                    notice: None,
                }),
            })
        });
        let (mut client, _window) = host.client();
        let mut panel = panel();
        for job in [3, 4] {
            panel.inbox.reports.insert(job, report(job, 1, 90, "Old"));
        }
        let number = panel.apply(&mut client, replace(3));
        assert!(number.is_some());
        assert_eq!(panel.apply(&mut client, replace(3)), None);
        let mut both = replace(4);
        both.steps.extend(replace(3).steps);
        assert_eq!(panel.apply(&mut client, both), None);
        for _ in 0..20 {
            panel.applied(&client);
            assert!(panel.changes.sends(number) && panel.has_unfinished_input());
            let says = "Giving the tool to this agent…";
            assert_eq!(panel.changes.waits(3), Some(says));
            assert_eq!(panel.changes.waits(4), None);
        }
        host.hold(false);
        let end = finish(&mut panel, &client, number);
        assert_eq!((end.job, end.error), (Some(3), None));
        assert_eq!(panel.changes.waits(3), None);
        // The other agent starts without what this one found.
        let left: Vec<u64> = panel.inbox.reports.keys().copied().collect();
        assert_eq!(left, [4]);
        assert_eq!(host.asked(), ["SaveScheduledJob", "RunScheduledJob"]);
    }

    #[test]
    fn each_agent_has_its_own_change_and_one_that_works_keeps_the_words_of_another() {
        let host = Held::start(|action| {
            Some(match action {
                Action::SaveScheduledJob { id: Some(3), .. } => {
                    Reply::Error("The schedule changed.".into())
                }
                Action::SaveScheduledJob { .. } => Reply::ScheduledJob(source(4, Service::Email)),
                Action::RunScheduledJob { .. } => Reply::JobRun(JobRun {
                    id: 1,
                    at: 0,
                    state: JobState::Working,
                    session: None,
                    notice: None,
                }),
                _ => return None,
            })
        });
        let (mut client, _window) = host.client();
        let mut panel = panel();
        let first = panel.apply(&mut client, replace(3));
        let second = panel.apply(&mut client, replace(4));
        assert!(first.is_some() && second.is_some() && first != second);
        assert!(panel.changes.waits(3).is_some() && panel.changes.waits(4).is_some());
        // Agents that come in both changes wait for each of them.
        let mut plan = replace(5);
        plan.steps.extend(replace(4).steps);
        assert_eq!(panel.apply(&mut client, plan), None);
        host.hold(false);
        assert_eq!(
            finish(&mut panel, &client, first).error.as_deref(),
            Some("The schedule changed.")
        );
        assert_eq!(finish(&mut panel, &client, second).error, None);
        assert!(!panel.changes.busy());
        assert_eq!(panel.error.as_deref(), Some("The schedule changed."));
    }

    #[test]
    fn a_refused_change_ends_the_plan_and_keeps_what_was_there() {
        let host = Held::start(|_| Some(Reply::Error("The schedule changed.".into())));
        let (mut client, _window) = host.client();
        let mut panel = panel();
        panel.inbox.reports.insert(3, report(3, 1, 90, "Old"));
        let mut order = replace(3);
        order.steps.extend(replace(4).steps);
        let number = panel.apply(&mut client, order);
        host.hold(false);
        let end = finish(&mut panel, &client, number);
        assert_eq!(end.error.as_deref(), Some("The schedule changed."));
        assert_eq!(panel.error, end.error);
        assert!(panel.inbox.reports.contains_key(&3));
        assert_eq!(host.asked(), ["SaveScheduledJob"]);
        // The same press can go out again.
        assert!(panel.apply(&mut client, replace(3)).is_some());
    }

    /// Nobody may think that an agent is gone while it still reads.
    #[test]
    fn an_agent_stays_until_the_computer_confirms_that_it_is_gone() {
        for (answer, problem) in [
            (Some(Reply::Ok), None),
            (
                Some(Reply::Error("The agent works now.".into())),
                Some("The agent works now."),
            ),
            (None, Some(UNREMOVED)),
        ] {
            let answer = std::sync::Mutex::new(answer);
            let host = Held::start(move |_| answer.lock().unwrap().take());
            let (mut client, _window) = host.client();
            let mut panel = panel();
            panel.inbox.reports.insert(3, report(3, 1, 90, "Old"));
            let ids = |panel: &ServicePanel| {
                let jobs = panel.jobs.as_ref().unwrap();
                jobs.jobs.iter().map(|job| job.id).collect::<Vec<_>>()
            };
            let remove = || {
                let action = Action::RemoveScheduledJob { id: 3, version: 1 };
                Order::remove(3, action, Some("Agent removed".into()))
            };
            let number = panel.apply(&mut client, remove());
            assert_eq!(panel.apply(&mut client, remove()), None);
            assert_eq!(panel.changes.waits(3), Some(REMOVING));
            assert!(panel.changes.removes(3) && !panel.changes.removes(4));
            assert_eq!(ids(&panel), [3, 4, 5]);
            assert!(panel.inbox.reports.contains_key(&3));
            host.hold(false);
            let end = finish(&mut panel, &client, number);
            assert_eq!(end.error.as_deref(), problem);
            assert!(!panel.changes.removes(3));
            assert_eq!(ids(&panel).contains(&3), problem.is_some());
            assert_eq!(panel.inbox.reports.contains_key(&3), problem.is_some());
            assert!(ids(&panel).ends_with(&[4, 5]));
            assert_eq!(host.asked(), ["RemoveScheduledJob"]);
        }
    }

    #[test]
    fn a_change_without_an_answer_says_that_it_is_unconfirmed() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut panel = panel();
        host.hold(false);
        let number = panel.apply(&mut client, replace(3));
        let end = finish(&mut panel, &client, number);
        assert_eq!(end.error.as_deref(), Some(UNCONFIRMED));
        assert!(!panel.changes.busy());
        assert_eq!(host.asked(), ["SaveScheduledJob"]);
    }
}
