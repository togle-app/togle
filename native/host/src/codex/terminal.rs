//! A pre-terminal checkpoint has a ChatGPT account binding. Read that
//! identity once through the existing sign-in service. This connection
//! never opens a thread and never receives a prompt, folder or transcript.
use super::{AccountBinding, Profiles, Server, UnixStream, connect, saved::Checkpoint, write};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tungstenite::{Error as WireError, Message, WebSocket};

pub(crate) struct Verification {
    socket: PathBuf,
    server: Arc<Mutex<Server>>,
    record: Checkpoint,
}

pub(crate) struct Verified {
    record: Checkpoint,
    account: AccountBinding,
}

impl Profiles {
    pub(crate) fn check_saved_owner(
        &mut self,
        id: u64,
        program: &Path,
        account: &crate::local::Account,
        profile: &str,
    ) -> Result<Verification> {
        let record = Checkpoint::read(id)?;
        ensure!(
            record.resume_available()
                && record.session.codex_profile.as_deref() == Some(profile)
                && record.thread.as_deref().is_some_and(super::valid_thread_id),
            "Choose a saved conversation with a verified Codex account"
        );
        let (socket, server) = self.server(program, account)?;
        Ok(Verification {
            socket,
            server,
            record,
        })
    }

    pub(crate) fn finish_owner_check(&mut self, home: &Path) {
        // Keep a service in use by an independent login, assistant or schedule.
        if self
            .servers
            .get(home)
            .is_some_and(|server| Arc::strong_count(server) == 1)
        {
            self.close_server(home);
        }
    }
}

impl Verification {
    pub(crate) fn verify(self) -> Result<Verified> {
        let mut wire = connect(&self.socket, &self.server)?;
        let account = identity(&mut wire)?;
        verify(self.record, account)
    }
}

fn verify(record: Checkpoint, account: AccountBinding) -> Result<Verified> {
    ensure!(
        account.can_resume()
            && match &record.account {
                Some(expected) => expected == &account,
                None => record
                    .legacy
                    .as_ref()
                    .is_some_and(|legacy| legacy.matches_account(&account)),
            },
        "The original Codex account and workspace are required to resume this session"
    );
    Ok(Verified { record, account })
}

