//! Reviews of what an agent waits with. "Allow once" and YOLO need a review
//! that shows every command whole. Otherwise the review says why and offers
//! the session, or a refusal.
use super::{
    Need, Row,
    review::{Draft, Order, YOLO_TIME},
    sessions::{base, draft},
    told,
};
use crate::geni::goals::act::Act;
use anyhow::Result;
use togle_session::{
    connector_title,
    geni_work::{Fact, Open, Review, Wish},
    whole::Unseen,
};

fn again(row: &Row, open: &Open, allow: bool) -> Option<Wish> {
    let (target, request) = (row.target().clone(), open.id.clone());
    Some(if open.question {
        Wish::Reply {
            target,
            request,
            choice: None,
        }
    } else {
        Wish::Decide {
            target,
            request,
            allow,
        }
    })
}

fn order(row: &Row, open: &Open, allow: bool) -> Vec<Order> {
    let act = Act::Decide {
        request: open.id.clone(),
        allow,
        seal: open.seal.clone(),
    };
    vec![Order::new(row, act)]
}

/// Everything about a request that stands beside its text.
fn facts(open: &Open) -> Vec<Fact> {
    let mut facts = Vec::new();
    let whole = open.whole.as_deref();
    if let Some(tool) = whole.and_then(|whole| whole.connector.as_deref()) {
        let title = connector_title(tool);
        facts.push(Fact::new("App", title.as_deref().unwrap_or(tool)));
    }
    if whole.is_some_and(|whole| whole.files) {
        facts.push(Fact::new("Action", "Change these files"));
    }
    if let Some(folder) = open.place() {
        facts.push(Fact::new("Folder", folder));
    }
    if let Some(note) = whole.and_then(|whole| whole.note.as_deref()) {
        facts.push(Fact::new("How it runs", note));
    }
    if let Some(reason) = whole.and_then(|whole| whole.reason.as_deref()) {
        facts.push(Fact::new("Reason of the agent", reason));
    }
    facts
}

/// The review of a request that a person can't judge from here.
pub(super) fn partly(row: &Row, open: &Open, why: Unseen) -> Draft {
    let title = if open.question {
        "Answer in the session"
    } else {
        "Decide in the session"
    };
    let mut review = base(title, "Review request", row);
    review.quote = Some(open.text.clone());
    review.facts = facts(open);
    let danger = open.danger().map(|danger| format!("{danger} "));
    review.caution = Some(danger.unwrap_or_default() + why.words());
    review.open = true;
    review.again = again(row, open, false);
    review.confirm = String::new();
    let mut orders = Vec::new();
    if !open.question && open.refuse {
        review.confirm = "Refuse".into();
        orders = order(row, open, false);
    }
    draft(review, Need::Terminal, orders)
}

pub(super) fn decide(row: &Row, open: &Open, allow: bool) -> Result<Draft> {
    if open.question || !allow && !open.refuse {
        return Err(told("Open the session to answer this request."));
    }
    if let Some(why) = open.unseen() {
        return Ok(partly(row, open, why));
    }
    let title = if allow {
        "Allow once"
    } else {
        "Refuse request"
    };
    let mut review = base(title, title, row);
    review.quote = Some(open.words().to_owned());
    review.facts = facts(open);
    if allow {
        review.caution = open.danger().map(str::to_owned);
        review.danger = review.caution.is_some();
    }
    review.again = again(row, open, allow);
    Ok(draft(review, Need::Terminal, order(row, open, allow)))
}

/// What waits runs at once with YOLO, so a person sees all of it before.
fn waiting(row: &Row, review: &mut Review) -> (Option<Unseen>, Vec<String>) {
    let commands: Vec<_> = row
        .marks
        .open
        .iter()
        .filter(|open| !open.question)
        .collect();
    let lines: Vec<_> = commands.iter().map(|open| open.words()).collect();
    review.quote = (!lines.is_empty()).then(|| lines.join("\n\n"));
    // Where they run and what sets one apart. The commands don't say it.
    for fact in commands.iter().flat_map(|open| facts(open)) {
        if !review.facts.contains(&fact) {
            review.facts.push(fact);
        }
    }
    let part = commands.iter().find_map(|open| open.unseen());
    let more = || {
        if lines.is_empty() {
            Unseen::Here
        } else {
            Unseen::More
        }
    };
    let why = part.or_else(|| row.marks.more.then(more));
    let seals = commands.iter().filter_map(|open| open.seal.clone());
    (why, seals.collect())
}

