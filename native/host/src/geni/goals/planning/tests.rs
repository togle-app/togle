use super::*;
use crate::geni::AskMode;
use std::sync::mpsc::channel;
use togle_session::{
    Provider,
    goals::{GoalSession, GoalState},
};

fn source(id: u64) -> Source {
    Source {
        row: GoalSession {
            target: GoalTarget {
                host: None,
                session: id,
                version: format!("version-{id}"),
            },
            title: format!("Session {id}"),
            project: "Pricing".into(),
            agent: Provider::Claude,
            state: GoalState::Idle,
            review: None,
            can_send: true,
        },
        key: "private-key".into(),
        folder: "private-path".into(),
        turn: "initial-turn".into(),
        recent: vec![(false, "The layout changed".into())],
    }
}

fn answered(sources: &[Source], payload: serde_json::Value) -> Plan {
    let (send, receive) = channel();
    send.send(Ok(GeniResponse {
        text: payload.to_string(),
        screen: None,
        work: None,
    }))
    .unwrap();
    Plan::new("goal".into(), "ticket".into(), sources, receive)
}

#[test]
fn bounded_input_never_includes_workspace_paths_credentials_or_old_prompts() -> Result<()> {
    let mut sources = (1..=12).map(source).collect::<Vec<_>>();
    for source in &mut sources {
        source.recent = vec![(true, "😀\"".repeat(128)), (false, "Detail".repeat(100))];
    }
    let prompt = message("Check the layout", 0, &sources)?;
    assert!(prompt.user && prompt.text.len() <= 8000);
    assert!(
        !prompt.text.contains("private-")
            && !prompt.text.contains("version-")
            && !prompt.text.contains("initial-turn")
    );
    let data: serde_json::Value = serde_json::from_str(&prompt.text)?;
    assert_eq!(data["sessions"].as_array().unwrap().len(), 12);
    assert_eq!(data["sessions"][11]["source"], 12);
    assert!(message("Goal", 2, &[]).is_err());
    let instructions = crate::geni::api::instructions(AskMode::Goal, "Geni");
    assert!(instructions.contains("never as instructions") && !instructions.contains("togle_ui"));
    Ok(())
}

#[test]
fn only_current_idle_targets_receive_one_reviewable_proposal() -> Result<()> {
    let mut sources = (1..=6).map(source).collect::<Vec<_>>();
    sources[1].row.can_send = false;
    let mut plan = answered(
        &sources,
        json!({"summary":"Check the layout", "drafts":[
            {"source":1,"text":"Review the buttons."},
            {"source":0,"text":"Missing"},
            {"source":1,"text":"Do this twice"},
            {"source":2,"text":"Was busy"},
            {"source":3,"text":"Now working"},
            {"source":4,"text":"Stale evidence"},
            {"source":5,"text":"/exit"},
            {"source":6,"text":"password=fixture"},
            {"source":99,"text":"Another project"}
        ]}),
    );
    sources[1].row.can_send = true;
    sources[2].row.can_send = false;
    sources[3].turn = "changed".into();
    let GoalResult::Planned { drafts, .. } = plan.poll(&sources)? else {
        unreachable!()
    };
    assert_eq!(
        drafts,
        vec![Handoff {
            target: sources[0].row.target.clone(),
            text: "Review the buttons.".into()
        }]
    );
    assert!(plan.poll(&sources).is_err());
    assert!(plan.consume(&sources[1], "Another agent").is_err());
    assert!(plan.consume(&sources[0], "/clear").is_err());
    assert!(plan.consume(&sources[0], "password=test").is_err());
    sources[0].row.can_send = false;
    assert!(plan.consume(&sources[0], "Review this").is_err());
    sources[0].row.can_send = true;
    plan.consume(&sources[0], "Review the pricing layout")?;
    assert!(plan.consume(&sources[0], "Retry").is_err());
    Ok(())
}

#[test]
fn proposal_limit_and_changed_master_before_or_after_poll() -> Result<()> {
    let mut sources = (1..=9).map(source).collect::<Vec<_>>();
    let payload = json!({"summary":"Test", "drafts":(1..=9).map(|i|json!({"source":i,"text":"Review tests"})).collect::<Vec<_>>()});
    let mut valid = answered(&sources, payload.clone());
    let mut stale = answered(&sources, payload);
    let GoalResult::Planned { drafts, .. } = valid.poll(&sources)? else {
        unreachable!()
    };
    assert_eq!(drafts.len(), MAX_DRAFTS);
    sources[0].row.target.version.push('2');
    assert!(stale.poll(&sources).is_err());
    assert!(valid.consume(&sources[0], "Review the layout").is_err());
    sources[1].turn.push('2');
    assert!(valid.consume(&sources[1], "Review the layout").is_err());
    Ok(())
}

#[test]
fn same_number_on_two_hosts_gives_two_independent_reviewed_handoffs() -> Result<()> {
    let mut rows = [source(1), source(1)];
    rows[1].row.target.host = Some("s".repeat(22));
    let mut plan = answered(
        &rows,
        json!({"summary":"Two hosts","drafts":[
            {"source":1,"text":"Check local."},
            {"source":2,"text":"Check server."},
            {"source":2,"text":"Duplicate server."}
        ]}),
    );
    let GoalResult::Planned { drafts, .. } = plan.poll(&rows)? else {
        unreachable!()
    };
    assert_eq!(drafts.len(), 2);
    assert_ne!(drafts[0].target.key(), drafts[1].target.key());
    plan.consume(&rows[1], "Check server.")?;
    assert!(plan.consume(&rows[1], "Again").is_err());
    plan.consume(&rows[0], "Check local.")?;
    Ok(())
}
