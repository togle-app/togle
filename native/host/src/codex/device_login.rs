use super::{AccountBinding, Profiles, UnixStream, connect, write};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};
use togle_session::{
    CODEX_DEVICE_PAGE, DeviceSignIn, DeviceSignInState, FromDevice, Provider, SecretText,
};
use tungstenite::{Error as WireError, Message, WebSocket};

const ATTEMPT: Duration = Duration::from_secs(10 * 60);

pub struct Login {
    profile: String,
    pub owner: String,
    pub membership: u64,
    canceled: Arc<AtomicBool>,
    updates: Receiver<DeviceSignIn>,
    state: DeviceSignIn,
    expires: Instant,
}

impl Profiles {
    /// `may` says whether the device still has its right. It is asked again
    /// right before the account is kept.
    pub fn device_login(
        &mut self,
        profile: String,
        from: FromDevice,
        may: impl Fn() -> bool + Send + 'static,
    ) -> Result<Login> {
        crate::local::profile(Provider::Codex, &profile)?;
        let program = crate::local::executable(Provider::Codex)
            .context("Install Codex on this device first")?;
        let account = crate::local::account(Provider::Codex, &profile)?;
        let (socket, server) = self.server(&program, &account)?;
        let canceled = Arc::new(AtomicBool::new(false));
        let stop = canceled.clone();
        let (send, updates) = sync_channel(4);
        let worker_profile = profile.clone();
        let expires = Instant::now() + ATTEMPT;
        std::thread::Builder::new()
            .name("togle-codex-device-login".into())
            .spawn(move || {
                let state = |state, code| DeviceSignIn {
                    profile: worker_profile.clone(),
                    state,
                    code,
                };
                let result = connect(&socket, &server).and_then(|wire| {
                    let challenge = |code| {
                        let _ = send.try_send(state(DeviceSignInState::Waiting, Some(code)));
                    };
                    login(wire, &account, &stop, &may, expires, challenge)
                });
                #[cfg(test)]
                if let Err(error) = &result
                    && std::env::var_os("TOGLE_NATIVE_TEST_DEVICE_LOGIN").is_some()
                {
                    eprintln!("Anonymous device login diagnostic: {error:#}");
                }
                let done = match result {
                    // It is in the profile. A cancel came too late for it.
                    Ok(Ended::Connected) => DeviceSignInState::Connected,
                    Ok(Ended::Refused) => DeviceSignInState::Canceled,
                    _ if stop.load(Ordering::Acquire) => DeviceSignInState::Canceled,
                    _ if Instant::now() >= expires => DeviceSignInState::Expired,
                    _ => DeviceSignInState::Failed,
                };
                let _ = send.try_send(state(done, None));
            })?;
        let state = DeviceSignIn {
            profile: profile.clone(),
            state: DeviceSignInState::Starting,
            code: None,
        };
        Ok(Login {
            profile,
            owner: from.device,
            membership: from.membership,
            canceled,
            updates,
            state,
            expires,
        })
    }
}

impl Login {
    /// A sign-in that waits for its person, without Codex.
    #[cfg(test)]
    pub fn pretend(from: FromDevice) -> (Self, std::sync::mpsc::SyncSender<DeviceSignIn>) {
        let (send, updates) = sync_channel(4);
        let state = DeviceSignIn {
            profile: "work".into(),
            state: DeviceSignInState::Waiting,
            code: Some(SecretText("MOCK-CODE".into())),
        };
        let login = Self {
            profile: "work".into(),
            owner: from.device,
            membership: from.membership,
            canceled: Arc::default(),
            updates,
            state,
            expires: Instant::now() + ATTEMPT,
        };
        (login, send)
    }

    pub fn active(&mut self) -> bool {
        self.tick();
        self.state.state.is_pending()
    }

    pub fn retained(&self) -> bool {
        Instant::now() < self.expires + Duration::from_secs(30)
    }

    pub fn cancel(&mut self) {
        if self.active() {
            self.canceled.store(true, Ordering::Release);
            self.state.state = DeviceSignInState::Canceling;
            self.state.code = None;
        }
    }