pub(super) fn yolo(row: &Row, enabled: bool) -> Result<Draft> {
    if row.target().host.is_some() {
        return Err(told("Change YOLO on the computer that runs the agent."));
    }
    match row.marks.yolo {
        None => return Err(told("Change this in the agent's own terminal.")),
        Some(now) if now == enabled => {
            return Err(told(if enabled {
                "YOLO is already on."
            } else {
                "YOLO is already off."
            }));
        }
        Some(_) => {}
    }
    let title = if enabled {
        "Turn YOLO on"
    } else {
        "Turn YOLO off"
    };
    let mut review = base(title, "Review YOLO change", row);
    review.again = Some(Wish::Yolo {
        target: row.target().clone(),
        enabled,
    });
    let mut seals = Vec::new();
    if enabled {
        let (why, known) = waiting(row, &mut review);
        if let Some(why) = why {
            review.title = "Decide in the session".into();
            review.notes = vec!["YOLO would allow this at once.".into()];
            review.caution = Some(why.words().into());
            review.open = true;
            review.confirm = String::new();
            return Ok(draft(review, Need::Yolo, Vec::new()));
        }
        seals = known;
        review.caution = Some(
            "The agent can run commands and change files without asking, including pending actions. Later commands run without being shown to you first. Changes may be irreversible.".into(),
        );
        review.notes = vec![YOLO_TIME.into()];
        review.danger = true;
    }
    let act = Act::Yolo { enabled, seals };
    Ok(draft(review, Need::Yolo, vec![Order::new(row, act)]))
}

#[cfg(test)]
mod tests {
    use super::super::{
        question::{Question, Viewer},
        review::Change,
        sessions::{answer, choose, together},
        tests,
    };
    use super::*;
    use std::path::Path;
    use togle_session::{geni_work::Whole, goals::GoalState};

    fn row(host: &str, open: Vec<Open>) -> Row {
        let mut row = tests::row(1, "Export", host, GoalState::Waiting);
        row.marks.open = open;
        row.marks.yolo = Some(false);
        row
    }

    fn command(text: &str) -> Open {
        Open {
            id: "2".into(),
            text: "npm run clean".into(),
            refuse: true,
            whole: Some(Box::new(Whole {
                text: text.into(),
                folder: Some("/work/shop".into()),
                ..Whole::default()
            })),
            seal: Some("a".repeat(64)),
            warning: Some("It deletes files or folders for good.".into()),
            ..Open::default()
        }
    }

    fn partial() -> Open {
        Open {
            whole: None,
            unseen: Some(Unseen::Long),
            ..command("")
        }
    }

    fn acts(draft: &Draft) -> Vec<Act> {
        let Change::Sessions(orders) = &draft.change else {
            panic!("A change of sessions");
        };
        orders.iter().map(|order| order.act.clone()).collect()
    }

    #[test]
    fn allow_once_shows_the_whole_command_and_keeps_its_seal() {
        let text = "npm run clean\n  rm -rf  dist";
        let open = command(text);
        let draft = decide(&row("DESK", vec![open.clone()]), &open, true).unwrap();
        assert_eq!(draft.review.confirm, "Allow once");
        assert_eq!(draft.review.quote.as_deref(), Some(text));
        assert_eq!(draft.review.facts, [Fact::new("Folder", "/work/shop")]);
        assert!(draft.review.danger && !draft.review.open);
        let act = Act::Decide {
            request: "2".into(),
            allow: true,
            seal: open.seal,
        };
        assert_eq!(acts(&draft), [act]);
    }