fn identity(wire: &mut WebSocket<UnixStream>) -> Result<AccountBinding> {
    let deadline = Instant::now() + Duration::from_secs(10);
    write(
        wire,
        json!({
            "id":1, "method":"initialize", "params":{
                "clientInfo":{"name":"togle_native_dev","title":"Togle Native Dev","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }
        }),
    )?;
    response(wire, 1, deadline)?;
    write(wire, json!({"method":"initialized"}))?;
    write(
        wire,
        json!({"id":2, "method":"account/read", "params":{"refreshToken":false}}),
    )?;
    AccountBinding::read(&response(wire, 2, deadline)?)?
        .filter(AccountBinding::can_resume)
        .context("Sign in to the original Codex account before continuing")
}

fn response(wire: &mut WebSocket<UnixStream>, id: u64, deadline: Instant) -> Result<Value> {
    while Instant::now() < deadline {
        let packet: Value = match wire.read() {
            Ok(Message::Text(text)) => serde_json::from_str(&text)?,
            Ok(Message::Close(_)) => bail!("Codex closed the account check"),
            Ok(_) => continue,
            Err(WireError::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        ensure!(
            packet["method"] != "account/updated"
                && (packet["method"].is_null() || packet["id"].is_null()),
            "The Codex account changed during verification"
        );
        if packet["id"] == id {
            return packet
                .get("result")
                .cloned()
                .context("Codex declined the account check");
        }
    }
    bail!("Codex did not finish checking the signed-in account")
}

impl Verified {
    pub(crate) fn into_terminal(
        self,
        root: &Path,
        account: &crate::local::Account,
    ) -> Result<(Checkpoint, Option<(PathBuf, u64)>)> {
        let home = account.home.as_path();
        let record = self.record;
        let id = record
            .session
            .codex_profile
            .as_deref()
            .context("Missing Codex profile")?;
        ensure!(
            super::profile_home(id)? == home,
            "The Codex profile changed"
        );
        self.account.verify_profile(account)?;
        let installed = if let Some(legacy) = &record.legacy {
            let thread = record.thread.as_deref().context("Missing Codex thread")?;
            let copied = legacy.rollout(root, &record.session, thread)?;
            let file = super::legacy::install_rollout(
                home,
                &copied,
                thread,
                &record.session.folder,
                // The person's own folder has the original already.
                record.account.is_some() || account.found(),
            )?;
            let size = copied.metadata()?.len();
            if record.account.is_some() {
                use sha2::{Digest, Sha256};
                use std::io::{self, Read};
                let mut original = Sha256::new();
                let mut installed = Sha256::new();
                ensure!(
                    size <= 64 * 1024 * 1024
                        && io::copy(&mut std::fs::File::open(&copied)?.take(size), &mut original)?
                            == size
                        && io::copy(&mut std::fs::File::open(&file)?.take(size), &mut installed)?
                            == size
                        && original.finalize() == installed.finalize(),
                    "The original Codex conversation changed"
                );
            }
            Some((file, size))
        } else {
            None
        };
        Ok((record, installed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::protocol::Role;

    #[test]
    fn account_check_never_opens_a_thread() -> Result<()> {
        let (client, peer) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_secs(4)))?;
        peer.set_read_timeout(Some(Duration::from_secs(4)))?;
        let mut client = WebSocket::from_raw_socket(client, Role::Client, None);
        let server = std::thread::spawn(move || {
            let mut peer = WebSocket::from_raw_socket(peer, Role::Server, None);
            for (method, result) in [
                ("initialize", Some(json!({}))),
                ("initialized", None),
                (
                    "account/read",
                    Some(json!({
                        "account":{"type":"chatgpt"}, "requiresOpenaiAuth":true,
                        "userId":"fixture-user","workspaceRouting":{"chatgptAccountId":"fixture-workspace"}
                    })),
                ),
            ] {
                let packet: Value =
                    serde_json::from_str(&peer.read().unwrap().into_text().unwrap()).unwrap();
                assert_eq!(packet["method"], method);
                if method == "account/read" {
                    assert_eq!(packet["params"], json!({"refreshToken":false}));
                }
                if let Some(result) = result {
                    write(&mut peer, json!({"id":packet["id"],"result":result})).unwrap();
                }
            }
            assert!(matches!(peer.read(), Err(_) | Ok(Message::Close(_))));
        });
        let account = identity(&mut client)?;
        drop(client);
        server.join().unwrap();
        assert_eq!(account.user.as_deref(), Some("fixture-user"));
        Ok(())
    }

    #[test]
    fn require_the_original_user_and_workspace_before_installing_a_copy() {
        for (user, workspace, tag, allowed) in [
            (
                "fixture-user",
                "fixture-workspace",
                "9284280ea0ccae98885dec3b5523def5",
                true,
            ),
            (
                "fixture-user",
                "fixture-workspace",
                "07e4c54a8bcb2f9d05bf90c2e71c56b5",
                true,
            ),
            (
                "fixture-user",
                "personal",
                "9284280ea0ccae98885dec3b5523def5",
                false,
            ),
            (
                "other-user",
                "fixture-workspace",
                "9284280ea0ccae98885dec3b5523def5",
                false,
            ),
            (
                "fixture-user",
                "fixture-workspace",
                "61f88192c4a1b5d1ed0980c15d51702e",
                false,
            ),
        ] {
            let session = serde_json::from_value(json!({
                "id": 42, "pid": 0, "folder":"project", "ended":true,
                "codex_profile":"codex"
            }))
            .unwrap();
            let mut record = Checkpoint::new(session, PathBuf::from("codex"));
            record.legacy =
                Some(serde_json::from_value(json!({"filename":"copy.jsonl","tag":tag})).unwrap());
            let account = AccountBinding {
                kind: "chatgpt".into(),
                user: Some(user.into()),
                workspace: Some(workspace.into()),
            };
            assert_eq!(verify(record, account).is_ok(), allowed);
        }
    }
}
