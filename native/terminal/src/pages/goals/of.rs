//! What the card and the progress of a goal say, from the plan that the
//! computer keeps.
use super::{Button, Card, GoalAct, Progress, Step, StepState, Tone};
use crate::{ui::Symbol, view::Look};
use togle_session::plans::{Held, Phase, Plan, READ_ONLY, Role};

/// What the page knows about the computer that keeps the plan.
#[derive(Clone, Copy, Debug)]
pub struct Computer<'a> {
    pub name: &'a str,
    pub symbol: Symbol,
    pub online: bool,
    /// Geni may not start agents there.
    pub read_only: bool,
}

const STOPPED: &str = "The plan stopped. No further steps will run.";
const UNREAD: &str = "The answer is in its session.";

/// Why a running plan does not go on now, in words for a person.
fn held(plan: &Plan, at: Computer<'_>) -> Option<String> {
    if !at.online {
        return Some(format!("{} is offline. Reconnect to continue.", at.name));
    }
    if plan.paused {
        return Some("You paused this plan. Resume when you’re ready.".into());
    }
    if at.read_only {
        return Some(READ_ONLY.into());
    }
    Some(match plan.held.as_ref()? {
        Held::Waits => "The agent waits for your answer. Open its session.".into(),
        Held::Commands => {
            "The agent started a command that still runs. The plan goes on after it.".into()
        }
        Held::Failed => "The agent ran into a problem. Open its session.".into(),
        Held::Interrupted => "Someone stopped the agent’s turn. Open its session.".into(),
        Held::Ended => "The agent’s session ended before it was done.".into(),
        Held::ReadOnly => READ_ONLY.into(),
        Held::NotStarted { text, .. } => text.clone(),
        Held::Changed => "The linked session changed. Check the task before continuing.".into(),
    })
}

/// The color, the heading and the sentence of a plan.
pub fn describe(plan: &Plan, at: Computer<'_>) -> (Tone, &'static str, String) {
    match plan.phase {
        Phase::Implement | Phase::Review => match held(plan, at) {
            Some(why) => (Tone::Waiting, "Plan paused", why),
            None if plan.phase == Phase::Implement => (
                Tone::Working,
                "Geni is coordinating",
                "Preparing the change. An independent review comes next.".into(),
            ),
            None => (
                Tone::Working,
                "Geni is coordinating",
                "Reviewing the proposed change before returning it to you.".into(),
            ),
        },
        Phase::Ready | Phase::Done => {
            let report = plan.review.report.clone();
            let label = if plan.phase == Phase::Ready {
                "Ready for review"
            } else {
                "Completed"
            };
            (Tone::Ready, label, report.unwrap_or_else(|| UNREAD.into()))
        }
        Phase::Stopped => (Tone::Waiting, "Stopped", STOPPED.into()),
    }
}

fn button(act: GoalAct, words: &'static str, look: Look) -> Button {
    Button {
        act,
        words,
        look,
        symbol: None,
        arrow: false,
        enabled: true,
    }
}

/// The buttons of a card, or of the progress when `detail` holds.
pub fn buttons(plan: &Plan, at: Computer<'_>, detail: bool) -> Vec<Button> {
    let view = || Button {
        arrow: true,
        ..button(GoalAct::Open, "View plan", Look::Text)
    };
    let close = || button(GoalAct::Close, "Close", Look::Plain);
    match plan.phase {
        Phase::Implement | Phase::Review => {
            let mut all = Vec::new();
            if detail {
                let mut stop = button(GoalAct::Stop, "Stop plan", Look::Quiet);
                stop.enabled = at.online;
                all.push(stop);
            }
            if !at.online {
                all.push(Button {
                    symbol: Some(Symbol::Offline),
                    ..button(GoalAct::Reconnect, "Reconnect", Look::Soft)
                });
            } else if plan.paused || matches!(plan.held, Some(Held::NotStarted { .. })) {
                let mut resume = button(GoalAct::Resume, "Resume", Look::Outline);
                resume.enabled = !at.read_only;
                all.push(resume);
            } else {
                all.push(button(GoalAct::Pause, "Pause", Look::Outline));
            }
            if !detail {
                all.push(view());
            }
            all
        }
        Phase::Ready if detail => {
            let mut done = button(GoalAct::Finish, "Mark goal done", Look::Primary);
            done.enabled = at.online;
            vec![done]
        }
        Phase::Ready => vec![button(GoalAct::Open, "Review result", Look::Primary)],
        Phase::Done | Phase::Stopped if detail => vec![close()],
        Phase::Done => vec![view()],
        Phase::Stopped => vec![close()],
    }
}

