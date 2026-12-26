//! A schedule of a paired computer that shares only its name and its next run.
//! The computer gives the times, the history and the buttons with the right to
//! control schedules.
use super::{Cadence, Plan, PlanKey};
use crate::ui::schedule::paired::Entry;

/// The next run stands in the time of this device, because its computer does
/// not say its own.
pub fn named(entry: &Entry<'_>) -> Plan {
    let next = entry.job.next;
    let next = next.and_then(|at| chrono::DateTime::from_timestamp(at, 0));
    let next = next.map(|at| at.with_timezone(&chrono::Local));
    Plan {
        key: PlanKey::Paired {
            pairing: entry.device.to_owned(),
            id: entry.id,
        },
        title: entry.job.title.clone(),
        computer: entry.name.to_owned(),
        server: entry.server,
        account: String::new(),
        tool: String::new(),
        folder: String::new(),
        instructions: None,
        cadence: Cadence::Once,
        at: next.map_or_else(String::new, |at| at.format("%H:%M").to_string()),
        zone: String::new(),
        next: next.map(|at| at.date_naive().to_string()),
        active: entry.job.enabled,
        access: None,
        blocked: Some(format!(
            "{} shares only the name and the next run of this schedule.",
            entry.name
        )),
        editable: false,
        runnable: false,
        runs: Vec::new(),
        earlier: false,
        reading: false,
        checks: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jobs::PlanState;
    use crate::ui::schedule::paired::{Report, entries};

    #[test]
    fn a_schedule_without_its_details_keeps_a_row_and_a_name_of_its_own() {
        let row = |title: &str, enabled: bool, next: Option<i64>| {
            serde_json::from_value(serde_json::json!({
                "title": title, "enabled": enabled, "next": next, "state": null
            }))
            .unwrap()
        };
        let at = 1_789_560_000;
        let rows = [
            row("Check the builds", true, Some(at)),
            row("Check the builds", false, Some(at + 60)),
            row("Send the report", true, None),
        ];
        let report = Report {
            device: "pair",
            name: "VEGA",
            server: true,
            scheduled: &rows,
            schedule_setup: None,
        };
        let plans: Vec<_> = entries(&[report], "", None).iter().map(named).collect();
        // The next run comes first and the paused one last.
        let states: Vec<_> = plans.iter().map(Plan::state).collect();
        let parts = [PlanState::Active, PlanState::Completed, PlanState::Paused];
        assert_eq!(states, parts);
        // Two with one name still have a page each.
        assert_ne!(plans[0].key, plans[2].key);
        assert!(plans.iter().all(|plan| plan.named_only() && !plan.runnable));
        let words: Vec<_> = plans.iter().map(|plan| plan.timing(true)).collect();
        assert!(words[0].starts_with("Next run "));
        assert_eq!(words[1..], ["Completed", "Paused"]);
        // The same rows in the next answer keep their pages.
        let again: Vec<_> = entries(&[report], "", None).iter().map(named).collect();
        let keys = |plans: &[Plan]| {
            plans
                .iter()
                .map(|plan| plan.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&plans), keys(&again));
    }
}
