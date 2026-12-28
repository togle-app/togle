use super::super::QuickTask;
use super::*;
use togle_session::{GroupAccess, Provider, SharedAgentGroup, SharedGroupKind};

fn project() -> (Target, SharedSession, GroupAccess) {
    let mut session = super::tests::remote().sessions.remove(0);
    let group = SharedAgentGroup {
        member: 1,
        name: "Release".into(),
        kind: SharedGroupKind::Project,
    };
    let access = GroupAccess {
        revision: "e".repeat(64),
        projects: vec![1],
        editable: vec![],
    };
    session.group = Some(group.clone());
    (
        Target::from_report("other", "Server", &group, &access),
        session,
        access,
    )
}

fn load(
    remote: &mut Remote,
    choice: &mut Option<Choice>,
    access: Option<GroupAccess>,
    session: SharedSession,
) {
    let draft = Draft::default();
    let mut call = |action| {
        Ok(match action {
            Action::StartDeviceRead {
                device,
                task: None,
                include_setup: true,
                ..
            } => {
                assert_eq!(device, "other");
                Reply::DeviceReadTicket(1)
            }
            Action::DeviceRead { ticket: 1 } => Reply::PairedSessions {
                sessions: vec![session.clone()],
                history: None,
                can_setup: true,
                geni_sessions: false,
                can_usage: None,
                services: None,
                group_access: access.clone(),
            },
            Action::StartDeviceAgentRequest {
                device,
                request: DeviceAgentRequest::Inventory,
            } => {
                assert_eq!(device, "other");
                Reply::DeviceReadTicket(2)
            }
            Action::DeviceRead { ticket: 2 } => {
                Reply::DeviceAgentResult(DeviceAgentResult::Setup(super::tests::setup()))
            }
            _ => panic!("The picker may only read the report and profiles"),
        })
    };
    for _ in 0..3 {
        assert_eq!(remote.poll(&mut call, &draft, choice), None);
    }
}

#[test]
fn new_shared_project_task_never_retargets_a_hidden_draft() {
    let (target, _, _) = project();
    let mut quick = QuickTask {
        choice: Some(Choice::Local(10, 33)),
        ..Default::default()
    };
    quick.draft.text = "unsent".into();
    quick.open_paired_group(target.clone());
    assert!(quick.open && quick.remote.is_none() && quick.error.is_some());
    assert_eq!(quick.choice, Some(Choice::Local(10, 33)));
    assert_eq!(quick.draft.text, "unsent");
    quick.draft = Draft::default();
    quick.open_paired_group(target);
    assert!(quick.open && quick.choice.is_none() && quick.focus_editor);
    assert_eq!(quick.remote.unwrap().group_name(), Some("Release"));
}

#[test]
fn a_changed_host_report_cannot_fall_back_to_a_default_directory_or_another_master() {
    for case in 0..4 {
        let (target, mut session, mut access) = project();
        match case {
            0 => access.projects.clear(),
            1 => access.revision = "d".repeat(64),
            2 => session.group.as_mut().unwrap().name = "Replaced".into(),
            _ => {}
        }
        let mut remote = Remote::for_group(target);
        let mut choice = Some(Choice::Profile(Provider::Claude, "one".into()));
        load(
            &mut remote,
            &mut choice,
            (case != 3).then_some(access),
            session,
        );
        assert!(remote.error.is_some() && choice.is_none());
        assert!(remote.profiles().is_empty() && remote.recipients().is_empty());
        assert_eq!(remote.group_name(), Some("Release"));
        assert!(
            remote
                .submit(
                    &mut |_| unreachable!(),
                    &Choice::Profile(Provider::Claude, "one".into())
                )
                .is_err()
        );
    }
}

#[test]
fn a_remote_group_can_launch_only_a_new_profile_and_requires_an_explicit_choice_after_uncertain_delivery()
 {
    for ack in [false, true] {
        let (target, session, access) = project();
        let mut remote = Remote::for_group(target);
        let mut choice = None;
        load(&mut remote, &mut choice, Some(access), session);
        assert!(matches!(choice, Some(Choice::Profile(..))));
        assert_eq!(
            (remote.profiles().len(), remote.recipients().len()),
            (Provider::ALL.len(), 0)
        );
        let invalid = Choice::Profile(Provider::Hermes, "changed".into());
        for item in [invalid, Choice::Remote("1".into())] {
            assert!(remote.submit(&mut |_| unreachable!(), &item).is_err());
        }
        choice = Some(Choice::Profile(Provider::Hermes, "one".into()));
        let mut call = |action| {
            Ok(match action {
                Action::StartDeviceAgentRequest {
                    device,
                    request:
                        DeviceAgentRequest::Organize {
                            revision,
                            change:
                                SharedGroupChange::Start {
                                    member: 1,
                                    provider: Provider::Hermes,
                                    profile,
                                },
                        },
                } => {
                    assert_eq!(device, "other");
                    assert_eq!(revision, "e".repeat(64));
                    assert_eq!(profile, "one");
                    Reply::DeviceReadTicket(6)
                }
                Action::DeviceRead { ticket: 6 } if ack => {
                    Reply::DeviceAgentResult(DeviceAgentResult::Started("83".into()))
                }
                Action::DeviceRead { ticket: 6 } => {
                    return Err(std::io::Error::other("lost confirmation"));
                }
                _ => panic!("Only one explicit group start is allowed"),
            })
        };
        remote.submit(&mut call, choice.as_ref().unwrap()).unwrap();
        assert!(
            remote
                .submit(&mut |_| unreachable!(), choice.as_ref().unwrap())
                .is_err()
        );
        let draft = Draft {
            text: "Keep my task".into(),
            ..Default::default()
        };
        assert!(remote.poll(&mut call, &draft, &mut choice).is_none());
        if ack {
            assert_eq!(choice, Some(Choice::Remote("83".into())));
            assert!(remote.group_name().is_none() && remote.sending());
        } else {
            assert!(choice.is_none() && remote.error.is_some() && !remote.sending());
            assert_eq!(remote.group_name(), Some("Release"));
        }
    }
}