/// The card on Today. Finished and stopped plans have none.
pub fn card(key: String, plan: &Plan, at: Computer<'_>) -> Option<Card> {
    if !(plan.running() || plan.phase == Phase::Ready) {
        return None;
    }
    let (tone, label, body) = describe(plan, at);
    Some(Card {
        key,
        tone,
        label: label.into(),
        computer: at.name.into(),
        symbol: at.symbol,
        title: plan.title.clone(),
        body,
        buttons: buttons(plan, at, false),
    })
}

/// The task of this step is part of the plan, so it does not ask for itself
/// while the card does.
pub fn tasks_of(plan: &Plan) -> impl Iterator<Item = u64> + '_ {
    Role::BOTH
        .into_iter()
        .filter_map(|role| plan.step(role).task)
}

fn done(plan: &Plan, role: Role) -> bool {
    match role {
        Role::Implement => !matches!(plan.phase, Phase::Implement | Phase::Stopped),
        Role::Review => matches!(plan.phase, Phase::Ready | Phase::Done),
    }
}

fn step(plan: &Plan, role: Role, at: Computer<'_>) -> Step {
    let one = plan.step(role);
    let current = plan.phase.role() == Some(role);
    let (state, words) = if done(plan, role) {
        (
            StepState::Done,
            one.report.clone().unwrap_or_else(|| UNREAD.into()),
        )
    } else if plan.phase == Phase::Stopped {
        let started = one.session.is_some() || one.task.is_some();
        let state = if started {
            StepState::Waiting
        } else {
            StepState::Queued
        };
        (state, "Stopped".into())
    } else if current {
        // The sentence above the steps says why it waits.
        let words = match role {
            Role::Implement => "Preparing a local change…",
            Role::Review => "Reviewing the proposed change…",
        };
        let state = if held(plan, at).is_some() {
            StepState::Waiting
        } else {
            StepState::Working
        };
        (state, words.into())
    } else {
        (StepState::Queued, "Waiting for implementation".into())
    };
    Step {
        role,
        title: format!("{} · {}", role.title(), one.agent()),
        detail: format!("{words} · {}", at.name),
        state,
        opens: one.task.is_some(),
    }
}

