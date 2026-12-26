//! The plans of this computer on disk. A step stands there before its agent
//! opens, so a restart never opens a second agent for it.
use crate::archive::{Archive, Row};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    ops::ControlFlow,
    path::{Path, PathBuf},
};
use togle_session::{
    FromDevice,
    plans::{Held, LISTED, Mark, Phase, Plan, Role},
};

pub const FILE: &str = "plans.json";
const FORMAT: u32 = 1;
const LARGEST: u64 = 64 * 1024 * 1024;
/// Where finished plans are after they left the list.
const SHELF: &str = "goals";
/// So many of them come at once.
const PART: usize = 30;
/// One message to a paired device has room for this.
const PART_BYTES: usize = 128 * 1024;
const UNREADABLE: &str =
    "Togle could not read the saved plans on this computer. Update it before starting a plan.";
const UNSURE: &str = "Togle closed while its session opened. Look for the session first.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub plan: Plan,
    /// The agent of the current step is done.
    #[serde(default)]
    pub finished: bool,
    /// The step whose agent opens. It is unknown whether it did when the host
    /// ends before it knows the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<Role>,
    /// Who lets it go on. Absent in a plan from an older Togle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Starter>,
}

/// Who started a plan, or resumed it for someone who may not go on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "who", rename_all = "snake_case")]
pub enum Starter {
    /// A person at this computer.
    Owner,
    Device {
        #[serde(flatten)]
        from: FromDevice,
        name: String,
        /// Its right to start work, as it was then.
        right: String,
    },
}

impl Starter {
    /// The devices that need their right until the agent has its words.
    pub fn devices(&self) -> Vec<FromDevice> {
        match self {
            Self::Owner => Vec::new(),
            Self::Device { from, .. } => vec![from.clone()],
        }
    }
}

#[derive(Serialize)]
struct Saving<'a> {
    format: u32,
    plans: &'a [Kept],
}

#[derive(Deserialize)]
struct Saved {
    format: u32,
    plans: Vec<Kept>,
}

pub struct Store {
    plans: Vec<Kept>,
    /// Absent after a file that this build can't read. That file stays.
    file: Option<PathBuf>,
    unsaved: bool,
    earlier: Archive,
    /// Some plans left the list.
    moved: bool,
}

impl Store {
    pub fn open(root: &Path) -> Self {
        let file = root.join(FILE);
        let plans = read(&file);
        let earlier = Archive::new(root);
        let moved = earlier.page(SHELF, None, 1, PART_BYTES);
        Self {
            file: plans.is_ok().then_some(file),
            plans: plans.unwrap_or_default(),
            unsaved: false,
            moved: moved.is_ok_and(|rows| !rows.is_empty()),
            earlier,
        }
    }

    /// The newest first.
    pub fn plans(&self) -> impl Iterator<Item = &Kept> {
        self.plans.iter()
    }

    pub fn has_earlier(&self) -> bool {
        self.moved
    }

    /// The plans that left the list before this one, the newest first, and
    /// whether there are more. `take` leaves out the ones that the asking
    /// device may not see.
    pub fn earlier(
        &self,
        before: Option<&Mark>,
        mut take: impl FnMut(Plan) -> Option<Plan>,
    ) -> Result<(Vec<Plan>, bool)> {
        let before = before.map(|mark| (mark.started, mark.id.as_str()));
        let (mut plans, mut size, mut more) = (Vec::new(), 0, false);
        let mut unreadable = None;
        self.earlier.each(SHELF, before, |row| {
            let kept: Kept = match serde_json::from_slice(&row.body) {
                Ok(kept) => kept,
                Err(error) => {
                    unreadable = Some(error);
                    return ControlFlow::Break(());
                }
            };
            let Some(plan) = take(kept.plan) else {
                return ControlFlow::Continue(());
            };
            size += row.body.len();
            // The part ends early when its plans are long.
            more = plans.len() == PART || !plans.is_empty() && size > PART_BYTES;
            if more {
                return ControlFlow::Break(());
            }
            plans.push(plan);
            ControlFlow::Continue(())
        })?;
        unreadable.map_or(Ok((plans, more)), |error| Err(error.into()))
    }

    pub fn get(&self, id: &str) -> Option<&Kept> {
        self.plans.iter().find(|kept| kept.plan.id == id)
    }

    /// Adds a plan before anything starts for it.
    pub fn add(&mut self, kept: Kept) -> Result<()> {
        let before = self.plans.clone();
        self.move_finished()?;
        self.plans.insert(0, kept);
        self.save().inspect_err(|_| self.plans = before)
    }

    /// The oldest finished plans leave the list for another one. They are on
    /// the disk before the list is saved without them.
    fn move_finished(&mut self) -> Result<()> {
        let mut over = (self.plans.len() + 1).saturating_sub(LISTED);
        let mut moved = Vec::new();
        for (at, kept) in self.plans.iter().enumerate().rev() {
            if over == 0 {
                break;
            }
            if matches!(kept.plan.phase, Phase::Done | Phase::Stopped) {
                moved.push(at);
                over -= 1;
            }
        }
        if moved.is_empty() {
            return Ok(());
        }
        let row = |at: &usize| -> Result<_> {
            let kept = &self.plans[*at];
            let row = Row {
                place: kept.plan.started,
                id: kept.plan.id.clone(),
                body: serde_json::to_vec(kept)?,
            };
            Ok((SHELF, row))
        };
        let rows = moved.iter().map(row).collect::<Result<Vec<_>>>()?;
        self.earlier.keep(rows)?;
        self.moved = true;
        for at in moved {
            self.plans.remove(at);
        }
        Ok(())
    }

