//! What paired computers said last. A question, the list of decisions and the
//! alerts share one report, so they don't ask the same computer three times.
use super::{GoalComputer, GoalRead, Setup, activity, collect, peer};
use crate::geni::goals::act::Act;
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_session::{
    checks::Worker,
    geni_work::Detail,
    goals::{CHANGED, GoalTarget, SessionUpdate},
};

/// An older report says nothing about now.
const KEPT: Duration = Duration::from_secs(60);
/// A computer that said nothing for this long did not answer.
const SILENT: Duration = Duration::from_secs(20);
/// Nobody looked for this long, so the reports go.
const UNUSED: Duration = Duration::from_secs(600);
const MOST: usize = 16;

struct Shared {
    computer: GoalComputer,
    rows: Vec<SessionUpdate>,
    terminal: bool,
    read: Option<Instant>,
    asked: Option<Instant>,
    /// It answered, but this viewer may not see its agents.
    refused: bool,
    wait: Option<GoalRead>,
    crew: Crew,
}

/// Agents of a paired computer that can take new work in its shared project.
#[derive(Clone, Default)]
pub(crate) struct Team {
    pub computer: String,
    pub id: String,
    /// It stays on, so scheduled work goes there first.
    pub server: bool,
    pub folder: String,
    pub workers: Vec<Worker>,
    /// What it runs on a schedule in that project.
    pub jobs: Vec<peer::Job>,
}

#[derive(Default)]
struct Crew {
    team: Option<Team>,
    read: Option<Instant>,
    asked: Option<Instant>,
    wait: Option<GoalRead>,
}

#[derive(Default)]
struct View {
    listed: Option<Instant>,
    used: Option<Instant>,
    computers: Vec<Shared>,
}

/// One set of reports for the window and one for each phone, because a phone
/// can see less.
#[derive(Default)]
pub(crate) struct Fleet(BTreeMap<Option<String>, View>);

/// An agent on a paired computer.
pub(crate) struct Found {
    pub update: SessionUpdate,
    pub computer: String,
}

impl Fleet {
    /// Asks every computer whose report is older than `age`.
    pub fn refresh(&mut self, setup: &Setup, phone: Option<&str>, age: Duration) {
        let now = Instant::now();
        let old = |at: Option<Instant>, age: Duration| at.is_none_or(|at| now - at >= age);
        self.0.retain(|_, view| !old(view.used, UNUSED));
        let view = self.0.entry(phone.map(str::to_owned)).or_default();
        view.used = Some(now);
        if old(view.listed, age) {
            // A computer that left the group takes its report with it.
            let computers = setup.goal_computers(phone).unwrap_or_default();
            view.listed = Some(now);
            view.computers
                .retain(|shared| computers.contains(&shared.computer));
            for computer in computers.into_iter().take(MOST) {
                if !view.computers.iter().any(|row| row.computer == computer) {
                    view.computers.push(Shared::new(computer));
                }
            }
        }
        for shared in &mut view.computers {
            if shared.wait.is_none() && old(shared.asked, age) {
                shared.asked = Some(now);
                let query = peer::Query::Updates { only: None };
                shared.wait = shared.computer.start(setup, query).ok();
            }
        }
    }

    /// Takes the answers that arrived. True when no computer is asked now.
    pub fn settled(&mut self, phone: Option<&str>) -> bool {
        let Some(view) = self.view_mut(phone) else {
            return true;
        };
        let mut done = true;
        for shared in &mut view.computers {
            done &= shared.poll();
        }
        done
    }

    /// Asks every computer which of its agents can take new work.
    pub fn hire(&mut self, setup: &Setup, phone: Option<&str>, age: Duration) {
        let Some(view) = self.view_mut(phone) else {
            return;
        };
        for shared in &mut view.computers {
            let crew = &mut shared.crew;
            if crew.wait.is_none() && crew.asked.is_none_or(|at| at.elapsed() >= age) {
                crew.asked = Some(Instant::now());
                crew.wait = shared.computer.start(setup, peer::Query::Workers).ok();
            }
        }
    }

    /// Takes the agents that arrived. True when no computer is asked now.
    pub fn hired(&mut self, phone: Option<&str>) -> bool {
        let Some(view) = self.view_mut(phone) else {
            return true;
        };
        let mut done = true;
        for shared in &mut view.computers {
            done &= shared.poll_crew();
        }
        done
    }

