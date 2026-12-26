//! Paired services use the same restricted reports as the phone. Nothing from
//! a remote JSON object may choose the device, the pairing, or a local action.
use super::PeerBinding;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use togle_session::schedules::remote::{Request as Schedule, Response as ResultRow};
use togle_session::{
    Reply,
    group_reports::{Page, Report, Request, Response},
};

fn kinds(request: &Request) -> (&'static str, &'static str) {
    match request {
        Request::Agent(_) => ("native-service-agent", "native-service-agent-report"),
        Request::Schedule(request) => match request {
            Schedule::List | Schedule::Review { .. } => ("project-tasks", "project-tasks-report"),
            Schedule::Create(_) => ("native-create-schedule", "native-create-schedule-report"),
            Schedule::Change(_) => ("native-schedule-change", "native-schedule-change-report"),
            Schedule::Manage(_) => ("native-manage-schedule", "native-manage-schedule-report"),
            Schedule::Earlier(_) => ("native-schedule-runs", "native-schedule-runs-report"),
        },
        Request::List(Page::Inbox) => ("project-inbox", "project-inbox-report"),
        Request::List(Page::Meetings) => ("project-calendar", "project-calendar-report"),
        Request::Inbox(_) => ("native-inbox", "native-inbox-report"),
        Request::Prepare(_) => ("native-meeting-chat", "native-meeting-chat-report"),
    }
}

pub(super) fn note(id: &str, at: u64, request: &Request) -> Value {
    let mut value = json!({"kind":kinds(request).0, "at": at, "n":id});
    match request {
        Request::List(_) => {}
        Request::Agent(req) => value["request"] = json!(req),
        Request::Schedule(command) => match command {
            Schedule::List | Schedule::Review { .. } => {
                value["nativeSchedules"] = json!(true);
                if let Schedule::Review { grant } = command {
                    value["nativeScheduleReview"] = json!(grant);
                }
            }
            Schedule::Create(data) => value["request"] = json!(data),
            Schedule::Change(data) => value["request"] = json!(data),
            Schedule::Manage(data) => value["request"] = json!(data),
            Schedule::Earlier(data) => value["request"] = json!(data),
        },
        Request::Inbox(command) => value["request"] = json!(command),
        Request::Prepare(target) => value["request"] = target.request(),
    }
    value
}

pub(super) fn matches(id: &str, request: &Request, note: &Value) -> bool {
    note["n"] == id && note["kind"] == kinds(request).1
}