    /// Writes down that an agent opens now. Nothing changes when the disk
    /// does not take it.
    pub fn claim(&mut self, id: &str, role: Role) -> Result<()> {
        let kept = self.find(id).context("This plan is no longer here.")?;
        let before = kept.opens.replace(role);
        let saved = crate::save::now(|| self.save());
        if saved.is_err()
            && let Some(kept) = self.find(id)
        {
            kept.opens = before;
        }
        saved
    }

    /// Keeps what happened. The clock tries again after a disk error.
    pub fn put(&mut self, kept: Kept) {
        if let Some(place) = self.find(&kept.plan.id) {
            *place = kept;
            self.unsaved = true;
            self.save_again();
        }
    }

    pub fn forget(&mut self, id: &str) {
        self.plans.retain(|kept| kept.plan.id != id);
        self.unsaved = true;
        self.save_again();
    }

    pub fn save_again(&mut self) {
        if self.unsaved && self.save().is_ok() {
            self.unsaved = false;
        }
    }

    fn find(&mut self, id: &str) -> Option<&mut Kept> {
        self.plans.iter_mut().find(|kept| kept.plan.id == id)
    }

    fn save(&self) -> Result<()> {
        let path = self.file.as_deref().context(UNREADABLE)?;
        let saving = Saving {
            format: FORMAT,
            plans: &self.plans,
        };
        crate::save::bytes(path, serde_json::to_vec(&saving)?)
    }
}

fn read(path: &Path) -> Result<Vec<Kept>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    ensure!(file.metadata()?.len() <= LARGEST, "Too many plans");
    let saved: Saved = serde_json::from_reader(io::BufReader::new(file))?;
    ensure!(saved.format == FORMAT, "Plans of another build");
    let mut plans = saved.plans;
    for kept in &mut plans {
        if let Some(role) = kept.opens.take() {
            kept.plan.held = Some(Held::NotStarted {
                role,
                text: UNSURE.into(),
            });
        }
    }
    Ok(plans)
}

#[cfg(test)]
mod tests {
    use super::{super::tests::kept, *};

    #[test]
    fn a_start_that_a_restart_cut_off_waits_for_a_person() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut store = Store::open(root.path());
        store.add(kept("first-plan"))?;
        store.claim("first-plan", Role::Review)?;
        let store = Store::open(root.path());
        let kept = store.get("first-plan").unwrap();
        assert_eq!(kept.opens, None);
        assert!(matches!(
            &kept.plan.held,
            Some(Held::NotStarted { role: Role::Review, text }) if text == UNSURE
        ));
        Ok(())
    }

    #[test]
    fn a_file_of_a_newer_build_stays_and_nothing_new_starts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join(FILE);
        let newer = r#"{"format":2,"plans":[],"rules":true}"#;
        std::fs::write(&path, newer)?;
        let mut store = Store::open(root.path());
        let problem = store.add(kept("first-plan")).unwrap_err();
        assert_eq!(problem.to_string(), UNREADABLE);
        assert_eq!(store.plans().count(), 0);
        store.forget("first-plan");
        assert_eq!(std::fs::read_to_string(path)?, newer);
        Ok(())
    }

    #[test]
    fn goals_that_left_the_list_come_back_in_parts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut store = Store::open(root.path());
        assert!(!store.has_earlier() && store.earlier(None, Some)?.0.is_empty());
        let count = LISTED + 2 * PART + 1;
        for index in 0..count {
            let mut plan = kept(&format!("plan-{index:04}"));
            // Two of them always start in the same second.
            plan.plan.started = i64::try_from(index / 2)?;
            plan.plan.phase = Phase::Done;
            store.add(plan)?;
        }
        let store = Store::open(root.path());
        assert!(store.has_earlier());
        let (mut all, mut before) = (Vec::new(), None);
        loop {
            let (plans, more) = store.earlier(before.as_ref(), Some)?;
            assert!(plans.len() <= PART);
            before = plans.last().map(|plan| Mark {
                started: plan.started,
                id: plan.id.clone(),
            });
            all.extend(plans.into_iter().map(|plan| plan.id));
            if !more {
                break;
            }
        }
        let expected = (0..=2 * PART).rev().map(|index| format!("plan-{index:04}"));
        assert_eq!(all, expected.collect::<Vec<_>>());
        // A device that may see only some of them gets these in full parts.
        let even = |plan: Plan| plan.id.ends_with(['0', '2', '4', '6', '8']).then_some(plan);
        let (plans, more) = store.earlier(None, even)?;
        assert!(plans.len() == PART && more);
        let mark = Mark {
            started: plans[PART - 1].started,
            id: plans[PART - 1].id.clone(),
        };
        let (plans, more) = store.earlier(Some(&mark), even)?;
        assert_eq!((plans.len(), more), (1, false));
        assert_eq!(plans[0].id, "plan-0000");
        Ok(())
    }

    #[test]
    fn old_goals_move_and_any_number_can_run() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut store = Store::open(root.path());
        for index in 0..LISTED {
            let mut plan = kept(&format!("plan-{index:04}"));
            if index == 3 || index == 5 {
                plan.plan.phase = Phase::Done;
            }
            store.add(plan)?;
        }
        store.add(kept("plan-new-1"))?;
        assert!(store.get("plan-0003").is_none() && store.get("plan-0005").is_some());
        store.add(kept("plan-new-2"))?;
        assert_eq!(store.plans().count(), LISTED);
        store.add(kept("plan-new-3"))?;
        assert_eq!(store.plans().next().unwrap().plan.id, "plan-new-3");
        let again = Store::open(root.path());
        assert_eq!(again.plans().count(), LISTED + 1);
        assert!(again.get("plan-0000").is_some());
        let earlier = again.earlier.page(SHELF, None, 10, usize::MAX)?;
        assert_eq!(earlier.len(), 2);
        Ok(())
    }
}
