//! The goals that were finished before today. The list of a computer has the
//! newest ones. It sends the others in parts, this computer as well as every
//! paired one.
use super::{Found, GoalsState, Launcher, PATIENCE, POLL, Pending, PlanKey, refresh};
use eframe::egui::Context;
use std::{collections::BTreeMap, time::Instant};
use togle_native_terminal::pages::today::{EarlierGoals, PastGoal, day::midnight};
use togle_session::{
    Action, Reply,
    planner::agenda::Clock,
    plans::{Answer, Command, Mark, Phase, Plan, Plans},
};

/// This computer among the others.
const HERE: Option<String> = None;

#[derive(Default)]
pub(in crate::launcher) struct Earlier {
    /// Someone looks at them.
    open: bool,
    /// By the computer, as in the key of a plan.
    of: BTreeMap<Option<String>, Past>,
}

/// The earlier goals of one computer.
#[derive(Default)]
struct Past {
    /// The ones that its list has no more, the newest first.
    plans: Vec<Plan>,
    /// The last one that was read. The next part comes after it, also when
    /// an older one left the list meanwhile.
    mark: Option<Mark>,
    /// There are none before these.
    all: bool,
    /// Its list says that it has some, and it can be asked.
    offered: bool,
    /// The list as it was last, to see what leaves it.
    list: Plans,
    asked: Option<Instant>,
    /// This computer answers here, and a paired one to its ticket.
    read: Pending,
    ticket: Option<u64>,
}

fn finished(plan: &Plan) -> bool {
    matches!(plan.phase, Phase::Done | Phase::Stopped)
}

impl Past {
    /// Whether it has goals that nobody read yet.
    fn more(&self) -> bool {
        self.offered && !self.all
    }

    fn next(&self) -> Command {
        Command::Earlier {
            before: self.mark.clone(),
        }
    }

    fn receive(&mut self, part: Plans) {
        self.all = !part.earlier;
        if let Some(last) = part.plans.last() {
            self.mark = Some(Mark {
                started: last.started,
                id: last.id.clone(),
            });
        }
        self.add(part.plans);
    }

    fn add(&mut self, plans: impl IntoIterator<Item = Plan>) {
        for plan in plans {
            if !self.plans.iter().any(|known| known.id == plan.id) {
                self.plans.push(plan);
            }
        }
        self.plans
            .sort_by(|one, other| (other.started, &other.id).cmp(&(one.started, &one.id)));
    }

    /// Takes the newest list. What left the one of this computer is an earlier
    /// goal now. A paired one may have stopped sharing it, so it is asked
    /// again for what it still shares.
    fn follow(&mut self, now: &Plans, own: bool, online: bool, open: bool) {
        self.offered = now.earlier && online;
        if self.list == *now {
            return;
        }
        let mut left = std::mem::replace(&mut self.list, now.clone()).plans;
        left.retain(|plan| finished(plan) && !now.plans.iter().any(|known| known.id == plan.id));
        let read = self.mark.is_some() || self.all;
        if own {
            if open {
                self.add(left);
            }
        } else if read && (!left.is_empty() || !now.earlier) {
            *self = Self {
                offered: self.offered,
                asked: self.offered.then(Instant::now),
                list: std::mem::take(&mut self.list),
                ..Self::default()
            };
        }
    }
}

impl Earlier {
    /// The ones of a computer that someone asked for.
    pub(super) fn plans(&self, device: Option<&str>) -> &[Plan] {
        match self.of.get(&device.map(str::to_owned)) {
            Some(past) => &past.plans,
            None => &[],
        }
    }

    fn follow(&mut self, device: Option<&str>, now: &Plans, online: bool) {
        let past = self.of.entry(device.map(str::to_owned)).or_default();
        past.follow(now, device.is_none(), online, self.open);
    }
}

impl GoalsState {
    fn more_goals(&self) -> bool {
        self.earlier.of.values().any(Past::more)
    }

    /// Shows the earlier goals, or the next part of them. Every computer that
    /// has more sends a part.
    pub(in crate::launcher) fn show_earlier(&mut self) {
        self.earlier.open = true;
        for past in self.earlier.of.values_mut() {
            if past.more() && past.asked.is_none() {
                past.asked = Some(Instant::now());
            }
        }
    }

    /// The finished goals from before today, for the page. The second list
    /// says which goal each line is.
    pub(in crate::launcher) fn earlier_goals(
        &self,
        plans: &[Found],
        clock: &Clock,
    ) -> (Option<EarlierGoals>, Vec<PlanKey>) {
        let since = i64::try_from(midnight(clock) / 1000).unwrap_or(i64::MAX);
        let past = plans.iter().filter(|one| {
            // A stopped goal is not in the list of today.
            finished(&one.plan) && (one.plan.phase == Phase::Stopped || one.plan.changed < since)
        });
        let past: Vec<_> = past.collect();
        if past.is_empty() && !self.more_goals() {
            return (None, Vec::new());
        }
        if !self.earlier.open {
            return (Some(EarlierGoals::Offered), Vec::new());
        }
        let rows = past.iter().map(|one| PastGoal {
            title: one.plan.title.clone(),
            when: clock.day_name(clock.day(one.plan.changed)),
            done: one.plan.phase == Phase::Done,
        });
        let shown = EarlierGoals::Shown {
            goals: rows.collect(),
            more: self.more_goals(),
            reading: self.earlier.of.values().any(|past| past.asked.is_some()),
        };
        (
            Some(shown),
            past.into_iter().map(|one| one.key.clone()).collect(),
        )
    }
}