pub(super) fn reply(
    binding: Option<&PeerBinding>,
    request: &Request,
    note: &Value,
) -> Result<Reply> {
    let peer = binding.context("Reopen this device group.")?;
    let scope = peer.project_tasks_scope()?;
    let response = match request {
        Request::Schedule(command) => {
            let response = match command {
                Schedule::List | Schedule::Review { .. } => {
                    let allowed = note["allowed"]
                        .as_bool()
                        .context("Missing Tasks sharing status")?;
                    let report = if allowed && note.get("scheduled").is_some() {
                        Some(serde_json::from_value(note.clone())?)
                    } else {
                        None
                    };
                    ResultRow::Report(report)
                }
                Schedule::Create(_) | Schedule::Change(_) => {
                    ResultRow::Changed(serde_json::from_value(note["response"].clone())?)
                }
                Schedule::Manage(_) => {
                    ResultRow::Managed(serde_json::from_value(note["response"].clone())?)
                }
                Schedule::Earlier(_) => {
                    ResultRow::Earlier(serde_json::from_value(note["response"].clone())?)
                }
            };
            ensure!(
                command.accepts(&response),
                "Invalid paired schedule response"
            );
            Response::Schedule(response)
        }
        Request::Agent(req) => {
            let response = serde_json::from_value(note["response"].clone())?;
            ensure!(req.accepts(&response), "Invalid service setup report");
            Response::Agent(response)
        }
        Request::List(page) => {
            let allowed = note["allowed"]
                .as_bool()
                .context("Missing sharing status")?;
            let report = if !allowed {
                None
            } else {
                let report = match page {
                    Page::Inbox => Report::Inbox(serde_json::from_value(note.clone())?),
                    Page::Meetings => Report::Meetings(serde_json::from_value(note.clone())?),
                };
                ensure!(report.valid(), "Invalid shared report");
                Some(report)
            };
            Response::List {
                report,
                preparation: allowed && *page == Page::Meetings && note["canPrepare"] == true,
            }
        }
        Request::Inbox(_) => {
            let result = serde_json::from_value(note["response"].clone())?;
            if let togle_session::DeviceInboxResult::Discussion(data) = &result {
                ensure!(
                    data.task.is_none()
                        && data.revision.len() <= 256
                        && data.channel.len() <= 512
                        && data.turns.len() <= 256
                        && data.turns.iter().all(|turn| turn.text.len() <= 64 * 1024)
                        && data.notice.as_ref().is_none_or(|msg| msg.len() <= 8192),
                    "Invalid shared conversation"
                );
            }
            Response::Inbox(result)
        }
        Request::Prepare(_) => Response::Prepare(serde_json::from_value(note["response"].clone())?),
    };
    Ok(Reply::PairedService {
        device: peer.remote.clone(),
        scope,
        response,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach_setup::reads::{Query, Read, ReadProgress, ReadReply};
    use std::{sync::mpsc::sync_channel, time::Instant};

    fn binding() -> PeerBinding {
        PeerBinding {
            account: "account".into(),
            owner: "owner".into(),
            local: "this".into(),
            local_membership: 3,
            remote: "other".into(),
            remote_membership: 7,
        }
    }
    #[test]
    fn read_is_bound_to_the_member_and_one_service() -> Result<()> {
        let (reply_tx, answer) = sync_channel(1);
        let mut read = Read {
            host: "other".into(),
            binding: Some(binding()),
            query: Query::Service {
                id: "mine".into(),
                request: Box::new(Request::List(Page::Meetings)),
            },
            reply: reply_tx,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        assert_eq!(read.note(222)["kind"], "project-calendar");
        assert!(
            read.receive(&json!({"kind":"project-calendar-report","n":"other","allowed":false}))
                .is_none()
        );
        assert!(
            read.receive(&json!({"kind":"project-inbox-report","n":"mine","allowed":false}))
                .is_none()
        );
        assert!(matches!(read.receive(&json!({"kind":"project-calendar-report","n":"mine","device":"untrusted","scope":"untrusted","allowed":false,"canPrepare":true,"items":[{"title":"private"}]})),Some(ReadProgress::Complete)));
        let ReadReply::Local(reply) = answer.try_recv()?? else {
            panic!("expected local reply")
        };
        assert!(
            matches!(*reply,Reply::PairedService{device,scope,response:Response::List{report:None,preparation:false}} if device=="other" && scope==binding().project_tasks_scope()?)
        );
        Ok(())
    }
    #[test]
    fn schedule_list_is_only_from_the_expected_project_and_must_be_well_formed() -> Result<()> {
        let request = Request::Schedule(Schedule::List);
        assert_eq!(
            note("id", 1, &request),
            json!({"n":"id","at":1,"kind":"project-tasks","nativeSchedules":true})
        );
        let active = Request::Schedule(Schedule::Review {
            grant: "a".repeat(32),
        });
        assert_eq!(
            note("id", 1, &active),
            json!({"n":"id","at":1,"kind":"project-tasks","nativeSchedules":true,"nativeScheduleReview":"a".repeat(32)})
        );
        assert!(!active.reads()); // Never retry an active lookup on a new connection.
        let mut report = json!({"kind":"project-tasks-report","n":"id","scope":"attacker","allowed":false,"scheduled":[{"title":"Secret"}]});
        assert!(matches("id", &request, &report));
        assert!(!matches("other", &request, &report));
        assert!(matches!(
            reply(Some(&binding()), &request, &report)?,
            Reply::PairedService {
                response: Response::Schedule(ResultRow::Report(None)),
                ..
            }
        ));
        report["allowed"] = json!(true);
        assert!(reply(Some(&binding()), &request, &report).is_err());
        report["scheduled"] = json!([]);
        assert!(
            matches!(reply(Some(&binding()),&request,&report)?,Reply::PairedService{scope,response:Response::Schedule(ResultRow::Report(Some(_))),..} if scope==binding().project_tasks_scope()?)
        );
        Ok(())
    }
    #[test]
    fn earlier_runs_come_from_the_schedule_that_was_asked_for() -> Result<()> {
        use togle_session::schedules::{RunsQuery, ScheduleRef};
        let request = Request::Schedule(Schedule::Earlier(RunsQuery {
            target: ScheduleRef {
                id: 7,
                version: 2,
                grant: "a".repeat(32),
            },
            before: Some(40),
        }));
        assert!(request.reads());
        assert_eq!(
            note("id", 1, &request),
            json!({"n":"id","at":1,"kind":"native-schedule-runs","request":{
                "target":{"id":7,"version":2,"grant":"a".repeat(32)},"before":40}})
        );
        let answer = |response: Value| {
            let note = json!({"kind":"native-schedule-runs-report","n":"id","response":response});
            assert!(matches("id", &request, &note));
            reply(Some(&binding()), &request, &note)
        };
        let part = json!({"runs":[{"at":30,"state":"finished"}],"next":12});
        assert!(matches!(answer(part)?, Reply::PairedService {
            response: Response::Schedule(ResultRow::Earlier(Some(runs))), ..
        } if runs.next == Some(12) && runs.runs.len() == 1));
        // The device lost the right to read them.
        assert!(matches!(
            answer(Value::Null)?,
            Reply::PairedService {
                response: Response::Schedule(ResultRow::Earlier(None)),
                ..
            }
        ));
        assert!(answer(json!({"runs":[{"at":-1,"state":"finished"}]})).is_err());
        Ok(())
    }
    #[test]
    fn changes_are_never_replayed_across_a_disconnect() -> Result<()> {
        let (reply, answer) = sync_channel(1);
        let mut read = Read {
            host: "other".into(),
            binding: Some(binding()),
            query: Query::Service {
                id: "mine".into(),
                request: Box::new(Request::Prepare(
                    togle_session::group_reports::Preparation {
                        meeting: 42,
                        version: 2,
                        grant: "a".repeat(32),
                    },
                )),
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        assert_eq!(
            read.note(100)["request"],
            json!({"operation":"prepare","meeting":42,"version":2,"grant":"a".repeat(32)})
        );
        assert!(!read.reset());
        assert!(answer.try_recv()?.is_err());
        Ok(())
    }
    #[test]
    fn accept_only_a_bounded_report_with_explicit_access() -> Result<()> {
        let peer = binding();
        let request = Request::List(Page::Inbox);
        for invalid in [
            json!({"items":[]}),
            json!({"allowed":true,"items": [{"title":"private"}]}),
            json!({"allowed":true,"items": [],"agents":[{"source":"other","access":{"grant":"","target":{"job":1,"version":1,"update":null}}}]}),
        ] {
            assert!(reply(Some(&peer), &request, &invalid).is_err());
        }
        let valid = json!({"allowed":true,"items":[{"title":"Hi","source":"Work","next":"Check mail","urgent":false}],"canPrepare":true});
        assert!(reply(None, &request, &valid).is_err());
        assert!(
            matches!(reply(Some(&peer),&request,&valid)?,Reply::PairedService{response:Response::List{report:Some(Report::Inbox(report)),preparation:false},..} if report.items.len()==1)
        );
        Ok(())
    }
}