    /// The same on this computer, for a phone, and on a paired computer.
    #[test]
    fn a_command_that_a_review_cannot_show_gets_a_refusal_and_its_session() {
        let older = Open {
            unseen: None,
            seal: None,
            approve: true,
            ..partial()
        };
        for (host, open) in [("DESK", partial()), ("VEGA", partial()), ("VEGA", older)] {
            for allow in [true, false] {
                let draft = decide(&row(host, vec![open.clone()]), &open, allow).unwrap();
                assert!(draft.review.open && draft.review.confirm == "Refuse");
                let caution = draft.review.caution.clone().unwrap();
                assert!(caution.starts_with("It deletes files or folders for good. "));
                assert!(caution.ends_with(open.unseen().unwrap().words()));
                let refuse = Act::Decide {
                    request: "2".into(),
                    allow: false,
                    seal: open.seal.clone(),
                };
                assert_eq!(acts(&draft), [refuse]);
            }
        }
    }

    #[test]
    fn yolo_needs_every_waiting_command_in_the_review() {
        let first = command("npm run clean");
        let second = Open {
            id: "3".into(),
            seal: Some("b".repeat(64)),
            ..command("cargo test\ncargo build")
        };
        let mut desk = row("DESK", vec![first.clone(), second.clone()]);
        let draft = yolo(&desk, true).unwrap();
        assert_eq!(
            draft.review.quote.as_deref(),
            Some("npm run clean\n\ncargo test\ncargo build")
        );
        let act = Act::Yolo {
            enabled: true,
            seals: vec!["a".repeat(64), "b".repeat(64)],
        };
        assert_eq!(acts(&draft), [act]);
        // Both run in the same folder, and one runs in another way.
        let apart = Open {
            whole: second.whole.clone().map(|whole| {
                let note = Some("Runs in the background.".into());
                Box::new(Whole { note, ..*whole })
            }),
            ..second
        };
        let told = yolo(&row("DESK", vec![first.clone(), apart.clone()]), true).unwrap();
        let place = Fact::new("Folder", "/work/shop");
        let how = Fact::new("How it runs", "Runs in the background.");
        assert_eq!(told.review.facts, [place, how.clone()]);
        let once = decide(&row("DESK", vec![apart.clone()]), &apart, true).unwrap();
        assert!(once.review.facts.contains(&how));
        desk.marks.more = true;
        let blocked = |row: &Row, why: Unseen| {
            let draft = yolo(row, true).unwrap();
            assert!(draft.review.open && draft.review.confirm.is_empty());
            assert_eq!(draft.review.caution.as_deref(), Some(why.words()));
            assert!(acts(&draft).is_empty());
        };
        blocked(&desk, Unseen::More);
        blocked(&row("DESK", vec![first, partial()]), Unseen::Long);
        let mut terminal = row("DESK", Vec::new());
        terminal.marks.more = true;
        blocked(&terminal, Unseen::Here);
        assert!(yolo(&row("DESK", Vec::new()), true).is_ok());
    }

    #[test]
    fn a_plan_in_part_takes_changes_and_a_question_in_part_nothing() {
        let question = Question::new(Viewer::Window(1), "context", Path::new("."), "");
        let plan = Open {
            id: "4:0".into(),
            question: true,
            text: "1. Read the code.…".into(),
            choices: vec!["Keep planning".into()],
            free: true,
            unseen: Some(Unseen::Long),
            seal: Some("c".repeat(64)),
            ..Open::default()
        };
        let desk = row("DESK", vec![plan.clone()]);
        let draft = choose(&question, &desk, &plan, Some(0)).unwrap();
        assert!(draft.review.open && draft.review.confirm == "Send answer");
        assert_eq!(draft.review.caution.as_deref(), Some(Unseen::Long.words()));
        assert!(choose(&question, &desk, &plan, Some(1)).is_err());
        assert!(answer(&question, &desk, &plan, "Skip the last step").is_ok());

        let part = Open {
            choices: Vec::new(),
            free: false,
            ..plan
        };
        let desk = row("DESK", vec![part.clone()]);
        for draft in [
            choose(&question, &desk, &part, Some(0)).unwrap(),
            answer(&question, &desk, &part, "Yes").unwrap(),
        ] {
            assert!(draft.review.open && draft.review.confirm.is_empty());
            assert!(acts(&draft).is_empty());
        }
        assert!(together(&question, &[desk.clone(), desk], "Yes").is_err());
    }
}
