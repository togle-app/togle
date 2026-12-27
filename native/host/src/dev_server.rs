//! Enrollment bridge. This local CLI never outputs an account or a key.
//! It can neither replace a membership nor approve access on the manager.
use super::{Action, Client, Reply, Result, SecretText};
use std::io::{self, IsTerminal, Read};
use std::time::{Duration, Instant};
use togle_session::{
    DeviceSetup,
    server_setup::{Answer, Operation, Request, SENT_NOTICE, Status},
};

pub(super) fn handle(client: &mut Client) -> Result<()> {
    anyhow::ensure!(
        !io::stdin().is_terminal(),
        "Use the private Dev setup request"
    );
    let mut data = SecretText(String::new());
    let request = io::stdin()
        .lock()
        .take(4097)
        .read_to_string(&mut data.0)
        .ok()
        .filter(|len| *len <= 4096)
        .and_then(|_| serde_json::from_str::<Request>(&data.0).ok());
    drop(data);
    let status = request
        .and_then(|req| dispatch(req, |action| client.call(action).ok()))
        .unwrap_or(Answer::Status(Status::Unavailable));
    println!("{}", serde_json::to_string(&status)?);
    Ok(())
}

fn dispatch(req: Request, mut call: impl FnMut(Action) -> Option<Reply>) -> Option<Answer> {
    if matches!(
        req.operation,
        Operation::Share { .. } | Operation::Assistant { .. }
    ) {
        let Reply::DeviceSetup(setup) = call(Action::DeviceSetup)? else {
            return None;
        };
        if !valid_email(&req.email)
            || !setup.available
            || !setup.headless
            || !setup.paired
            || setup.busy
            || setup.manager.is_some()
            || !setup.email.as_deref()?.eq_ignore_ascii_case(&req.email)
        {
            return None;
        }
        return match req.operation {
            Operation::Share { request } => match call(Action::ReviewServerSharing { request })? {
                Reply::ServerSharing(review) if review.valid() => Some(Answer::Sharing(review)),
                _ => None,
            },
            Operation::Assistant { request } => match call(Action::ReviewServerAssistant {
                request,
            })? {
                Reply::ServerAssistant(review) if review.valid() => Some(Answer::Assistant(review)),
                _ => None,
            },
            _ => None,
        };
    }
    run(req, |action| match call(action)? {
        Reply::DeviceSetup(info) => Some(info),
        _ => None,
    })
    .map(Answer::Status)
}

fn valid_email(email: &str) -> bool {
    email.len() <= 320
        && email.contains('@')
        && !email.chars().any(char::is_whitespace)
        && !email.chars().any(char::is_control)
}

fn state(info: &DeviceSetup, email: &str) -> Status {
    if !info.available || !info.headless || info.manager.is_some() {
        Status::Unavailable
    } else if info.paired || info.membership_saved {
        Status::AlreadyPaired
    } else if info.busy {
        Status::Busy
    } else if let Some(account) = info.email.as_deref() {
        if account.eq_ignore_ascii_case(email) {
            Status::SignedIn
        } else {
            Status::AccountMismatch
        }
    } else {
        Status::SignedOut
    }
}