impl Launcher {
    /// Compares the lists of all computers with what is known of them.
    pub(super) fn follow_earlier_goals(&mut self) {
        let GoalsState { earlier, local, .. } = &mut self.goals;
        earlier.follow(None, local, true);
        let mut known = vec![HERE];
        for (device, fresh, plans) in self.tasks.paired_tasks().plans() {
            earlier.follow(Some(device), plans, fresh);
            known.push(Some(device.to_owned()));
        }
        // What a computer no longer shares goes at once.
        earlier.of.retain(|device, _| known.contains(device));
    }

    /// Reads the next parts beside the drawing.
    pub(super) fn read_earlier_goals(&mut self, ctx: &Context) {
        let asked = self.goals.earlier.of.iter();
        let asked: Vec<_> = asked
            .filter_map(|(device, past)| Some((device.clone(), past.asked?)))
            .collect();
        for (device, asked) in asked {
            let answer = match &device {
                None => self.read_own_goals(ctx, asked),
                Some(device) => self.read_paired_goals(ctx, device, asked),
            };
            let Some(answer) = answer else {
                continue;
            };
            ctx.request_repaint();
            let Some(past) = self.goals.earlier.of.get_mut(&device) else {
                continue;
            };
            past.asked = None;
            match (answer, device) {
                (Ok(plans), _) => past.receive(plans),
                (Err(()), None) => self
                    .goals
                    .note("Could not read the earlier goals. Try again."),
                (Err(()), Some(device)) => {
                    let name = self.computer_name(&device);
                    let words = format!("Could not read the earlier goals of {name}. Try again.");
                    self.goals.note(words);
                }
            }
        }
    }

    /// None while the answer is on its way.
    fn read_own_goals(&mut self, ctx: &Context, asked: Instant) -> Option<Result<Plans, ()>> {
        let past = self.goals.earlier.of.get_mut(&HERE)?;
        let command = past.next();
        let action = || vec![Action::Plans { command }];
        let mut replies = past.read.poll_all(ctx, &self.client, asked, action)?;
        Some(match replies.pop() {
            Some(Reply::Plans(plans)) if plans.valid() => Ok(plans),
            _ => Err(()),
        })
    }