    pub fn teams(&self, phone: Option<&str>) -> Vec<Team> {
        self.computers(phone)
            .filter(|shared| shared.crew.read.is_some_and(|at| at.elapsed() < KEPT))
            .filter_map(|shared| shared.crew.team.clone())
            .collect()
    }

    pub fn rows(&self, phone: Option<&str>, terminal: bool) -> Vec<Found> {
        let current = self
            .computers(phone)
            .filter(|shared| shared.read.is_some_and(|at| at.elapsed() < KEPT));
        current
            .flat_map(|shared| {
                shared.rows.iter().map(move |update| {
                    let mut update = update.clone();
                    if let Some(marks) = &mut update.marks
                        && !(terminal && shared.terminal)
                    {
                        marks.read_only();
                    }
                    Found {
                        update,
                        computer: shared.computer.name.trim().to_owned(),
                    }
                })
            })
            .collect()
    }

    /// Computers that did not answer.
    pub fn missing(&self, phone: Option<&str>) -> Vec<String> {
        self.computers(phone)
            .filter(|shared| !shared.refused && shared.read.is_none_or(|at| at.elapsed() >= SILENT))
            .map(|shared| shared.computer.name.trim().to_owned())
            .collect()
    }

    /// Computers that don't share their agents with this viewer.
    pub fn refused(&self, phone: Option<&str>) -> Vec<String> {
        self.computers(phone)
            .filter(|shared| shared.refused)
            .map(|shared| shared.computer.name.trim().to_owned())
            .collect()
    }

    pub fn names(&self, phone: Option<&str>) -> Vec<String> {
        self.computers(phone)
            .map(|shared| shared.computer.name.trim().to_owned())
            .collect()
    }

    pub fn computer(&self, phone: Option<&str>, id: &str) -> Option<&GoalComputer> {
        self.computers(phone)
            .map(|shared| &shared.computer)
            .find(|computer| computer.id() == id)
    }

    pub fn forget(&mut self, device: &str) {
        self.0.remove(&Some(device.to_owned()));
    }

    fn computers(&self, phone: Option<&str>) -> impl Iterator<Item = &Shared> {
        self.0
            .get(&phone.map(str::to_owned))
            .into_iter()
            .flat_map(|view| &view.computers)
    }

    fn view_mut(&mut self, phone: Option<&str>) -> Option<&mut View> {
        self.0.get_mut(&phone.map(str::to_owned))
    }
}

impl Shared {
    fn new(computer: GoalComputer) -> Self {
        Self {
            computer,
            rows: Vec::new(),
            terminal: false,
            read: None,
            asked: None,
            refused: false,
            wait: None,
            crew: Crew::default(),
        }
    }

    fn poll_crew(&mut self) -> bool {
        let Some(wait) = &self.crew.wait else {
            return true;
        };
        let Some(answer) = wait.answer() else {
            return false;
        };
        self.crew.wait = None;
        match answer {
            Some(peer::Report::Workers {
                folder,
                workers,
                jobs,
            }) => {
                let named = |text: &str, most: usize| {
                    !text.trim().is_empty()
                        && text.chars().count() <= most
                        && !text.chars().any(char::is_control)
                };
                let known = workers
                    .into_iter()
                    .filter(|worker| {
                        peer::token(&worker.key)
                            && named(&worker.name, 256)
                            && worker.remaining.is_none_or(|left| left <= 100)
                    })
                    .take(32)
                    .collect();
                let jobs = jobs
                    .into_iter()
                    .filter(|job| {
                        named(&job.title, 180) && named(&job.time, 8) && named(&job.timezone, 100)
                    })
                    .take(40)
                    .collect();
                if named(&folder, 120) {
                    self.crew.read = Some(Instant::now());
                    self.crew.team = Some(Team {
                        computer: self.computer.name.trim().to_owned(),
                        id: self.computer.id().to_owned(),
                        server: self.computer.server,
                        folder,
                        workers: known,
                        jobs,
                    });
                }
            }
            // It no longer shares its agents, or it has an older Togle.
            Some(_) => self.crew.team = None,
            None => {}
        }
        true
    }

    fn poll(&mut self) -> bool {
        let Some(wait) = &self.wait else {
            return true;
        };
        let Some(answer) = wait.answer() else {
            return false;
        };
        self.wait = None;
        self.take(answer);
        true
    }

