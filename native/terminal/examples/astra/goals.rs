//! The dialogs of a goal: its review before it starts and how far it is.
use crate::{Studio, desk, phone, sized};
use togle_native_terminal::{
    pages::{
        geni::{self, NoticeRow, Overview},
        goals::{self, Choice, Planner, of},
    },
    ui::{AgentMark, Symbol},
    view,
};
use togle_session::{
    Provider,
    plans::{Phase, Plan, Role, Step, Worker},
};

const GOAL: &str = "Fix the checkout layout";
const FORM: &str = "Fix the checkout form on small screens";

/// Decisions with the sample of the design.
fn decisions(studio: &Studio) {
    let row = |symbol, title: &str, detail: &str, action: &str| NoticeRow {
        symbol,
        title: title.into(),
        detail: detail.into(),
        action: action.into(),
        new: false,
        dismiss: false,
    };
    let task = Symbol::Tasks;
    let mail = Symbol::Inbox;
    let rows = [
        row(
            task,
            "Review the welcome screen",
            "My computer · Work · Needs input",
            "Answer",
        ),
        row(
            mail,
            "Can we ship on Friday?",
            "Maya Chen · Work · By 3 PM",
            "Open",
        ),
        row(mail, "Storefront launch review", "Maya Chen · Work", "Open"),
        row(
            mail,
            "Which screen goes in the demo?",
            "Sofia Reed · #launch · Work",
            "Open",
        ),
        row(
            mail,
            "Check the mobile export layout",
            "Leo Santos · WEB-218 · Work",
            "Open",
        ),
        row(
            mail,
            "CSV export is off by one day",
            "Leo Santos · Work",
            "Open",
        ),
        row(mail, "Dinner on Friday?", "Avery Lin · Personal", "Open"),
        row(
            task,
            "Fix dates in CSV exports",
            "My computer · Work · Ready for review",
            "Review",
        ),
    ];
    for shot in [desk("v-notices"), phone("v-phone-notices")] {
        studio.shot(shot, |ctx| {
            let page = Overview {
                host: "My computer",
                away: None,
                activity: false,
                unseen: 0,
                rows: &rows,
                missing: &[],
                earlier: None,
            };
            geni::overview(ctx, view::narrow(ctx), page);
        });
    }
}

/// Running work, schedules and the next meetings.
fn activity(studio: &Studio) {
    let row = |symbol, title: &str, detail: &str| NoticeRow {
        symbol,
        title: title.into(),
        detail: detail.into(),
        action: "Open".into(),
        new: false,
        dismiss: false,
    };
    let meeting = |title: &str, at: &str| {
        let detail = format!("Tuesday, September 15 · {at} · Prepare a brief");
        row(Symbol::Calendar2, title, &detail)
    };
    let rows = [
        row(
            Symbol::Tasks,
            "Verify the Friday release",
            "My computer · Work · Working",
        ),
        row(
            Symbol::Clock,
            "Summarize release changes",
            "My computer · Weekly · Fri, Sep 18 at 16:30 Europe/Berlin · Ready · 2026-09-11 16:30",
        ),
        meeting("Team standup", "9:30 AM"),
        meeting("Storefront design review", "11:00 AM"),
        meeting("Lunch with Avery", "12:30 PM"),
        meeting("Engineering sync", "3:00 PM"),
    ];
    studio.shot(desk("v-activity"), |ctx| {
        let page = Overview {
            host: "My computer",
            away: None,
            activity: true,
            unseen: 0,
            rows: &rows,
            missing: &[],
            earlier: None,
        };
        geni::overview(ctx, view::narrow(ctx), page);
    });
}

pub fn draw(studio: &Studio) {
    decisions(studio);
    activity(studio);
    for (shot, title, more, instructions) in [
        (desk("desk-plan-empty"), "", false, false),
        (phone("phone-plan-empty"), "", false, false),
        (desk("r-plan-goal"), GOAL, false, false),
        (desk("r-plan-custom"), GOAL, true, false),
        (desk("r-plan-instr"), GOAL, true, true),
        (phone("r-phone-plan"), GOAL, false, false),
        (phone("r-phone-plan-custom"), GOAL, true, false),
        (desk("desk-plan-edited"), FORM, false, false),
        (phone("phone-plan-edited"), FORM, false, false),
        (sized("w400-plan", [400., 900.]), FORM, false, false),
        (sized("w350-plan", [350., 900.]), FORM, false, false),
    ] {
        let edited = shot.name.ends_with("edited");
        let mut goal = title.to_owned();
        let mut folder = "storefront".to_owned();
        let [mut writer, mut reviewer] = Role::BOTH.map(|role| role.suggested(title));
        if edited {
            reviewer = "Check the form on a small phone.".into();
        }
        studio.shot(shot, |ctx| {
            let agent = |name: &str, id: &str, mark: &str| Choice {
                name: name.into(),
                mark: Some(AgentMark::of(id, mark)),
            };
            goals::planner(
                ctx,
                view::narrow(ctx),
                Planner {
                    goal: &mut goal,
                    folder: &mut folder,
                    project: "storefront".into(),
                    computers: vec!["My computer".into()],
                    computer: 0,
                    agents: vec![
                        agent("Claude Code", "claude", "Claude Code"),
                        agent("Codex · work-codex", "codex", "Codex"),
                    ],
                    implement: Some(0),
                    review: Some(1),
                    named: false,
                    words: [&mut writer, &mut reviewer],
                    edited,
                    more,
                    instructions,
                    problem: title
                        .is_empty()
                        .then(|| togle_session::plans::NO_GOAL.to_owned()),
                    starting: false,
                },
            );
        });
    }
    for (shot, title, phase, paused) in [
        (
            desk("v-goal-working-details"),
            GOAL,
            Phase::Implement,
            false,
        ),
        (desk("v-goal-ready-details"), GOAL, Phase::Ready, false),
        (phone("v-phone-goal-details"), GOAL, Phase::Implement, false),
        (desk("desk-goal-open-paused"), FORM, Phase::Implement, true),
        (
            phone("phone-goal-open-paused"),
            FORM,
            Phase::Implement,
            true,
        ),
        (desk("desk-goal-open-done"), FORM, Phase::Done, false),
        (phone("phone-goal-open-done"), FORM, Phase::Done, false),
    ] {
        let shown = of::progress(
            &plan(title, phase, paused),
            of::Computer {
                name: "My computer",
                symbol: Symbol::Monitor,
                online: true,
                read_only: false,
            },
        );
        studio.shot(shot, |ctx| {
            goals::progress(ctx, view::narrow(ctx), &shown);
        });
    }
}

fn plan(title: &str, phase: Phase, paused: bool) -> Plan {
    let ready = matches!(phase, Phase::Ready | Phase::Done);
    let step = |provider, task, report: &str| Step {
        worker: Worker {
            provider,
            profile: "work".into(),
            instruction: String::new(),
        },
        account: None,
        task,
        session: task,
        report: ready.then(|| report.to_owned()),
    };
    Plan {
        id: "sample000".into(),
        title: title.into(),
        folder: "storefront".into(),
        project: "storefront".into(),
        implement: step(
            Provider::Claude,
            Some(1),
            "Prepared the sample change for independent review. Nothing was published.",
        ),
        review: step(
            Provider::Codex,
            ready.then_some(2),
            "Reviewed the sample change. It is ready for your decision. Nothing was published.",
        ),
        phase,
        paused,
        held: None,
        started: 0,
        changed: 0,
    }
}