    pub fn status(&mut self) -> DeviceSignIn {
        self.tick();
        DeviceSignIn {
            profile: self.profile.clone(),
            state: self.state.state,
            code: self
                .state
                .code
                .as_ref()
                .map(|code| SecretText(code.0.clone())),
        }
    }

    fn tick(&mut self) {
        loop {
            match self.updates.try_recv() {
                Ok(state) => {
                    if !state.state.is_pending() || !self.canceled.load(Ordering::Acquire) {
                        self.state = state;
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    if self.state.state.is_pending() {
                        self.state.state = DeviceSignInState::Failed;
                        self.state.code = None;
                    }
                    return;
                }
            }
        }
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

/// How a sign-in ended without a problem.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// The account is in the profile.
    Connected,
    /// The device canceled it or has no right any more. The profile has no
    /// account from it.
    Refused,
}

fn login(
    mut wire: WebSocket<UnixStream>,
    owner: &crate::local::Account,
    canceled: &AtomicBool,
    may: &dyn Fn() -> bool,
    expires: Instant,
    challenge: impl FnOnce(SecretText),
) -> Result<Ended> {
    let refused = || canceled.load(Ordering::Acquire) || !may();
    let setup = Instant::now() + Duration::from_secs(15);
    request(
        &mut wire,
        setup,
        1,
        "initialize",
        json!({
            "clientInfo": {"name": "togle_native_auth", "title": "Togle Native Dev", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true}
        }),
    )?;
    write(&mut wire, json!({"method": "initialized"}))?;
    let account = request(
        &mut wire,
        setup,
        2,
        "account/read",
        json!({"refreshToken": true}),
    )?;
    if let Some(binding) = AccountBinding::read(&account)? {
        ensure!(
            binding.can_resume(),
            "This profile uses a different sign-in method"
        );
        if refused() {
            return Ok(Ended::Refused);
        }
        binding.verify_profile(owner)?;
        return Ok(Ended::Connected);
    }
    ensure!(!canceled.load(Ordering::Acquire), "Sign-in canceled");
    let answer = request(
        &mut wire,
        setup,
        3,
        "account/login/start",
        json!({"type": "chatgptDeviceCode"}),
    )?;
    let id = answer["loginId"]
        .as_str()
        .filter(|id| (1..=128).contains(&id.len()))
        .context("Codex did not return a sign-in ID")?;
    let result = (|| {
        challenge(device_code(&answer)?);
        while !canceled.load(Ordering::Acquire) {
            let packet = receive(&mut wire, expires)?;
            let params = &packet["params"];
            if packet["method"] == "account/login/completed" && params["loginId"] == id {
                ensure!(params["success"] == true, "Codex declined the sign-in");
                let fresh = Instant::now() + Duration::from_secs(8);
                let account = request(
                    &mut wire,
                    fresh,
                    4,
                    "account/read",
                    json!({"refreshToken": false}),
                )?;
                let binding = AccountBinding::read(&account)?
                    .filter(AccountBinding::can_resume)
                    .context("Could not verify this Codex sign-in")?;
                if refused() {
                    return Ok(Ended::Refused);
                }
                binding.verify_profile(owner)?;
                return Ok(Ended::Connected);
            }
        }
        Ok(Ended::Refused)
    })();
    if matches!(result, Ok(Ended::Connected)) {
        return result;
    }
    let answer = request(
        &mut wire,
        Instant::now() + Duration::from_secs(3),
        5,
        "account/login/cancel",
        json!({"loginId": id}),
    );
    let stopped = answer.is_ok_and(|answer| answer["status"] == "canceled");
    if !stopped && refused() {
        // Codex had finished it already and keeps the account itself.
        forget_account(&mut wire)?;
    }
    result
}

/// Takes the account of a refused sign-in out of the profile again. It had
/// none before.
fn forget_account(wire: &mut WebSocket<UnixStream>) -> Result<()> {
    let soon = Instant::now() + Duration::from_secs(8);
    let read = json!({"refreshToken": false});
    let account = request(wire, soon, 6, "account/read", read)?;
    if AccountBinding::read(&account)?.is_some() {
        request(wire, soon, 7, "account/logout", Value::Null)?;
    }
    Ok(())
}

fn device_code(answer: &Value) -> Result<SecretText> {
    ensure!(
        answer["type"] == "chatgptDeviceCode" && answer["verificationUrl"] == CODEX_DEVICE_PAGE,
        "Codex returned an unexpected device verification page"
    );
    let code = answer["userCode"]
        .as_str()
        .filter(|code| {
            (6..=24).contains(&code.len())
                && code.split('-').all(|piece| {
                    !piece.is_empty() && piece.bytes().all(|b| b.is_ascii_alphanumeric())
                })
        })
        .context("Codex returned an invalid sign-in code")?;
    Ok(SecretText(code.into()))
}

fn request(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value> {
    write(wire, json!({"id": id, "method": method, "params": params}))?;
    loop {
        let response = receive(wire, deadline)?;
        if response["id"] == id {
            return response
                .get("result")
                .cloned()
                .context("Codex declined the sign-in request");
        }
    }
}

fn receive(wire: &mut WebSocket<UnixStream>, deadline: Instant) -> Result<Value> {
    ensure!(Instant::now() < deadline, "The sign-in has expired");
    match wire.read() {
        Ok(Message::Text(text)) => {
            let packet: Value = serde_json::from_str(&text)?;
            ensure!(
                packet["method"].is_null() || packet["id"].is_null(),
                "Unexpected provider request during sign-in"
            );
            Ok(packet)
        }
        Ok(Message::Close(_)) => bail!("Codex ended the sign-in"),
        Ok(_) => Ok(Value::Null),
        Err(WireError::Io(error))
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
        {
            Ok(Value::Null)
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::net::UnixListener;
    #[cfg(windows)]
    use uds_windows::UnixListener;

    #[test]
    fn only_a_valid_device_code_from_the_fixed_verification_page_is_exposed() {
        let mut answer = json!({"type": "chatgptDeviceCode", "verificationUrl": CODEX_DEVICE_PAGE, "userCode": "TGL-DEV1"});
        assert!(device_code(&answer).is_ok());
        answer["userCode"] = json!("TGL--DEV1");
        assert!(device_code(&answer).is_err());
        answer["userCode"] = json!("TGL-DEV1");
        answer["verificationUrl"] = json!("https://example.test/codex/device");
        assert!(device_code(&answer).is_err());
    }

    #[test]
    #[ignore = "requests and cancels a Codex device code without signing in"]
    fn installed_codex_returns_an_anonymous_device_code() -> Result<()> {
        let root = std::env::var_os("TOGLE_NATIVE_DEV_DATA")
            .context("Use a disposable Native Dev data directory")?;
        let root = std::path::PathBuf::from(root);
        ensure!(
            root.is_absolute()
                && root.join("device-login-fixture").is_file()
                && !root.join("codex").exists(),
            "Use a fresh Native Dev directory with the device-login-fixture marker"
        );
        let profile = crate::local::save(Provider::Codex, None, "Device login fixture")?;
        let home = super::super::profile_home(&profile.id)?;
        let mut profiles = Profiles::default();
        let from = FromDevice {
            device: "fixture-phone".into(),
            membership: 1,
        };
        let mut login = profiles.device_login(profile.id, from, || true)?;
        let deadline = Instant::now() + Duration::from_secs(22);
        let status = loop {
            let status = login.status();
            if status.state != DeviceSignInState::Starting || Instant::now() >= deadline {
                break status;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        ensure!(
            status.state == DeviceSignInState::Waiting && status.code.is_some(),
            "Codex did not return an anonymous device code"
        );
        drop(status);
        login.cancel();
        let deadline = Instant::now() + Duration::from_secs(6);
        while login.active() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        ensure!(
            login.status().state == DeviceSignInState::Canceled,
            "Codex device login did not cancel"
        );
        ensure!(
            !home.join("auth.json").exists(),
            "The disposable profile unexpectedly received credentials"
        );
        profiles.stop_all();
        Ok(())
    }

    /// What a pretended Codex answers, and what it was asked then.
    struct Codex {
        /// "canceled", or "notFound" for a sign-in that is already complete.
        cancel: &'static str,
        completes: bool,
        asked: std::sync::mpsc::Sender<String>,
    }

    impl Codex {
        /// Answers like the real one, until the host closes the connection.
        fn serve(self, listener: &UnixListener) -> Result<()> {
            let (stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(4)))?;
            let mut wire =
                tungstenite::accept(stream).map_err(|error| anyhow::anyhow!("{error}"))?;
            let mut signed_in = false;
            while let Ok(Message::Text(text)) = wire.read() {
                let asked: Value = serde_json::from_str(&text)?;
                let method = asked["method"].as_str().unwrap_or_default().to_owned();
                self.asked.send(method.clone())?;
                let account = signed_in.then(|| json!({"type": "chatgpt"}));
                let result = match method.as_str() {
                    "initialize" => json!({}),
                    "account/read" => json!({"requiresOpenaiAuth": true, "account": account,
                        "userId": "fixture-user",
                        "workspaceRouting": {"chatgptAccountId": "fixture-workspace"}}),
                    "account/login/start" => json!({"type": "chatgptDeviceCode",
                        "verificationUrl": CODEX_DEVICE_PAGE, "userCode": "MOCK-CODE",
                        "loginId": "fixture"}),
                    "account/login/cancel" => json!({"status": self.cancel}),
                    "account/logout" => {
                        ensure!(asked["params"].is_null(), "It takes no parameters");
                        signed_in = false;
                        json!({})
                    }
                    _ => continue,
                };
                write(&mut wire, json!({"id": asked["id"], "result": result}))?;
                if method == "account/login/start" && self.completes {
                    signed_in = true;
                    let done = json!({"loginId": "fixture", "success": true, "error": null});
                    write(
                        &mut wire,
                        json!({"method": "account/login/completed", "params": done}),
                    )?;
                }
            }
            ensure!(!signed_in || self.cancel == "none", "The account stayed");
            Ok(())
        }
    }

    /// Runs one sign-in. Returns its end, what Codex was asked after the code,
    /// and whether the profile knows the account.
    fn signs_in(
        cancel: &'static str,
        completes: bool,
        canceled: &AtomicBool,
        may: &dyn Fn() -> bool,
        challenge: impl FnOnce(SecretText),
    ) -> Result<(Ended, Vec<String>, bool)> {
        let home = tempfile::tempdir()?;
        let socket = home.path().join("device.sock");
        let listener = UnixListener::bind(&socket)?;
        let (asked, heard) = std::sync::mpsc::channel();
        let codex = Codex {
            cancel,
            completes,
            asked,
        };
        let provider = std::thread::spawn(move || codex.serve(&listener));
        let stream = UnixStream::connect(&socket)?;
        let (wire, _) = tungstenite::client("ws://localhost/", stream)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let short = Some(Duration::from_millis(40));
        wire.get_ref().set_read_timeout(short)?;
        let account = crate::local::Account::own(Provider::Codex, home.path());
        let expires = Instant::now() + Duration::from_secs(4);
        let ended = login(wire, &account, canceled, may, expires, challenge)?;
        provider.join().expect("mock Codex server")?;
        let heard = heard.into_iter().skip(4).collect();
        Ok((
            ended,
            heard,
            home.path().join("togle-account.json").exists(),
        ))
    }

    #[test]
    fn a_device_with_access_signs_in() -> Result<()> {
        let asked = std::cell::Cell::new(0);
        let may = || {
            asked.set(asked.get() + 1);
            true
        };
        let canceled = AtomicBool::new(false);
        let (ended, heard, saved) = signs_in("none", true, &canceled, &may, |_| {})?;
        assert_eq!((ended, saved), (Ended::Connected, true));
        assert_eq!(heard, ["account/read"]);
        // It was asked once, right before the account was saved.
        assert_eq!(asked.get(), 1);
        Ok(())
    }

    #[test]
    fn a_device_that_lost_its_right_leaves_no_account_behind() -> Result<()> {
        let canceled = AtomicBool::new(false);
        let (ended, heard, saved) = signs_in("notFound", true, &canceled, &|| false, |_| {})?;
        assert_eq!((ended, saved), (Ended::Refused, false));
        let undone = [
            "account/read",
            "account/login/cancel",
            "account/read",
            "account/logout",
        ];
        assert_eq!(heard, undone);
        Ok(())
    }

    #[test]
    fn a_cancel_that_comes_too_late_takes_the_account_out_again() -> Result<()> {
        // The person confirms the code at the moment that the device goes.
        let canceled = AtomicBool::new(false);
        let gone = |_| canceled.store(true, Ordering::Release);
        let (ended, heard, saved) = signs_in("notFound", true, &canceled, &|| true, gone)?;
        assert_eq!((ended, saved), (Ended::Refused, false));
        assert_eq!(
            heard,
            ["account/login/cancel", "account/read", "account/logout"]
        );

        // Codex stopped it in time. The profile may have another account now.
        let canceled = AtomicBool::new(false);
        let gone = |_| canceled.store(true, Ordering::Release);
        let (ended, heard, _) = signs_in("canceled", false, &canceled, &|| true, gone)?;
        assert_eq!(
            (ended, &heard[..]),
            (Ended::Refused, &["account/login/cancel".to_owned()][..])
        );
        Ok(())
    }

    #[test]
    fn canceled_device_login_sends_one_provider_cancel() -> Result<()> {
        let home = tempfile::tempdir()?;
        let socket = home.path().join("device.sock");
        let listener = UnixListener::bind(&socket)?;
        let provider = std::thread::spawn(move || -> Result<()> {
            let (stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(4)))?;
            let mut wire =
                tungstenite::accept(stream).map_err(|error| anyhow::anyhow!("{error}"))?;
            fn next(wire: &mut WebSocket<UnixStream>) -> Result<Value> {
                Ok(serde_json::from_str(wire.read()?.to_text()?)?)
            }
            assert_eq!(next(&mut wire)?["method"], "initialize");
            write(&mut wire, json!({"id": 1, "result": {}}))?;
            assert_eq!(next(&mut wire)?["method"], "initialized");
            assert_eq!(next(&mut wire)?["method"], "account/read");
            write(
                &mut wire,
                json!({"id": 2, "result": {"requiresOpenaiAuth": true, "account": null}}),
            )?;
            let start = next(&mut wire)?;
            assert_eq!(start["method"], "account/login/start");
            assert_eq!(start["params"], json!({"type": "chatgptDeviceCode"}));
            write(
                &mut wire,
                json!({"id": 3, "result": {
                    "type": "chatgptDeviceCode", "verificationUrl": CODEX_DEVICE_PAGE,
                    "userCode": "MOCK-CODE", "loginId": "fixture"
                }}),
            )?;
            let cancel = next(&mut wire)?;
            assert_eq!(cancel["method"], "account/login/cancel");
            assert_eq!(cancel["params"]["loginId"], "fixture");
            write(
                &mut wire,
                json!({"id": 5, "result": {"status": "canceled"}}),
            )?;
            Ok(())
        });
        let stream = UnixStream::connect(&socket)?;
        let (wire, _) = tungstenite::client("ws://localhost/", stream)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let short = Some(Duration::from_millis(40));
        wire.get_ref().set_read_timeout(short)?;
        let canceled = AtomicBool::new(false);
        let authenticated = login(
            wire,
            &crate::local::Account::own(Provider::Codex, home.path()),
            &canceled,
            &|| true,
            Instant::now() + Duration::from_secs(4),
            |code| {
                assert_eq!(code.0, "MOCK-CODE");
                canceled.store(true, Ordering::Release);
            },
        )?;
        assert_eq!(authenticated, Ended::Refused);
        assert!(!home.path().join("togle-account.json").exists());
        provider.join().expect("mock Codex server")?;
        Ok(())
    }
}
