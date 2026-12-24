use super::*;
use crate::cli::scripted::{Cli, Mode};
use serde_json::json;

#[test]
fn codex_progress_permission_and_final_are_distinct() {
    use Event::*;
    let event = |p| codex(&json!({"type":"event_msg", "payload":p}), "main");
    for (payload, expected) in [
        (json!({"type":"turn_started"}), Work),
        (json!({"type":"agent_message","phase":"commentary"}), Work),
        (json!({"type":"request_permissions"}), Question(None)),
        (
            json!({"type":"agent_message","phase":"commentary","questions":[{}]}),
            Question(None),
        ),
        (
            json!({"type":"item_started","item":{"type":"agentMessage","phase":"finalAnswer"}}),
            Work,
        ),
        (
            json!({"type":"item_completed","item":{"type":"agentMessage","phase":"finalAnswer"}}),
            Answer,
        ),
        (json!({"type":"turn_complete","status":"success"}), Answer),
        (
            json!({"type":"turn_complete","status":"cancelled"}),
            Interrupted,
        ),
        (
            json!({"type":"turn_complete","error":{"message":"error"}}),
            Failed,
        ),
        (json!({"type":"error","will_retry":true}), Work),
        (json!({"type":"task_aborted"}), Interrupted),
        (json!({"type":"shutdown_complete"}), Interrupted),
    ] {
        assert_eq!(event(payload.clone()), Some(expected), "{payload}");
    }
    assert_eq!(
        event(json!({"type":"turn_failed","thread_id":"helper"})),
        None
    );
    assert_eq!(
        event(json!({"type":"agent_message","message":"error, waiting, finished"})),
        None
    );
    assert_eq!(event(json!({"type":"token_count"})), None);
}

#[test]
fn claude_tool_questions_and_failures_do_not_become_answers() {
    use Event::*;
    let block = |name| json!({"type":"tool_use","name":name});
    let say = |reason: &str, content: Value| {
        json!({
            "type":"assistant","message":{"role":"assistant","stop_reason":reason,"content":content}
        })
    };
    let ask = say("tool_use", json!([block("Read"), block("AskUserQuestion")]));
    assert_eq!(claude(&ask), Some(Question(None)));
    let turn = say("end_turn", json!([{"type":"text","text":"Done"}]));
    assert_eq!(claude(&turn), Some(Answer));
    for flag in ["isSidechain", "isMeta", "isCompactSummary"] {
        let mut copy = turn.clone();
        copy[flag] = true.into();
        assert_eq!(claude(&copy), None);
    }
    assert_eq!(claude(&say("end_turn", json!([block("Bash")]))), Some(Work));
    assert_eq!(claude(&say("max_tokens", json!([]))), Some(Failed));
    assert_eq!(
        claude(&json!({"type":"assistant","isApiErrorMessage":true})),
        Some(Failed)
    );
    let cancel = json!({"type":"user","message":{"role":"user","content":[
        {"type":"text","text":"[Request interrupted by user for tool use]"}
    ]}});
    assert_eq!(claude(&cancel), Some(Interrupted));
}

#[test]
fn only_the_matching_result_can_clear_a_question() {
    let request = |id| {
        claude(&json!({"type":"assistant","message":{"role":"assistant",
            "content":[{"type":"tool_use","name":"AskUserQuestion","id":id}]}}))
        .unwrap()
    };
    let result = |id| {
        claude(&json!({"type":"user","message":{"role":"user",
            "content":[{"type":"tool_result","tool_use_id":id}]}}))
        .unwrap()
    };
    let mut last = None;
    Report::record(&mut last, request("a"), 5, 10);
    let waiting = last.unwrap();
    assert!(waiting.event.waiting());
    Report::record(&mut last, result("b"), 5, 11);
    Report::record(&mut last, Event::ToolFinished, 5, 12);
    assert_eq!(last, Some(waiting));
    Report::record(&mut last, result("a"), 5, 13);
    assert_eq!(last.unwrap().event, Event::Work);
    Report::record(&mut last, Event::Interrupted, 5, 14);
    Report::record(&mut last, result("a"), 5, 15);
    assert_eq!(last.unwrap().event, Event::Interrupted);
}

