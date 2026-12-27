//! Who lets a plan go on. The plan of a paired device needs the right of that
//! device before each agent, also hours after the device started it.
use super::{Host, Kept, Starter};
use anyhow::Result;
use std::path::Path;
use togle_session::plans::{Held, Role};

const OLDER: &str = "An older Togle started this plan and did not keep who asked for it. Resume it to go on yourself.";

fn lost(name: &str) -> String {
    format!(
        "{name} started this plan and can no longer start work here. Resume it to go on yourself."
    )
}

fn unchecked(name: &str) -> String {
    format!("Togle can’t check the access of {name} now. The plan goes on after that check.")
}

/// Whether the answer stays the same until this host starts again.
fn is_apart(error: &anyhow::Error) -> bool {
    #[cfg(feature = "reach-setup")]
    return error.is::<crate::reach_setup::standing::Apart>();
    #[cfg(not(feature = "reach-setup"))]
    {
        let _ = error;
        false
    }
}

impl Starter {
    fn name(&self) -> &str {
        match self {
            Self::Owner => "",
            Self::Device { name, .. } => name,
        }
    }
}

impl Kept {
    /// Whether only a person can let it go on.
    pub(super) fn needs_a_person(&self) -> bool {
        let name = self.by.as_ref().map(Starter::name);
        match &self.plan.held {
            Some(Held::NotStarted { text, .. }) => name.is_none_or(|name| *text != unchecked(name)),
            _ => false,
        }
    }

    fn hold(&mut self, role: Role, text: String) {
        self.plan.held = Some(Held::NotStarted { role, text });
    }
}

impl Host {
    /// Whether the plan may open its next agent. It says in the plan why not.
    pub(super) fn may_go_on(&mut self, kept: &mut Kept, role: Role) -> bool {
        let Some(by) = kept.by.clone() else {
            return false;
        };
        let id = &kept.plan.id;
        let text = if self.plans.apart.contains(id) {
            unchecked(by.name())
        } else {
            match self.still_starts(&by, Path::new(&kept.plan.folder)) {
                Ok(true) => return true,
                Ok(false) => lost(by.name()),
                Err(error) => {
                    if is_apart(&error) {
                        self.plans.apart.insert(id.clone());
                    }
                    unchecked(by.name())
                }
            }
        };
        kept.hold(role, text);
        false
    }

    #[cfg(feature = "reach-setup")]
    fn still_starts(&mut self, by: &Starter, folder: &Path) -> Result<bool> {
        let Starter::Device { from, right, .. } = by else {
            return Ok(true);
        };
        let standing = self.reach_setup.standing()?;
        let access = &mut self.reach_setup.access;
        let now = standing.starts(access, from, folder)?;
        Ok(now.as_ref() == Some(right))
    }

    #[cfg(not(feature = "reach-setup"))]
    fn still_starts(&mut self, by: &Starter, _: &Path) -> Result<bool> {
        Ok(*by == Starter::Owner)
    }

    /// An older Togle kept no starter. Its plans are the owner's only when no
    /// device ever had a right to start work here. Otherwise it asks once.
    pub(super) fn find_starter(&mut self, kept: &mut Kept, role: Role) {
        #[cfg(feature = "reach-setup")]
        let own = self.reach_setup.no_device_started().unwrap_or(false);
        #[cfg(not(feature = "reach-setup"))]
        let own = true;
        if own {
            kept.by = Some(Starter::Owner);
        } else if !kept.needs_a_person() {
            kept.hold(role, OLDER.into());
        }
    }

    /// Someone resumes a plan that stopped. What the owner started stays the
    /// owner's.
    pub(super) fn go_on_for(&mut self, kept: &mut Kept, by: Starter) {
        self.plans.apart.remove(&kept.plan.id);
        let waits = kept.plan.paused || matches!(kept.plan.held, Some(Held::NotStarted { .. }));
        if !waits || kept.by == Some(Starter::Owner) {
            return;
        }
        if let Some(role) = kept.plan.phase.role().filter(|_| !kept.finished) {
            let step = kept.plan.step(role);
            if let Some(agent) = step.session.and_then(|id| self.cli.get(&id)) {
                let _ = agent.hand_on(&step.worker.instruction, &by.devices());
            }
        }
        kept.by = Some(by);
    }

    /// Pauses the plans of devices that lost their right.
    #[cfg(feature = "reach-setup")]
    pub(in crate::server) fn pause_plans_of_devices(&mut self) {
        let of_device =
            |kept: &&Kept| kept.plan.running() && matches!(kept.by, Some(Starter::Device { .. }));
        let rows: Vec<_> = self
            .plans
            .store
            .plans()
            .filter(of_device)
            .cloned()
            .collect();
        for mut kept in rows {
            let (Some(by), Some(role)) = (kept.by.clone(), kept.plan.phase.role()) else {
                continue;
            };
            let folder = Path::new(&kept.plan.folder);
            if !kept.needs_a_person() && matches!(self.still_starts(&by, folder), Ok(false)) {
                kept.hold(role, lost(by.name()));
                self.keep_plan(kept);
            }
        }
    }
}