fn run(req: Request, mut call: impl FnMut(Action) -> Option<DeviceSetup>) -> Option<Status> {
    let Request { email, operation } = req;
    if !valid_email(&email) {
        return None;
    }
    let before = state(&call(Action::DeviceSetup)?, &email);
    let sending = matches!(operation, Operation::SendCode);
    let action = match (before, operation) {
        (Status::SignedOut, Operation::SendCode) => Action::SendDeviceCode {
            email: email.clone(),
        },
        (Status::SignedOut, Operation::Verify { code })
            if !code.0.trim().is_empty() && code.0.len() <= 64 =>
        {
            Action::VerifyDeviceCode {
                email: email.clone(),
                code,
            }
        }
        (Status::SignedIn, Operation::Join { name, invitation })
            if !name.trim().is_empty()
                && name.chars().count() <= 60
                && !name.chars().any(char::is_control)
                && !invitation.0.is_empty()
                && invitation.0.len() <= 1200 =>
        {
            Action::JoinDeviceGroup {
                invitation,
                name,
                replace: false,
            }
        }
        (_, Operation::Inspect) => return Some(before),
        (Status::SignedOut | Status::SignedIn, _) => return None,
        _ => return Some(before),
    };
    let joining = matches!(action, Action::JoinDeviceGroup { .. });
    let mut info = call(action)?;
    if joining {
        return Some(match state(&info, &email) {
            Status::Busy => Status::WaitingForApproval,
            Status::AlreadyPaired => Status::AlreadyPaired,
            _ => Status::Unavailable,
        });
    }
    let start = Instant::now();
    while info.busy && start.elapsed() < Duration::from_secs(35) {
        std::thread::sleep(Duration::from_millis(200));
        info = call(Action::DeviceSetup)?;
    }
    Some(match state(&info, &email) {
        Status::SignedOut if sending && info.notice.as_deref() == Some(SENT_NOTICE) => {
            Status::CodeSent
        }
        Status::SignedOut => Status::SignInFailed,
        status => status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const EMAIL: &str = "manager@example.test";
    fn request(operation: Operation) -> Request {
        Request {
            email: EMAIL.into(),
            operation,
        }
    }
    fn setup() -> DeviceSetup {
        DeviceSetup {
            available: true,
            headless: true,
            ..Default::default()
        }
    }
    #[test]
    fn sharing_requires_an_existing_headless_pairing_and_the_expected_togle_account() {
        use togle_session::server_setup::sharing::Request as Access;
        let share = || {
            request(Operation::Share {
                request: Access {
                    scope: "review".into(),
                    recipient: "recipient".into(),
                    change: None,
                },
            })
        };
        let assistant = || {
            request(Operation::Assistant {
                request: togle_session::server_setup::assistant::Request {
                    scope: "review".into(),
                    recipient: "phone".into(),
                    change: None,
                },
            })
        };
        let paired = DeviceSetup {
            email: Some(EMAIL.into()),
            paired: true,
            ..setup()
        };
        for setup in [
            DeviceSetup {
                busy: true,
                ..paired.clone()
            },
            DeviceSetup {
                headless: false,
                ..paired.clone()
            },
            DeviceSetup {
                paired: false,
                membership_saved: true,
                ..paired.clone()
            },
            DeviceSetup {
                email: Some("other@example.test".into()),
                ..paired.clone()
            },
            DeviceSetup {
                manager: Some(Default::default()),
                ..paired.clone()
            },
        ] {
            for input in [share(), assistant()] {
                assert!(
                    dispatch(input, |action| {
                        assert!(matches!(action, Action::DeviceSetup));
                        Some(Reply::DeviceSetup(setup.clone()))
                    })
                    .is_none()
                );
            }
        }
        let mut inspected = false;
        assert!(
            dispatch(share(), |action| match action {
                Action::DeviceSetup => Some(Reply::DeviceSetup(paired.clone())),
                Action::ReviewServerSharing { request } => {
                    inspected = true;
                    assert!(request.change.is_none());
                    Some(Reply::Error("hidden".into()))
                }
                _ => panic!("unexpected action"),
            })
            .is_none()
        );
        assert!(inspected);
        let mut checked = false;
        assert!(
            dispatch(assistant(), |action| match action {
                Action::DeviceSetup => Some(Reply::DeviceSetup(paired.clone())),
                Action::ReviewServerAssistant { request } => {
                    checked = true;
                    assert!(request.change.is_none());
                    Some(Reply::Error("private".into()))
                }
                _ => panic!("unexpected action"),
            })
            .is_none()
        );
        assert!(checked);
    }

    fn join() -> Operation {
        Operation::Join {
            name: "Worker".into(),
            invitation: SecretText("test-invitation".into()),
        }
    }
    #[test]
    fn refuse_a_desktop_wrong_account_busy_host_or_existing_membership() {
        for (info, expected) in [
            (
                DeviceSetup {
                    headless: false,
                    ..setup()
                },
                Status::Unavailable,
            ),
            (
                DeviceSetup {
                    email: Some("another@example.test".into()),
                    ..setup()
                },
                Status::AccountMismatch,
            ),
            (
                DeviceSetup {
                    membership_saved: true,
                    ..setup()
                },
                Status::AlreadyPaired,
            ),
            (
                DeviceSetup {
                    paired: true,
                    ..setup()
                },
                Status::AlreadyPaired,
            ),
            (
                DeviceSetup {
                    busy: true,
                    ..setup()
                },
                Status::Busy,
            ),
        ] {
            for operation in [
                Operation::SendCode,
                Operation::Verify {
                    code: SecretText("123456".into()),
                },
                join(),
            ] {
                assert_eq!(
                    run(request(operation), |action| {
                        assert!(matches!(action, Action::DeviceSetup));
                        Some(info.clone())
                    }),
                    Some(expected)
                );
            }
        }
    }
    /// The server keeps its group of another relay. For the configured one it
    /// is a new server.
    #[test]
    fn a_pairing_through_another_service_does_not_count_here() {
        let info = DeviceSetup {
            elsewhere: Some(togle_session::Elsewhere::Pairing),
            ..setup()
        };
        assert_eq!(state(&info, EMAIL), Status::SignedOut);
        let sent = run(request(Operation::SendCode), |action| {
            let mut info = info.clone();
            if matches!(action, Action::SendDeviceCode { .. }) {
                info.notice = Some(SENT_NOTICE.into());
            }
            Some(info)
        });
        assert_eq!(sent, Some(Status::CodeSent));
        let signed_in = DeviceSetup {
            email: Some(EMAIL.into()),
            ..info
        };
        let joined = run(request(join()), |action| {
            let mut info = signed_in.clone();
            info.busy = matches!(action, Action::JoinDeviceGroup { .. });
            Some(info)
        });
        assert_eq!(joined, Some(Status::WaitingForApproval));
    }
    #[test]
    fn the_correct_identity_can_only_request_a_new_membership_and_must_wait_for_approval() {
        let mut calls = 0;
        let accepted = run(request(join()), |action| {
            calls += 1;
            let mut info = DeviceSetup {
                email: Some(EMAIL.into()),
                ..setup()
            };
            match action {
                Action::DeviceSetup => {}
                Action::JoinDeviceGroup {
                    name,
                    invitation,
                    replace: false,
                } => {
                    assert_eq!(name, "Worker");
                    assert_eq!(invitation.0, "test-invitation");
                    info.busy = true;
                }
                _ => panic!("unexpected step"),
            }
            Some(info)
        });
        assert_eq!(calls, 2);
        assert_eq!(accepted, Some(Status::WaitingForApproval));
        assert!(
            run(request(join()), |action| {
                assert!(matches!(action, Action::DeviceSetup));
                Some(setup())
            })
            .is_none()
        );
    }
}