#[test]
fn hermes_stop_must_be_an_assistant_response_without_more_tools() {
    use Event::*;
    assert_eq!(hermes(true, false, "stop"), Work);
    assert_eq!(hermes(false, true, "stop"), Work);
    assert_eq!(hermes(false, false, "stop"), Answer);
    assert_eq!(hermes(false, false, "aborted"), Interrupted);
    assert_eq!(hermes(false, false, "error"), Failed);
    assert_eq!(hermes(false, false, "length"), Failed);
}

#[test]
fn only_confirmed_work_becomes_ready_and_the_badge_is_stable() {
    use AgentStatus::*;
    let cli = Cli::new(Mode::Idle);
    let state = || cli.journal.live().agent_status();
    assert_eq!(state(), Idle);
    cli.program.act(|script| script.mode = Mode::Asking);
    assert_eq!(state(), Waiting);
    cli.program.act(|script| script.mode = Mode::Idle);
    cli.stays();
    assert_eq!(state(), Idle);
    cli.program.act(|script| script.mode = Mode::Working);
    assert_eq!(state(), Working);
    cli.program.act(|script| script.mode = Mode::Idle);
    cli.stays();
    assert!(cli.journal.take_finished_turn());
    assert_eq!(state(), Ready);
    assert!(!cli.journal.take_finished_turn());
    assert_eq!(state(), Ready);
    cli.program.act(|script| script.mode = Mode::Working);
    assert_eq!(state(), Working);
    cli.escape_in_terminal();
    cli.act(|script| script.mode = Mode::Idle);
    assert_eq!(state(), Idle);
    cli.end();
    assert_eq!(state(), Stopped);
}

#[test]
fn failed_agent_exit_clears_a_pending_question_and_stays_failed() {
    let cli = Cli::new(Mode::Asking);
    assert_eq!(cli.journal.live().agent_status(), AgentStatus::Waiting);
    cli.fail(23);
    for _ in 0..2 {
        let ended = cli.journal.live();
        assert_eq!(ended.agent_status(), AgentStatus::Failed);
        assert!(ended.ended && !ended.working && ended.waiting == 0);
    }
}

#[test]
fn an_interruption_cannot_turn_into_a_successful_review() {
    let mut activity = Activity::default();
    activity.observe(Prompt::Working, true, false, None, 0);
    activity.observe(Prompt::Unknown, false, false, None, 1);
    activity.observe(Prompt::Ready, false, false, None, 1);
    assert_eq!(activity.status(Prompt::Ready, false), AgentStatus::Idle);
    assert_eq!(activity.status(Prompt::Ready, true), AgentStatus::Watching);
    let failure = Some(Report {
        event: Event::Failed,
        at: 101,
        position: 4,
    });
    activity.observe(Prompt::Ready, false, true, failure, 1);
    assert_eq!(activity.status(Prompt::Ready, false), AgentStatus::Failed);
    activity.sent();
    activity.observe(Prompt::Working, false, false, failure, 1);
    assert_eq!(
        activity.status(Prompt::Working, false),
        AgentStatus::Working
    );
    activity.observe(Prompt::Ready, false, true, failure, 1);
    assert_eq!(activity.status(Prompt::Ready, false), AgentStatus::Idle);
}

#[test]
fn the_program_can_finish_behind_a_partially_drawn_screen() {
    let mut activity = Activity::default();
    activity.observe(Prompt::Working, true, false, None, 0);
    activity.observe(Prompt::Unknown, false, true, None, 0);
    assert_eq!(activity.status(Prompt::Unknown, false), AgentStatus::Ready);
    let question = Some(Report {
        event: Event::Question(None),
        at: 102,
        position: 5,
    });
    activity.observe(Prompt::Working, true, false, question, 0);
    assert_eq!(
        activity.status(Prompt::Working, false),
        AgentStatus::Waiting
    );
    activity.observe(Prompt::Unknown, false, true, question, 0);
    assert_eq!(activity.status(Prompt::Unknown, false), AgentStatus::Idle);
}

#[cfg(feature = "reach-setup")]
#[test]
fn remote_frames_never_wait_on_a_busy_journal() {
    let cli = Cli::new(Mode::Working);
    cli.journal.take_finished_turn();
    assert_eq!(cli.journal.reported_status(), Some(AgentStatus::Working));
    {
        let _busy = cli.journal.state.lock().unwrap();
        assert_eq!(cli.journal.reported_status(), None);
    }
    cli.program.act(|script| script.mode = Mode::Idle);
    cli.stays();
    cli.journal.take_finished_turn();
    assert_eq!(cli.journal.reported_status(), Some(AgentStatus::Ready));
}