    /// As [`Self::read_own_goals`], from a paired computer.
    fn read_paired_goals(
        &mut self,
        ctx: &Context,
        device: &str,
        asked: Instant,
    ) -> Option<Result<Plans, ()>> {
        ctx.request_repaint_after(POLL);
        let past = self.goals.earlier.of.get_mut(&Some(device.to_owned()))?;
        let Some(ticket) = past.ticket else {
            let action = Action::StartPairedPlans {
                device: device.to_owned(),
                command: past.next(),
            };
            let Ok(Reply::DeviceReadTicket(ticket)) = refresh::call(&mut self.client, action)
            else {
                return Some(Err(()));
            };
            past.ticket = Some(ticket);
            return None;
        };
        let reply = refresh::call(&mut self.client, Action::DeviceRead { ticket });
        if matches!(reply, Ok(Reply::DeviceReadPending)) && asked.elapsed() < PATIENCE {
            return None;
        }
        past.ticket = None;
        Some(match reply {
            Ok(Reply::PairedPlans(Answer::Plans(plans))) if plans.valid() => Ok(plans),
            _ => Err(()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::ui::Symbol;
    use togle_session::{
        Provider,
        plans::{Step, Worker},
    };

    fn plan(id: &str, started: i64, phase: Phase) -> Plan {
        let step = || Step {
            worker: Worker {
                provider: Provider::Codex,
                profile: "work".into(),
                instruction: "Do it".into(),
            },
            account: None,
            task: None,
            session: None,
            report: None,
        };
        Plan {
            id: id.into(),
            title: format!("Goal {id}"),
            project: "storefront".into(),
            folder: "/storefront".into(),
            implement: step(),
            review: step(),
            phase,
            paused: false,
            held: None,
            started,
            changed: started,
        }
    }

    fn found(plans: &[Plan]) -> Vec<Found> {
        let found = plans.iter().map(|plan| Found {
            key: PlanKey {
                device: None,
                id: plan.id.clone(),
            },
            plan: plan.clone(),
            computer: "Studio".into(),
            symbol: Symbol::Monitor,
            online: true,
            read_only: false,
            waits: None,
        });
        found.collect()
    }

    #[test]
    fn earlier_goals_come_in_parts_and_none_gets_lost() {
        let day = 24 * 60 * 60;
        let clock = Clock {
            now: 100 * day + day / 2,
            zone: chrono_tz::UTC,
        };
        let now = clock.now;
        let listed = [
            plan("runs", now, Phase::Review),
            plan("today", now - 60, Phase::Done),
            plan("stopped", now - 90, Phase::Stopped),
            plan("yesterday", now - day, Phase::Done),
        ];
        let mut goals = GoalsState::default();
        let shown = |goals: &GoalsState, plans: &[Plan]| goals.earlier_goals(&found(plans), &clock);
        // Without any, there is no button.
        assert!(shown(&goals, &listed[..2]).0.is_none());
        assert!(matches!(
            shown(&goals, &listed).0,
            Some(EarlierGoals::Offered)
        ));
        let mut list = Plans {
            plans: listed.to_vec(),
            earlier: true,
            ..Plans::default()
        };
        goals.earlier.follow(None, &list, true);
        goals.show_earlier();
        let (seen, keys) = shown(&goals, &listed);
        let Some(EarlierGoals::Shown {
            goals: rows,
            more,
            reading,
        }) = seen
        else {
            panic!("expected the goals")
        };
        assert!(more && reading);
        let names: Vec<_> = keys.iter().map(|key| key.id.as_str()).collect();
        assert_eq!(names, ["stopped", "yesterday"]);
        assert!(!rows[0].done && rows[1].done);
        let own = |goals: &mut GoalsState| goals.earlier.of.remove(&HERE).unwrap();
        let mut past = own(&mut goals);
        assert!(matches!(past.next(), Command::Earlier { before: None }));
        // A part comes, and the next one goes on after its last goal.
        let part = [
            plan("older", 9, Phase::Done),
            plan("oldest", 5, Phase::Done),
        ];
        past.receive(Plans {
            plans: part.to_vec(),
            earlier: true,
            ..Plans::default()
        });
        let Command::Earlier { before: Some(mark) } = past.next() else {
            panic!("expected a mark")
        };
        assert_eq!((mark.started, mark.id.as_str()), (5, "oldest"));
        assert!(!past.all);
        goals.earlier.of.insert(HERE, past);
        // A goal that leaves the list meanwhile stays here.
        list.plans.pop();
        goals.earlier.follow(None, &list, true);
        let seen = goals.earlier.plans(None).iter();
        let ids: Vec<_> = seen.map(|plan| plan.id.as_str()).collect();
        assert_eq!(ids, ["yesterday", "older", "oldest"]);
        // One that is older than a part that nobody read hides no goal.
        let mut past = own(&mut goals);
        past.add([plan("long", 1, Phase::Done)]);
        assert!(matches!(
            past.next(),
            Command::Earlier { before: Some(mark) } if mark.id == "oldest"
        ));
        past.asked = None;
        past.receive(Plans::default());
        goals.earlier.of.insert(HERE, past);
        goals.show_earlier();
        assert!(goals.earlier.of[&HERE].asked.is_none(), "there are no more");
    }

    #[test]
    fn a_paired_computer_shows_only_what_it_still_shares() {
        let list = |ids: &[&str], earlier| Plans {
            plans: ids.iter().map(|id| plan(id, 50, Phase::Done)).collect(),
            earlier,
            ..Plans::default()
        };
        let lab = Some("lab".to_owned());
        let mut goals = GoalsState::default();
        goals.earlier.follow(None, &list(&["mine"], false), true);
        goals
            .earlier
            .follow(Some("lab"), &list(&["one", "two"], true), false);
        assert!(!goals.more_goals(), "it is out of reach");
        goals
            .earlier
            .follow(Some("lab"), &list(&["one", "two"], true), true);
        assert!(goals.more_goals());
        goals.show_earlier();
        assert!(goals.earlier.of[&HERE].asked.is_none(), "it has none");
        assert!(goals.earlier.of[&lab].asked.is_some());
        let part = |goals: &mut GoalsState| {
            let past = goals.earlier.of.get_mut(&lab).unwrap();
            past.asked = None;
            past.receive(list(&["old"], true));
            goals.earlier.plans(Some("lab")).len()
        };
        assert_eq!(part(&mut goals), 1);
        assert!(goals.earlier.plans(None).is_empty());
        // A goal left its list. It says again which ones this computer may see.
        goals
            .earlier
            .follow(Some("lab"), &list(&["two"], true), true);
        let past = &goals.earlier.of[&lab];
        assert!(past.plans.is_empty() && past.asked.is_some() && past.mark.is_none());
        assert_eq!(part(&mut goals), 1);
        // It has none for this computer any more.
        goals
            .earlier
            .follow(Some("lab"), &list(&["two"], false), true);
        assert!(goals.earlier.plans(Some("lab")).is_empty() && !goals.more_goals());
        assert!(goals.earlier.of[&lab].asked.is_none());
    }
}
