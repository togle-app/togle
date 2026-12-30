//! A Windows Dev window can be newer than the host that owns active
//! terminals. Supplement the older host's local reads until it switches.
//! The original host keeps ownership of all terminal input.
use crate::{
    cli::{self, found},
    dev_home, local, server,
};
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use togle_session::{Action, Reply};

fn waiting(endpoint: &Path, running: &str, requested: &str) -> bool {
    let Some((name, target)) = requested.split_once('/') else {
        return false;
    };
    !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && endpoint == Path::new(name)
        && !target.is_empty()
        && running != target
}

pub(super) fn root(endpoint: &Path, info: &Reply) -> Option<PathBuf> {
    let Reply::HostInfo {
        revision,
        staged: false,
        ..
    } = info
    else {
        return None;
    };
    let requested = std::env::var("TOGLE_NATIVE_PENDING_DESKTOP").ok()?;
    if !local::accounts::enabled() || !waiting(endpoint, revision, &requested) {
        return None;
    }
    dev_home().ok()
}

pub(super) fn display(
    root: &Path,
    session: Option<u64>,
    mut reply: Reply,
    legacy_questions: bool,
) -> Reply {
    match &mut reply {
        Reply::Sessions(rows) => {
            found::refresh_external(root, rows);
            if legacy_questions {
                cli::pending_questions::status(root, rows);
            }
        }
        Reply::Chat(chat) if legacy_questions && let Some(id) = session => {
            cli::pending_questions::show(root, id, chat);
        }
        Reply::LocalSetup(setup) => {
            // Start the first scan while the window is being built.
            found::first_look(root, Duration::ZERO);
            for profile in setup.profiles.iter_mut().chain(&mut setup.hidden) {
                if let Ok(local) = local::profile_in(root, profile.provider, &profile.id) {
                    profile.name = local.name;
                }
            }
        }
        _ => {}
    }
    reply
}

/// Only a local card issued by this running window can take this path.
/// Let the original host deliver it through its regular, non-interrupting
/// chat action. Never acquire a terminal lease or inject keystrokes.
pub(super) fn answer(
    client: &mut crate::Client,
    session: u64,
    request: u64,
    answers: &[(String, String)],
) -> std::io::Result<Reply> {
    let Reply::Sessions(rows) = client.exchange(Action::List)? else {
        return Ok(Reply::Error("Could not verify the running session.".into()));
    };
    let Reply::Chat(chat) = client.exchange(Action::CodexChat { session })? else {
        return Ok(Reply::Error(
            "Could not verify the current question.".into(),
        ));
    };
    let Some(root) = client.pending_desktop.clone() else {
        return Ok(Reply::Error(
            "Reopen this conversation after the update.".into(),
        ));
    };
    let text = match cli::pending_questions::answer(&root, session, request, answers, &rows, &chat)
    {
        Ok(text) => text,
        Err(error) => return Ok(Reply::Error(error.to_string())),
    };
    let reply = client.exchange(Action::CodexSend {
        session,
        text,
        quote: None,
        draft_version: None,
    })?;
    if matches!(reply, Reply::Error(_)) {
        cli::pending_questions::refused(&root, session, request);
    }
    client.check_version_error(reply)
}

/// Writes, agent controls, native sessions and all requests from paired
/// devices continue to go to their owner. Only these four local reads use
/// the finder. A console helper is a new process with its own first scan.
pub(super) fn read(root: &Path, action: &Action) -> Option<Result<Reply>> {
    let id = match action {
        Action::CodexChat { session }
        | Action::EarlierChat { session, .. }
        | Action::ChatPicture { session, .. }
        | Action::LocalConsole { session } => *session,
        _ => return None,
    };
    if !found::outside(root, id) {
        return None;
    }
    found::first_look(root, Duration::from_millis(1500));
    match action {
        Action::LocalConsole { .. } => Some(
            found::console_for_input(root, id, false)
                .map(|(pid, created)| Reply::LocalConsole { pid, created })
                .context("No single live terminal could be verified for this session."),
        ),
        Action::ChatPicture {
            message,
            image,
            large,
            ..
        } => Some(server::external_picture(root, id, message, *image, *large)),
        Action::CodexChat { .. } => {
            found::settle(root, id, Duration::from_millis(250));
            Some(cli::saved_chat(root, id).map(Reply::Chat))
        }
        Action::EarlierChat { before, .. } => {
            found::settle(root, id, Duration::from_secs(20));
            if let Some(part) = cli::older_saved(root, id, before) {
                part.load();
            }
            Some(cli::earlier_saved_chat(root, id, before).map(Reply::EarlierChat))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_to_the_one_waiting_desktop_until_the_new_host_is_live() {
        let pc = Path::new("togle-dev-user");
        let pending = "togle-dev-user/next";
        assert!(waiting(pc, "previous", pending));
        assert!(!waiting(pc, "next", pending));
        assert!(!waiting(Path::new("another-user"), "previous", pending));
        assert!(!waiting(pc, "previous", "togle-dev-user/"));
        assert!(!waiting(pc, "previous", ""));
    }

    #[test]
    fn leaves_task_mutations_and_host_terminals_with_the_running_host() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for action in [
            Action::CodexChat { session: 1 },
            Action::LocalConsole { session: 1 },
            Action::Tasks,
            Action::LinkTaskSession {
                task: 1,
                version: 1,
                links_version: None,
                session: found::BASE + 1,
                linked: true,
            },
            Action::ResumeCodex {
                session: found::BASE + 1,
            },
            Action::Shutdown,
        ] {
            assert!(read(root, &action).is_none());
        }
    }
}