/// The dialog with both steps.
pub fn progress(plan: &Plan, at: Computer<'_>) -> Progress {
    let (_, label, summary) = describe(plan, at);
    Progress {
        label: label.into(),
        title: plan.title.clone(),
        summary,
        steps: Role::BOTH
            .into_iter()
            .map(|role| step(plan, role, at))
            .collect(),
        buttons: buttons(plan, at, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Provider, plans::Worker};

    fn plan(phase: Phase) -> Plan {
        let step = |provider, task| togle_session::plans::Step {
            worker: Worker {
                provider,
                profile: "work".into(),
                instruction: "Do it.".into(),
            },
            account: None,
            task,
            session: task,
            report: None,
        };
        Plan {
            id: "0a1b2c3d".into(),
            title: "Fix the checkout layout".into(),
            folder: "C:/dev/storefront".into(),
            project: "storefront".into(),
            implement: step(Provider::Claude, Some(4)),
            review: step(Provider::Codex, None),
            phase,
            paused: false,
            held: None,
            started: 1,
            changed: 1,
        }
    }

    fn here() -> Computer<'static> {
        Computer {
            name: "My computer",
            symbol: Symbol::Monitor,
            online: true,
            read_only: false,
        }
    }

    fn words(buttons: &[Button]) -> Vec<&str> {
        buttons.iter().map(|button| button.words).collect()
    }

    #[test]
    fn a_running_plan_says_which_step_works_and_what_comes_next() {
        let mut plan = plan(Phase::Implement);
        let card = card("here".into(), &plan, here()).unwrap();
        assert_eq!(card.tone, Tone::Working);
        assert_eq!(card.label, "Geni is coordinating");
        assert_eq!(
            card.body,
            "Preparing the change. An independent review comes next."
        );
        assert_eq!(words(&card.buttons), ["Pause", "View plan"]);
        let shown = progress(&plan, here());
        assert_eq!(shown.steps[0].title, "Implementation · Claude Code");
        assert_eq!(
            shown.steps[0].detail,
            "Preparing a local change… · My computer"
        );
        assert_eq!(shown.steps[0].state, StepState::Working);
        assert!(shown.steps[0].opens);
        assert_eq!(
            shown.steps[1].detail,
            "Waiting for implementation · My computer"
        );
        assert_eq!(shown.steps[1].state, StepState::Queued);
        assert!(!shown.steps[1].opens);
        assert_eq!(words(&shown.buttons), ["Stop plan", "Pause"]);

        plan.phase = Phase::Review;
        plan.implement.report = Some("Changed the grid.".into());
        let shown = progress(&plan, here());
        assert_eq!(shown.steps[0].detail, "Changed the grid. · My computer");
        assert_eq!(shown.steps[0].state, StepState::Done);
        assert_eq!(shown.steps[1].state, StepState::Working);
        assert_eq!(
            shown.summary,
            "Reviewing the proposed change before returning it to you."
        );
    }

    #[test]
    fn a_plan_that_can_not_go_on_says_why_and_what_helps() {
        let mut plan = plan(Phase::Implement);
        plan.paused = true;
        let (tone, label, body) = describe(&plan, here());
        assert_eq!((tone, label), (Tone::Waiting, "Plan paused"));
        assert_eq!(body, "You paused this plan. Resume when you’re ready.");
        // Its step keeps the words of the work and does not run.
        let step = &progress(&plan, here()).steps[0];
        assert_eq!(step.state, StepState::Waiting);
        assert_eq!(step.detail, "Preparing a local change… · My computer");
        assert_eq!(
            words(&buttons(&plan, here(), false)),
            ["Resume", "View plan"]
        );
        // Offline comes before the pause, and only Reconnect helps.
        let away = Computer {
            online: false,
            name: "Remote PC",
            ..here()
        };
        let (_, _, body) = describe(&plan, away);
        assert_eq!(body, "Remote PC is offline. Reconnect to continue.");
        let found = buttons(&plan, away, true);
        assert_eq!(words(&found), ["Stop plan", "Reconnect"]);
        assert!(!found[0].enabled);

        plan.paused = false;
        let only_read = Computer {
            read_only: true,
            ..here()
        };
        assert_eq!(describe(&plan, only_read).2, READ_ONLY);
        for (held, part) in [
            (Held::Waits, "waits for your answer"),
            (Held::Commands, "still runs"),
            (Held::Failed, "ran into a problem"),
            (Held::Interrupted, "stopped the agent’s turn"),
            (Held::Ended, "ended before it was done"),
            (Held::Changed, "linked session changed"),
        ] {
            plan.held = Some(held);
            let (tone, _, body) = describe(&plan, here());
            assert_eq!(tone, Tone::Waiting);
            assert!(body.contains(part), "{body}");
        }
        plan.held = Some(Held::NotStarted {
            role: Role::Implement,
            text: "Codex is not installed on this computer.".into(),
        });
        assert_eq!(
            describe(&plan, here()).2,
            "Codex is not installed on this computer."
        );
        assert_eq!(
            words(&buttons(&plan, here(), false)),
            ["Resume", "View plan"]
        );
    }

    #[test]
    fn a_person_marks_a_reviewed_plan_done() {
        let mut plan = plan(Phase::Ready);
        plan.review.report = Some("The change is fine.".into());
        let card = card("here".into(), &plan, here()).unwrap();
        assert_eq!(
            (card.label.as_str(), card.body.as_str()),
            ("Ready for review", "The change is fine.")
        );
        assert_eq!(words(&card.buttons), ["Review result"]);
        assert_eq!(words(&progress(&plan, here()).buttons), ["Mark goal done"]);
        plan.phase = Phase::Done;
        assert!(super::card("here".into(), &plan, here()).is_none());
        let shown = progress(&plan, here());
        assert_eq!(shown.label, "Completed");
        assert_eq!(words(&shown.buttons), ["Close"]);
    }

    #[test]
    fn a_stopped_plan_keeps_what_it_did_and_starts_nothing() {
        let plan = plan(Phase::Stopped);
        assert!(card("here".into(), &plan, here()).is_none());
        let shown = progress(&plan, here());
        assert_eq!(shown.summary, STOPPED);
        assert_eq!(shown.steps[0].detail, "Stopped · My computer");
        assert_eq!(shown.steps[0].state, StepState::Waiting);
        assert_eq!(shown.steps[1].state, StepState::Queued);
        assert_eq!(tasks_of(&plan).collect::<Vec<_>>(), [4]);
    }
}
