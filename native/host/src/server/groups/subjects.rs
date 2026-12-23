//! Local subject placement and folding. The grouping preference doesn't
//! participate in session lookup, workspace ownership, or access checks.
use super::{MAX_ENTRIES, eligible};
use anyhow::{Context, Result, ensure};
use togle_session::{AgentGroups, Session, SubjectFold};

pub(super) fn enable(groups: &mut AgentGroups, context: Option<String>) {
    let subjects = &mut groups.subjects;
    subjects.enabled = context.is_some();
    if let Some(context) = context
        && subjects.connection.as_ref() != Some(&context)
    {
        subjects.sorted.clear();
        subjects.connection = Some(context);
    }
}

pub(super) fn place(
    groups: &mut AgentGroups,
    sessions: &[Session],
    session: u64,
    group: String,
    subject: String,
    earlier: bool,
) -> Result<()> {
    let row = sessions
        .iter()
        .find(|s| s.id == session && eligible(s) && !groups.archived.contains(&s.id))
        .context("Select a visible agent session.")?;
    fold(
        groups,
        sessions,
        group.clone(),
        subject.clone(),
        earlier,
        false,
    )?;
    if AgentGroups::home(row) == group && groups.automatic_subject(row.id) == Some(subject.as_str())
    {
        groups.placed.remove(&session);
        groups.subjects.placed.remove(&session);
    } else {
        groups.placed.insert(session, group);
        groups.subjects.placed.insert(session, subject);
    }
    Ok(())
}

pub(super) fn fold(
    groups: &mut AgentGroups,
    sessions: &[Session],
    group: String,
    subject: String,
    earlier: bool,
    folded: bool,
) -> Result<()> {
    let lower = subject.to_lowercase();
    ensure!(
        group != "scheduled"
            && !subject.trim().is_empty()
            && subject.chars().count() <= 40
            && !subject.chars().any(char::is_control)
            && sessions
                .iter()
                .filter(|s| eligible(s)
                    && !groups.archived.contains(&s.id)
                    && groups.group(s) == group
                    && groups.subject(s) == Some(subject.as_str()))
                .nth(1)
                .is_some(),
        "This subject is no longer shown. Check the Agents list."
    );
    let folds = &mut groups.subjects.folded;
    folds.retain(|at| {
        at.group != group || at.earlier != earlier || at.subject.to_lowercase() != lower
    });
    if folded {
        ensure!(folds.len() < MAX_ENTRIES, "Too many folded subjects.");
        folds.push(SubjectFold {
            group,
            subject,
            earlier,
        });
    }
    Ok(())
}