    fn take(&mut self, answer: Option<peer::Report>) {
        match answer {
            Some(peer::Report::Updates {
                terminal, mut rows, ..
            }) => {
                self.refused = false;
                if activity::validate(&mut rows, &self.computer, terminal, None).is_ok() {
                    self.rows = rows;
                    self.terminal = terminal;
                    self.read = Some(Instant::now());
                }
            }
            Some(_) => {
                self.refused = true;
                self.rows.clear();
            }
            // One lost answer does not make an older report wrong.
            None => {}
        }
    }
}

/// One session that a paired computer reads for us.
pub(crate) struct Reading {
    pub target: GoalTarget,
    pub before: Option<String>,
    computer: GoalComputer,
    wait: GoalRead,
}

impl Reading {
    pub fn start(
        setup: &Setup,
        computer: &GoalComputer,
        target: &GoalTarget,
        before: Option<String>,
    ) -> Result<Self> {
        let query = peer::Query::Read {
            target: GoalTarget {
                host: None,
                ..target.clone()
            },
            before: before.clone(),
        };
        Ok(Self {
            target: target.clone(),
            before,
            computer: computer.clone(),
            wait: computer.start(setup, query)?,
        })
    }

    pub fn poll(&self) -> Option<Result<Detail>> {
        let answer = self.wait.answer()?;
        Some(checked(answer, &self.computer, &self.target))
    }
}

fn checked(
    answer: Option<peer::Report>,
    computer: &GoalComputer,
    target: &GoalTarget,
) -> Result<Detail> {
    let name = computer.name.trim();
    let (terminal, mut detail) = match answer.with_context(|| format!("{name} did not answer."))? {
        peer::Report::Session { terminal, detail } => (terminal, *detail),
        _ => anyhow::bail!(unavailable(name)),
    };
    ensure!(detail.valid(), CHANGED);
    collect::bind(
        &mut detail.session,
        computer,
        terminal,
        &mut BTreeSet::new(),
    )?;
    ensure!(detail.session.target == *target, CHANGED);
    if !terminal {
        detail.marks.read_only();
    }
    detail.host = name.to_owned();
    Ok(detail)
}

/// An older Togle and a missing permission look the same from here.
pub(super) fn unavailable(name: &str) -> String {
    format!(
        "{name} did not allow it. Update Togle there, or check access under Settings → Devices & access."
    )
}

const UNCONFIRMED: &str =
    "The computer did not confirm delivery. Check the original agent before sending again.";

/// One reviewed change that a paired computer carries out. Its computer can
/// refuse. Without an answer nobody knows whether it happened.
pub(crate) struct Ordered {
    computer: GoalComputer,
    /// Empty for an agent that has not started yet.
    target: Option<GoalTarget>,
    wait: GoalRead,
}

impl Ordered {
    pub fn act(
        setup: &Setup,
        computer: &GoalComputer,
        target: &GoalTarget,
        turn: Option<String>,
        name: &str,
        act: Act,
    ) -> Result<Self> {
        let query = peer::Query::Act {
            target: GoalTarget {
                host: None,
                ..target.clone()
            },
            turn,
            name: name.to_owned(),
            act,
        };
        Ok(Self {
            wait: computer.start(setup, query)?,
            computer: computer.clone(),
            target: Some(target.clone()),
        })
    }

    pub fn new_work(setup: &Setup, computer: &GoalComputer, query: peer::Query) -> Result<Self> {
        Ok(Self {
            wait: computer.start(setup, query)?,
            computer: computer.clone(),
            target: None,
        })
    }

    /// The session that took it, if there is one, or why nothing happened.
    pub fn poll(&self) -> Option<std::result::Result<Option<GoalTarget>, String>> {
        let answer = self.wait.answer()?;
        let there = |target: GoalTarget| GoalTarget {
            host: Some(self.computer.id().to_owned()),
            ..target
        };
        Some(match answer {
            None => Err(UNCONFIRMED.into()),
            Some(peer::Report::Acted { target }) => {
                let target = there(target);
                if self.target.as_ref() == Some(&target) {
                    Ok(Some(target))
                } else {
                    Err(UNCONFIRMED.into())
                }
            }
            Some(peer::Report::Started { target }) if self.target.is_none() => {
                // Without a valid number the person finds it in Sessions.
                let known = target.filter(|target| peer::token(&target.version));
                Ok(known.map(there))
            }
            Some(peer::Report::Planned) if self.target.is_none() => Ok(None),
            Some(peer::Report::Refused { text }) => Err(crate::credentials::redacted(&text, 240)),
            Some(_) => Err(unavailable(self.computer.name.trim())),
        })
    }
}
