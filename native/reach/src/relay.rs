use crate::{DeviceKeys, DeviceKind, EncryptedBox, Identity, Invitation};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use polling::{Event, Events, Poller};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, http::Uri, stream::MaybeTlsStream,
};
use zeroize::Zeroizing;

const MAX_FRAME: usize = 256 * 1024;
pub(crate) const TIMEOUT: Duration = Duration::from_secs(10);
const ROSTER_PURPOSE: &str = "togle-courier-roster-pass-v1";
const ADMISSION_PURPOSE: &str = "togle-courier-device-admission-v1";
const INVITE_PURPOSE: &str = "togle-courier-invitation-proof-v1";
const ROOM_BYTES: usize = 16 * 1024;
/// The relay takes 40 messages in a second from one device and drops the
/// others. On the way they can come closer together than they left.
const SECOND: Duration = Duration::from_secs(1);
pub const MESSAGES: usize = 34;
/// Messages whose arrival the relay has not confirmed yet.
const POSTED: usize = 256;
/// Where the members of a group ask for a connection.
const MEMBERS: &str = "/v1/admission";
const INVITATIONS: &str = "/v1/invitations/admission";
const MEMBERSHIP: &str = "The relay membership changed";
type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

pub struct MemberPass {
    owner: DeviceKeys,
    account: String,
    pass: Zeroizing<String>,
    claim: Claim,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Claim {
    #[serde(flatten)]
    keys: DeviceKeys,
    kind: DeviceKind,
    account: String,
    owner: String,
    issued_at: u64,
    expires_at: u64,
}

impl MemberPass {
    pub(crate) fn issue(manager: &Identity, account: &str, pass: &crate::Pass) -> Result<String> {
        ensure!(
            valid_identifier(account, 1, 64),
            "Invalid Togle account identifier"
        );
        let claim = Claim {
            keys: pass.keys.clone(),
            kind: pass.role,
            account: account.into(),
            owner: manager.public_keys().device,
            issued_at: pass.issued_at,
            expires_at: pass.expires_at,
        };
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claim)?);
        let signature = manager.sign_text(&format!("{ROSTER_PURPOSE}\n{payload}"));
        Ok(format!("{payload}.{signature}"))
    }
    pub fn account_id(&self) -> &str {
        &self.account
    }

    pub(crate) fn kind(&self) -> DeviceKind {
        self.claim.kind
    }

    pub(crate) fn credentials(&self) -> (&str, &str) {
        (&self.account, &self.pass)
    }

    pub(crate) fn matches_membership(&self, pass: &crate::Pass) -> bool {
        self.claim.matches(pass)
    }

    /// Verify the pass received through the paired roster using the already pinned owner.
    pub fn verify(
        owner: DeviceKeys,
        account: String,
        pass: String,
        identity: &Identity,
        kind: DeviceKind,
        now: u64,
    ) -> Result<Self> {
        let pass = Zeroizing::new(pass);
        ensure!(
            valid_identifier(&account, 1, 64),
            "Invalid Togle account identifier"
        );
        let claim = Self::claim(&owner, &account, &pass, now)?;
        ensure!(
            claim.keys == identity.public_keys() && claim.kind == kind,
            "The relay pass does not match this device or has expired"
        );
        Ok(Self {
            owner,
            account,
            pass,
            claim,
        })
    }

    /// A pass for another member, as its managing computer issued it.
    pub(crate) fn covers(
        owner: &DeviceKeys,
        account: &str,
        pass: &str,
        member: &crate::Pass,
        now: u64,
    ) -> bool {
        Self::claim(owner, account, pass, now).is_ok_and(|claim| claim.matches(member))
    }

    fn claim(owner: &DeviceKeys, account: &str, pass: &str, now: u64) -> Result<Claim> {
        let (payload, signature) = signed_parts(pass, 2048)?;
        owner.verify_text(&format!("{ROSTER_PURPOSE}\n{payload}"), signature)?;
        let claim: Claim = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?;
        ensure!(
            claim.owner == owner.device
                && claim.account == account
                && claim.issued_at <= now.saturating_add(60_000)
                && claim.expires_at > now
                && (1..=7 * 86_400_000).contains(&claim.expires_at.saturating_sub(claim.issued_at)),
            "The relay pass does not match this device or has expired"
        );
        Ok(claim)
    }
}

impl Claim {
    fn matches(&self, pass: &crate::Pass) -> bool {
        self.keys == pass.keys
            && self.kind == pass.role
            && self.issued_at == pass.issued_at
            && self.expires_at == pass.expires_at
    }
}

pub struct RelayEndpoint {
    origin: String,
    host: String,
    local: bool,
}

/// A reason to show after a refused account request. It cannot establish
/// membership, replace a saved pairing or authorize a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountRefused {
    NeedsPro,
    Paused,
    PassExpired,
    GroupChanged,
    Denied,
}

impl AccountRefused {
    /// Only the issuer's fixed codes select an action. Older relays and
    /// malformed replies get the same neutral explanation as access_denied.
    fn read(body: impl Read, member: bool) -> Self {
        #[derive(Deserialize)]
        struct Reply {
            code: String,
        }
        let reason: Option<Reply> = serde_json::from_reader(body.take(16 * 1024)).ok();
        match reason.as_ref().map(|r| r.code.as_str()) {
            Some("pro_required") => Self::NeedsPro,
            Some("access_paused") => Self::Paused,
            Some("device_pass_expired") if member => Self::PassExpired,
            Some("group_recovered") if member => Self::GroupChanged,
            _ => Self::Denied,
        }
    }
}

impl std::fmt::Display for AccountRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NeedsPro => "Check Account & plan on your computer. Remote access needs Pro, an active trial or an invitation.",
            Self::Paused => "Remote access is paused. Check Account & plan on your computer.",
            Self::PassExpired => "This device’s access expired. Check its date and time. If they’re right, remove this device on the managing computer, choose Add device there, then pair it again here.",
            Self::GroupChanged => "Another computer manages this device group now. Choose Add device there, then pair this device again here.",
            Self::Denied => "Remote access is unavailable. Check your account and device setup.",
        })
    }
}

impl std::error::Error for AccountRefused {}

/// Invitation refusals can explain how to retry. Never display arbitrary
/// relay text or interpret it as a change to an existing membership.
fn invitation_problem(status: u16, body: impl Read) -> &'static str {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
    }
    let reason: Option<Refusal> = serde_json::from_reader(body.take(4096)).ok();
    match (status, reason.as_ref().map(|r| r.error.as_str())) {
        (401, Some("The new device could not prove it holds its key.")) => {
            "Togle couldn’t verify this device. Check its date and time, then try a new invitation."
        }
        (401, _) => {
            "This invitation expired or is invalid. On the managing computer, choose Add device and copy a fresh invitation."
        }
        (403, Some("That device group is unavailable.")) => {
            "This device group is unavailable. Reconnect the managing computer and create a new invitation there."
        }
        (403, _) => {
            "Check that both devices use the same Togle account and that the managing computer is online."
        }
        (409, _) => "This device already belongs to another group.",
        (429, _) => "Too many pairing attempts. Wait a few minutes before trying again.",
        (500..=599, _) => "The pairing service is unavailable. Try again shortly.",
        _ => "Togle couldn’t join this group. Check your connection and try a new invitation.",
    }
}

pub enum RelayAuthorization<'a> {
    Account(&'a str),
    Server { registration: Option<&'a str> },
}

impl RelayEndpoint {
    /// A relay that a test runs.
    #[cfg(test)]
    pub(crate) fn on_this_computer(origin: &str) -> Self {
        Self {
            origin: origin.into(),
            host: origin.trim_start_matches("http://").into(),
            local: true,
        }
    }

    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }
    pub(crate) fn create_group(
        &self,
        manager: &Identity,
        account: &str,
        access: &str,
        recovery: &str,
        at: u64,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Setup<'a> {
            account: &'a str,
            owner: DeviceKeys,
            recovery: &'a str,
            at: u64,
        }
        #[derive(Serialize)]
        struct SignedSetup<'a> {
            #[serde(flatten)]
            setup: &'a Setup<'a>,
            signature: String,
        }
        #[derive(Serialize)]
        struct SetupProof<'a> {
            origin: &'a str,
            #[serde(flatten)]
            setup: &'a Setup<'a>,
        }
        ensure!(
            valid_identifier(account, 1, 64) && valid_access(access),
            "Sign in to the managing Togle account"
        );
        let setup = Setup {
            account,
            owner: manager.public_keys(),
            recovery,
            at,
        };
        let proof = serde_json::to_string(&SetupProof {
            origin: &self.origin,
            setup: &setup,
        })?;
        let message = format!("togle-courier-group-setup-v1\n{proof}");
        self.confirm_group("/v1/groups", &setup.owner.device, access,
            &SignedSetup { setup: &setup, signature: manager.sign_text(&message) },
            "Could not create a device group. If you already have one, use an invitation from its managing computer.")
    }

    pub(crate) fn recover_group(
        &self,
        manager: &Identity,
        access: &str,
        mut proof: crate::roster::RecoveryProof,
        old_key: &ed25519_dalek::SigningKey,
    ) -> Result<crate::roster::RecoveryProof> {
        use ed25519_dalek::Signer;
        #[derive(Serialize)]
        struct SignedRecovery<'a> {
            #[serde(flatten)]
            proof: &'a crate::roster::RecoveryProof,
            signature: String,
        }
        ensure!(
            valid_identifier(&proof.account, 1, 64) && valid_access(access),
            "Sign in to the Togle account used by the previous managing computer"
        );
        proof.origin = self.origin.clone();
        let message = proof.message()?;
        proof.recovery_proof = URL_SAFE_NO_PAD.encode(old_key.sign(message.as_bytes()).to_bytes());
        self.confirm_group("/v1/groups/recover", &proof.owner.device, access,
            &SignedRecovery { proof: &proof, signature: manager.sign_text(&message) },
            "Could not recover the group. Check the recovery key and Togle account before retrying.")?;
        Ok(proof)
    }

    fn confirm_group(
        &self,
        path: &str,
        owner: &str,
        access: &str,
        body: &impl Serialize,
        failure: &str,
    ) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Confirmation {
            owner: String,
            recovery_configured: bool,
        }
        let mut response = crate::tls::agent(TIMEOUT)
            .post(format!("{}{path}", self.origin))
            .header("Authorization", format!("Bearer {access}"))
            .config()
            .http_status_as_error(false)
            .build()
            .send_json(body)
            .map_err(|_| anyhow!("{failure}"))?;
        if response.status().as_u16() == 403 && path == "/v1/groups" {
            return Err(AccountRefused::read(response.body_mut().as_reader(), false).into());
        }
        ensure!(response.status().is_success(), "{failure}");
        let saved: Confirmation =
            serde_json::from_reader(response.body_mut().as_reader().take(16 * 1024))
                .context("The relay returned an invalid device group")?;
        ensure!(
            saved.owner == owner && saved.recovery_configured,
            "The relay did not confirm this device group"
        );
        Ok(())
    }
    /// Accept only Togle's configured relay names and exact protocol path.
    pub fn parse(url: &str) -> Result<Self> {
        if cfg!(feature = "local-dev") && url == "ws://127.0.0.1:18787/v1" {
            return Ok(Self {
                origin: "http://127.0.0.1:18787".into(),
                host: "127.0.0.1:18787".into(),
                local: true,
            });
        }
        let uri: Uri = url.parse().context("Invalid relay address")?;
        let authority = uri
            .authority()
            .context("The relay address needs a hostname")?;
        let host = authority.host();
        ensure!(
            uri.scheme_str() == Some("wss")
                && authority.as_str() == host
                && uri.path_and_query().map(|part| part.as_str()) == Some("/v1")
                && (host == "togle-courier.togle.workers.dev" || host.ends_with(".togle.app"))
                && host
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b)),
            "Choose a Togle HTTPS relay endpoint"
        );
        Ok(Self {
            origin: format!("https://{host}"),
            host: host.into(),
            local: false,
        })
    }

    pub fn connect_member(
        &self,
        identity: &Identity,
        pass: &MemberPass,
        authorization: RelayAuthorization<'_>,
    ) -> Result<Courier> {
        let at = now()?;
        ensure!(
            pass.claim.keys == identity.public_keys() && pass.claim.expires_at > at,
            "This device needs a current relay pass"
        );
        let admission = match authorization {
            RelayAuthorization::Account(token) => {
                ensure!(
                    pass.claim.kind != DeviceKind::Server && valid_access(token),
                    "Sign in to this device's Togle account"
                );
                let body = serde_json::json!({"owner": pass.owner, "pass": pass.pass.as_str()});
                self.admit(MEMBERS, &body, Some(token))?
            }
            RelayAuthorization::Server { registration } => {
                ensure!(
                    pass.claim.kind == DeviceKind::Server,
                    "Only a server uses server registration"
                );
                if let Some(registration) = registration {
                    signed_parts(registration, 512)?;
                }
                let body = admission_request(self, identity, pass, registration, at)?;
                self.admit(MEMBERS, &body, None)?
            }
        };
        let mut socket = self.open_socket("/v1", &admission.token)?;
        prove_member(&mut socket, identity, &pass.owner.device)?;
        let registration = admission
            .server_registration
            .filter(|value| {
                pass.claim.kind == DeviceKind::Server && signed_parts(value, 512).is_ok()
            })
            .map(Zeroizing::new);
        Courier::new(socket, pass.claim.keys.device.clone(), registration)
    }

    pub fn enter_invitation(
        &self,
        identity: &Identity,
        invitation: &Invitation,
        kind: DeviceKind,
        account_access: &str,
    ) -> Result<InvitationRoom> {
        ensure!(
            valid_access(account_access),
            "Sign in to the Togle account that invited this device"
        );
        #[derive(Serialize)]
        struct Guest {
            #[serde(flatten)]
            keys: DeviceKeys,
            kind: DeviceKind,
        }
        #[derive(Serialize)]
        struct Fields<'a> {
            origin: &'a str,
            invitation: &'a str,
            guest: &'a Guest,
            at: u64,
        }
        let at = now()?;
        let guest = Guest {
            keys: identity.public_keys(),
            kind,
        };
        let room = invitation.room_token();
        let text = serde_json::to_string(&Fields {
            origin: &self.origin,
            invitation: room,
            guest: &guest,
            at,
        })?;
        let body = serde_json::json!({
            "invitation": room, "guest": guest, "at": at,
            "signature": identity.sign_text(&format!("{INVITE_PURPOSE}\n{text}")),
        });
        let admission = self.admit(INVITATIONS, &body, Some(account_access))?;
        let mut socket = self.open_socket("/v1/pair", &admission.token)?;
        let deadline = Instant::now() + TIMEOUT;
        ensure!(
            matches!(
                prove(&mut socket, identity, deadline)?,
                Frame::Welcome { member: false, .. }
            ),
            "The relay did not admit an invitation guest"
        );
        socket.send(Message::text(serde_json::to_string(&serde_json::json!({
            "t": "invite-join", "id": "join", "room": room,
        }))?))?;
        let Frame::Ok {
            id,
            room: Some(accepted),
            session: Some(session),
            expires_at: Some(expires),
            ..
        } = frame_from(&mut socket, Instant::now() + TIMEOUT)?
        else {
            bail!("This invitation is unavailable");
        };
        let remaining = expires.saturating_sub(now()?);
        ensure!(
            id == "join"
                && accepted == room
                && (1..=600_000).contains(&remaining)
                && valid_identifier(&session, 22, 86),
            "This invitation expired or changed"
        );
        let session = URL_SAFE_NO_PAD.decode(session)?;
        ensure!(
            (16..=64).contains(&session.len()),
            "Invalid invitation session"
        );
        Ok(InvitationRoom {
            socket,
            room: Zeroizing::new(room.into()),
            session,
            deadline: Instant::now() + Duration::from_millis(remaining),
        })
    }

    fn admit(&self, path: &str, body: &impl Serialize, bearer: Option<&str>) -> Result<Admission> {
        let agent = crate::tls::agent(TIMEOUT);
        let request = agent.post(format!("{}{path}", self.origin));
        let request = if let Some(bearer) = bearer {
            request.header("Authorization", format!("Bearer {bearer}"))
        } else {
            request
        };
        let mut response = request
            .config()
            .http_status_as_error(false)
            .build()
            .send_json(body)
            .map_err(|_| if path == INVITATIONS {
                anyhow!("Togle couldn’t reach the pairing service. Check your connection and try again.")
            } else {
                anyhow!("The relay did not admit this device")
            })?;
        if path == INVITATIONS && !response.status().is_success() {
            bail!(invitation_problem(
                response.status().as_u16(),
                response.body_mut().as_reader()
            ));
        }
        if response.status().as_u16() == 403 && path == MEMBERS && bearer.is_some() {
            // A code or recoveryGrant alone is never proof. Leave the saved
            // group alone and use the existing verified invitation flow.
            return Err(AccountRefused::read(response.body_mut().as_reader(), true).into());
        }
        ensure!(
            response.status().is_success(),
            "The relay did not admit this device"
        );
        let admission: Admission =
            serde_json::from_reader(response.body_mut().as_reader().take(16 * 1024))
                .context("The relay returned an invalid admission")?;
        signed_parts(&admission.token, 4089)?;
        ensure!(admission.expires_at > now()?, "The relay admission expired");
        Ok(admission)
    }

    fn open_socket(&self, path: &str, token: &str) -> Result<Socket> {
        let scheme = if self.local { "ws" } else { "wss" };
        let mut request =
            format!("{scheme}://{}{path}?handshake=early", self.host).into_client_request()?;
        let mut auth: tungstenite::http::HeaderValue = format!("Bearer {token}").parse()?;
        auth.set_sensitive(true);
        request
            .headers_mut()
            .insert(tungstenite::http::header::AUTHORIZATION, auth);
        let address = if self.local {
            self.host.to_socket_addrs()?.next()
        } else {
            (self.host.as_str(), 443).to_socket_addrs()?.next()
        }
        .context("The relay hostname did not resolve")?;
        let stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        // A key must not wait until the one before it arrived.
        stream.set_nodelay(true)?;
        #[cfg(target_os = "android")]
        let connector = Some(crate::tls::socket()?);
        #[cfg(not(target_os = "android"))]
        let connector = None;
        let (socket, _) =
            tungstenite::client_tls_with_config(request, stream, Some(config()), connector)
                .map_err(|_| anyhow!("Could not open the relay connection"))?;
        Ok(socket)
    }
}

pub struct InvitationRoom {
    socket: Socket,
    room: Zeroizing<String>,
    session: Vec<u8>,
    deadline: Instant,
}

impl InvitationRoom {
    pub fn session(&self) -> &[u8] {
        &self.session
    }

    pub fn say(&mut self, data: &str) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline && data.len() <= ROOM_BYTES,
            "The invitation expired or the message is too large"
        );
        self.socket
            .send(Message::text(serde_json::to_string(&serde_json::json!({
                "t": "room-say", "room": self.room.as_str(), "data": data,
            }))?))?;
        Ok(())
    }

    pub fn receive(&mut self) -> Result<String> {
        self.wait_for_message(|| false)
    }

    /// Wait for approval without tying up the phone until the invitation expires.
    pub fn receive_interruptible(&mut self, cancelled: impl Fn() -> bool) -> Result<String> {
        socket_read_timeout(&self.socket, Duration::from_millis(250))?;
        self.wait_for_message(cancelled)
    }

    fn wait_for_message(&mut self, cancelled: impl Fn() -> bool) -> Result<String> {
        loop {
            ensure!(!cancelled(), "Pairing canceled");
            match read_frame(&mut self.socket, self.deadline, &cancelled) {
                Ok(Frame::RoomSay { room, data }) if room == self.room.as_str() && data.len() <= ROOM_BYTES => return Ok(data),
                Err(error) if error.downcast_ref::<tungstenite::Error>().is_some_and(|error| matches!(
                    error, tungstenite::Error::Io(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                )) && Instant::now() < self.deadline => {},
                _ => bail!("The invitation closed. Ask for a new one."),
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AdmissionRequest<'a> {
    owner: &'a DeviceKeys,
    pass: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_registration: Option<&'a str>,
    device_proof: DeviceProof<'a>,
}

#[derive(Serialize)]
struct DeviceProof<'a> {
    account: &'a str,
    at: u64,
    signature: String,
}

#[derive(Serialize)]
struct AdmissionContext<'a> {
    origin: &'a str,
    pass: &'a str,
    at: u64,
}

fn admission_request<'a>(
    endpoint: &RelayEndpoint,
    identity: &Identity,
    pass: &'a MemberPass,
    server_registration: Option<&'a str>,
    at: u64,
) -> Result<AdmissionRequest<'a>> {
    let context = serde_json::to_string(&AdmissionContext {
        origin: &endpoint.origin,
        pass: &pass.pass,
        at,
    })?;
    Ok(AdmissionRequest {
        owner: &pass.owner,
        pass: &pass.pass,
        server_registration,
        device_proof: DeviceProof {
            account: &pass.account,
            at,
            signature: identity.sign_text(&format!("{ADMISSION_PURPOSE}\n{context}")),
        },
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Admission {
    token: String,
    expires_at: u64,
    server_registration: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePresence {
    pub device: String,
    pub kind: DeviceKind,
    pub online: bool,
    pub added_at: u64,
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
enum Frame {
    Challenge {
        nonce: String,
    },
    Welcome {
        member: bool,
        owner: Option<String>,
        connection: Option<String>,
    },
    Ok {
        id: String,
        devices: Option<Vec<DevicePresence>>,
        room: Option<String>,
        session: Option<String>,
        #[serde(rename = "expiresAt")]
        expires_at: Option<u64>,
    },
    RoomSay {
        room: String,
        data: String,
    },
    RoomPeer {
        room: String,
    },
    RoomClosed {
        room: String,
    },
    Box {
        #[serde(rename = "box")]
        packet: EncryptedBox,
    },
    Refused {},
    Forgotten {},
    Error {
        id: Option<String>,
    },
    #[serde(other)]
    Other,
}

/// Ends the wait of a connection from another thread.
#[derive(Clone)]
pub struct Waker(Arc<Poller>);

impl Waker {
    /// The wait that runs now ends. If none runs, the next one ends at once.
    pub fn wake(&self) {
        let _ = self.0.notify();
    }
}

pub struct Courier {
    socket: Socket,
    poller: Arc<Poller>,
    events: Events,
    next_id: u64,
    device: String,
    packets: VecDeque<EncryptedBox>,
    /// Packets that the relay has not confirmed yet.
    posted: VecDeque<Posted>,
    undelivered: VecDeque<String>,
    /// When the last messages went out.
    sent: VecDeque<Instant>,
    asked: Option<(String, Instant)>,
    presence: Option<Vec<DevicePresence>>,
    room: Option<String>,
    room_events: VecDeque<RoomEvent>,
    invalidated: bool,
    registration: Option<Zeroizing<String>>,
}

struct Posted {
    id: String,
    to: String,
    at: Instant,
}

impl Drop for Courier {
    fn drop(&mut self) {
        // The poller must not outlive the socket that it watches.
        if let Ok(stream) = tcp(&self.socket) {
            let _ = self.poller.delete(stream);
        }
    }
}

pub enum RoomEvent {
    Peer,
    Message(String),
    Closed,
}

struct CourierReply {
    devices: Option<Vec<DevicePresence>>,
    room: Option<String>,
    expires_at: Option<u64>,
}

impl Courier {
    fn new(
        socket: Socket,
        device: String,
        registration: Option<Zeroizing<String>>,
    ) -> Result<Self> {
        let poller = Arc::new(Poller::new()?);
        // Safety: `Drop` takes the socket out of the poller before it closes.
        unsafe { poller.add(tcp(&socket)?, Event::none(0)) }?;
        Ok(Self {
            socket,
            poller,
            events: Events::new(),
            next_id: 0,
            device,
            packets: VecDeque::new(),
            posted: VecDeque::new(),
            undelivered: VecDeque::new(),
            sent: VecDeque::new(),
            asked: None,
            presence: None,
            room: None,
            room_events: VecDeque::new(),
            invalidated: false,
            registration,
        })
    }

    pub fn waker(&self) -> Waker {
        Waker(self.poller.clone())
    }

    /// The next packet. None comes back once the time is over, someone woke
    /// this connection, or the relay said something else.
    pub fn wait(&mut self, limit: Duration) -> Result<Option<EncryptedBox>> {
        let deadline = Instant::now() + limit;
        loop {
            ensure!(!self.invalidated, MEMBERSHIP);
            if let Some(packet) = self.packets.pop_front() {
                return Ok(Some(packet));
            }
            // Bytes can wait in the socket's own buffers, where a poll does
            // not see them. So first take all that is there.
            tcp(&self.socket)?.set_nonblocking(true)?;
            let frame = self.next_frame(Instant::now() + TIMEOUT);
            tcp(&self.socket)?.set_nonblocking(false)?;
            match frame {
                Ok(Frame::Box { packet }) if self.for_us(&packet) => return Ok(Some(packet)),
                Ok(_) => continue,
                Err(error) if idle_socket(&error) => {}
                Err(error) => return Err(error),
            }
            let oldest = self.posted.front().map(|posted| posted.at);
            let oldest = oldest.or(self.asked.as_ref().map(|(_, at)| *at));
            ensure!(
                oldest.is_none_or(|at| at.elapsed() < TIMEOUT),
                "The relay did not reply"
            );
            let left = if self.has_news() {
                Duration::ZERO
            } else {
                deadline.saturating_duration_since(Instant::now())
            };
            let stream = tcp(&self.socket)?;
            self.poller.modify(stream, Event::readable(0))?;
            self.events.clear();
            if left.is_zero() || self.poller.wait(&mut self.events, Some(left))? == 0 {
                return Ok(None);
            }
        }
    }

    fn has_news(&self) -> bool {
        !self.undelivered.is_empty() || !self.room_events.is_empty() || self.presence.is_some()
    }

    fn for_us(&self, packet: &EncryptedBox) -> bool {
        packet.to == self.device && valid_identifier(&packet.from, 22, 22)
    }

    /// How many messages more the relay takes right now.
    pub fn spare(&mut self) -> usize {
        self.spare_in(1);
        MESSAGES - self.sent.len().min(MESSAGES)
    }

    /// How long until the relay takes so many messages more.
    pub fn spare_in(&mut self, messages: usize) -> Duration {
        while self.sent.front().is_some_and(|at| at.elapsed() >= SECOND) {
            self.sent.pop_front();
        }
        let spare = MESSAGES.saturating_sub(self.sent.len());
        let missing = messages.min(MESSAGES).saturating_sub(spare);
        let at = missing.checked_sub(1).and_then(|at| self.sent.get(at));
        at.map_or(Duration::ZERO, |at| SECOND.saturating_sub(at.elapsed()))
    }

    fn say(&mut self, text: String) -> Result<()> {
        let pause = self.spare_in(1);
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        self.sent.push_back(Instant::now());
        self.socket.send(Message::text(text))?;
        Ok(())
    }

    /// Sends a packet and goes on at once. `undelivered` names the device
    /// later if the packet did not reach it.
    pub fn post(&mut self, packet: EncryptedBox) -> Result<()> {
        if self.posted.len() == POSTED {
            self.invalidate();
            bail!("The relay connection fell behind");
        }
        let to = packet.to.clone();
        let id = self.forward(packet)?;
        let at = Instant::now();
        self.posted.push_back(Posted { id, to, at });
        Ok(())
    }

    /// A device that did not get a packet. Its secure channel misses one now.
    pub fn undelivered(&mut self) -> Option<String> {
        self.undelivered.pop_front()
    }

    /// Asks who is online. `devices` has the answer once it is here.
    pub fn ask_devices(&mut self) -> Result<()> {
        if self.asked.is_none() {
            let id = self.next_request()?;
            self.say(format!(r#"{{"t":"devices","id":"{id}"}}"#))?;
            self.asked = Some((id, Instant::now()));
        }
        Ok(())
    }

    pub fn devices(&mut self) -> Option<Vec<DevicePresence>> {
        self.presence.take()
    }

    pub fn open_invite(&mut self, session: &[u8; 16]) -> Result<(String, u64)> {
        ensure!(self.room.is_none(), "Close the current invitation first");
        let id = self.next_request()?;
        self.say(
            serde_json::json!({
                "t": "invite-open", "id": id, "session": URL_SAFE_NO_PAD.encode(session)
            })
            .to_string(),
        )?;
        let reply = self.wait_reply(&id)?;
        let room = reply.room.context("The relay omitted the invitation")?;
        signed_parts(&room, 1017)?;
        let expires = reply
            .expires_at
            .context("The relay omitted the invitation expiry")?;
        ensure!(
            (1..=20 * 60 * 1000).contains(&expires.saturating_sub(now()?)),
            "The invitation expired"
        );
        self.room = Some(room.clone());
        Ok((room, expires))
    }

    pub fn room_message(&mut self, data: &str) -> Result<()> {
        let room = self.room.as_deref().context("The invitation closed")?;
        ensure!(
            data.len() <= ROOM_BYTES,
            "The invitation message is too large"
        );
        self.say(serde_json::json!({ "t": "room-say", "room": room, "data": data }).to_string())
    }

    pub fn next_room_event(&mut self) -> Option<RoomEvent> {
        self.room_events.pop_front()
    }

    pub fn close_invite(&mut self) -> Result<()> {
        self.room_events.clear();
        if let Some(room) = self.room.take() {
            self.say(serde_json::json!({ "t": "room-close", "room": room }).to_string())?;
        }
        Ok(())
    }

    pub fn enroll(&mut self, candidate: &crate::Candidate) -> Result<()> {
        self.enroll_from(candidate, None)
    }

    /// The device entered an invitation that another member opened.
    pub fn enroll_invited(
        &mut self,
        candidate: &crate::Candidate,
        room: &str,
        inviter: &str,
    ) -> Result<()> {
        signed_parts(room, 1017)?;
        self.enroll_from(candidate, Some((room, inviter)))
    }

    fn enroll_from(
        &mut self,
        candidate: &crate::Candidate,
        invitation: Option<(&str, &str)>,
    ) -> Result<()> {
        let id = self.next_request()?;
        let mut request = serde_json::json!({
            "t": "enroll", "id": id, "device": candidate.keys.device, "sign": candidate.keys.sign,
            "agree": candidate.keys.agree, "kind": candidate.kind,
        });
        if let Some((room, inviter)) = invitation {
            request["room"] = room.into();
            request["approvedBy"] = inviter.into();
        }
        self.say(request.to_string())?;
        self.wait_reply(&id)?;
        Ok(())
    }

    pub fn forget(&mut self, device: &str) -> Result<()> {
        ensure!(
            valid_identifier(device, 22, 22) && device != self.device,
            "Choose a paired device"
        );
        let id = self.next_request()?;
        self.say(
            serde_json::json!({
                "t": "forget", "id": id, "device": device,
            })
            .to_string(),
        )?;
        self.wait_reply(&id)?;
        Ok(())
    }
    pub fn server_registration(&self) -> Option<&str> {
        self.registration.as_deref().map(String::as_str)
    }

    /// Presence is informational. It cannot confer a grant or authorize an action.
    pub fn roster(&mut self) -> Result<Vec<DevicePresence>> {
        let id = self.next_request()?;
        self.say(format!(r#"{{"t":"devices","id":"{id}"}}"#))?;
        checked(self.wait_reply(&id)?.devices)
    }

    /// Only already-sealed peer records can be forwarded. Do not ask the relay to
    /// queue control messages for delivery after the authorized peer disconnects.
    pub fn send(&mut self, packet: EncryptedBox) -> Result<()> {
        self.send_until(packet, Instant::now() + TIMEOUT, &|| false)
    }

    pub(crate) fn send_until(
        &mut self,
        packet: EncryptedBox,
        deadline: Instant,
        canceled: &impl Fn() -> bool,
    ) -> Result<()> {
        ensure!(!canceled(), "The request was canceled");
        ensure!(Instant::now() < deadline, "The relay did not reply");
        let id = self.forward(packet)?;
        self.wait_reply_until(&id, deadline, canceled)?;
        Ok(())
    }

    fn forward(&mut self, packet: EncryptedBox) -> Result<String> {
        ensure!(
            packet.from == self.device && valid_identifier(&packet.to, 22, 22),
            "The message does not belong to this relay device"
        );
        let id = self.next_request()?;
        let text = serde_json::to_string(&serde_json::json!({
            "t": "send", "id": id, "box": packet, "keep": false,
        }))?;
        ensure!(text.len() <= MAX_FRAME, "The device frame is too large");
        self.say(text)?;
        Ok(id)
    }

    pub fn receive(&mut self) -> Result<EncryptedBox> {
        ensure!(!self.invalidated, MEMBERSHIP);
        if let Some(packet) = self.packets.pop_front() {
            return Ok(packet);
        }
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Frame::Box { packet } = self.next_frame(deadline)?
                && self.for_us(&packet)
            {
                return Ok(packet);
            }
        }
    }

    pub fn next_packet(&mut self) -> Result<Option<EncryptedBox>> {
        match self.receive() {
            Ok(packet) => Ok(Some(packet)),
            Err(error) if idle_socket(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Set how long an idle read waits before the caller can service local work.
    pub fn set_idle_poll(&self, interval: Duration) -> Result<()> {
        socket_read_timeout(&self.socket, interval)
    }

    fn next_request(&mut self) -> Result<String> {
        ensure!(!self.invalidated, MEMBERSHIP);
        self.next_id = self
            .next_id
            .checked_add(1)
            .context("Open a new relay connection")?;
        Ok(self.next_id.to_string())
    }

    fn wait_reply(&mut self, id: &str) -> Result<CourierReply> {
        self.wait_reply_until(id, Instant::now() + TIMEOUT, &|| false)
    }

    fn wait_reply_until(
        &mut self,
        id: &str,
        deadline: Instant,
        canceled: &impl Fn() -> bool,
    ) -> Result<CourierReply> {
        loop {
            ensure!(!canceled(), "The request was canceled");
            let frame = match self.next_frame(deadline) {
                Ok(frame) => frame,
                Err(error) if idle_socket(&error) && Instant::now() < deadline => continue,
                Err(error) => return Err(error),
            };
            match frame {
                Frame::Ok {
                    id: reply,
                    devices,
                    room,
                    expires_at,
                    ..
                } if reply == id => {
                    return Ok(CourierReply {
                        devices,
                        room,
                        expires_at,
                    });
                }
                Frame::Error { id: Some(reply) } if reply == id => {
                    bail!("The relay rejected the request")
                }
                Frame::Box { packet } if self.for_us(&packet) => {
                    if self.packets.len() == 32 {
                        self.invalidate();
                        bail!("The relay connection fell behind");
                    }
                    self.packets.push_back(packet);
                }
                _ => {}
            }
        }
    }

    /// What the relay says about a packet that nobody waits for.
    fn confirm(&mut self, frame: &mut Frame) -> Result<()> {
        let (id, arrived) = match frame {
            Frame::Ok { id, .. } => (id, true),
            Frame::Error { id: Some(id) } => (id, false),
            _ => return Ok(()),
        };
        if let Some(at) = self.posted.iter().position(|posted| posted.id == *id) {
            let posted = self.posted.remove(at).expect("the packet was found");
            if !arrived && !self.undelivered.contains(&posted.to) {
                self.undelivered.push_back(posted.to);
            }
        } else if self.asked.as_ref().is_some_and(|(asked, _)| asked == id) {
            self.asked = None;
            if let Frame::Ok { devices, .. } = frame {
                self.presence = Some(checked(devices.take())?);
            }
        }
        Ok(())
    }

    fn next_frame(&mut self, deadline: Instant) -> Result<Frame> {
        let mut frame = frame_from(&mut self.socket, deadline)?;
        self.confirm(&mut frame)?;
        let event = match &frame {
            Frame::RoomPeer { room } if self.room.as_ref() == Some(room) => Some(RoomEvent::Peer),
            Frame::RoomSay { room, data }
                if self.room.as_ref() == Some(room) && data.len() <= ROOM_BYTES =>
            {
                Some(RoomEvent::Message(data.clone()))
            }
            Frame::RoomClosed { room } if self.room.as_ref() == Some(room) => {
                Some(RoomEvent::Closed)
            }
            _ => None,
        };
        if let Some(event) = event {
            ensure!(
                self.room_events.len() < 8,
                "Too many messages in the invitation"
            );
            self.room_events.push_back(event);
        }
        if matches!(
            frame,
            Frame::Refused {}
                | Frame::Forgotten {}
                | Frame::Challenge { .. }
                | Frame::Welcome { .. }
        ) {
            self.invalidate();
            bail!(MEMBERSHIP);
        }
        Ok(frame)
    }

    fn invalidate(&mut self) {
        self.invalidated = true;
        self.packets.clear();
        let _ = self.socket.close(None);
    }
}

fn checked(devices: Option<Vec<DevicePresence>>) -> Result<Vec<DevicePresence>> {
    let devices = devices.context("The relay omitted the device roster")?;
    let valid = |device: &DevicePresence| valid_identifier(&device.device, 22, 22);
    ensure!(
        devices.len() <= 128 && devices.iter().all(valid),
        "The relay returned an invalid device roster"
    );
    Ok(devices)
}

fn idle_socket(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<tungstenite::Error>()
        .is_some_and(|error| {
            matches!(
                error, tungstenite::Error::Io(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
            )
        })
}

fn prove_member<S: Read + Write>(
    socket: &mut WebSocket<S>,
    identity: &Identity,
    owner: &str,
) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    let Frame::Welcome {
        member: true,
        owner: admitted,
        connection: Some(connection),
    } = prove(socket, identity, deadline)?
    else {
        bail!("The relay did not accept this device");
    };
    ensure!(
        admitted.as_deref() == Some(owner) && connection == "on",
        "The relay group is inactive or changed"
    );
    Ok(())
}

fn prove<S: Read + Write>(
    socket: &mut WebSocket<S>,
    identity: &Identity,
    deadline: Instant,
) -> Result<Frame> {
    let Frame::Challenge { nonce } = frame_from(socket, deadline)? else {
        bail!("The relay did not challenge this device");
    };
    socket.send(Message::text(serde_json::to_string(
        &identity.prove(&nonce)?,
    )?))?;
    frame_from(socket, deadline)
}

fn tcp(socket: &Socket) -> Result<&TcpStream> {
    Ok(match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        #[cfg(not(target_os = "android"))]
        MaybeTlsStream::NativeTls(stream) => stream.get_ref(),
        #[cfg(target_os = "android")]
        MaybeTlsStream::Rustls(stream) => stream.get_ref(),
        _ => bail!("This relay transport does not support idle polling"),
    })
}

fn socket_read_timeout(socket: &Socket, interval: Duration) -> Result<()> {
    tcp(socket)?.set_read_timeout(Some(interval))?;
    Ok(())
}

fn frame_from<S: Read + Write>(socket: &mut WebSocket<S>, deadline: Instant) -> Result<Frame> {
    read_frame(socket, deadline, &|| false)
}

fn read_frame<S: Read + Write>(
    socket: &mut WebSocket<S>,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<Frame> {
    loop {
        ensure!(!cancelled(), "Request canceled");
        ensure!(Instant::now() < deadline, "The relay did not reply in time");
        match socket.read()? {
            Message::Text(body) => return Ok(serde_json::from_str(body.as_ref())?),
            Message::Ping(_) => socket.flush()?,
            Message::Pong(_) => {}
            _ => bail!("The relay connection closed or returned an unsupported frame"),
        }
    }
}

fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME))
}

pub(crate) fn valid_identifier(value: &str, minimum: usize, maximum: usize) -> bool {
    (minimum..=maximum).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(crate) fn valid_access(token: &str) -> bool {
    (1..=8192).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_graphic())
}

fn signed_parts(value: &str, max: usize) -> Result<(&str, &str)> {
    ensure!(value.len() <= max, "The relay credential is too large");
    let (payload, signature) = value.split_once('.').context("Invalid relay credential")?;
    ensure!(
        valid_identifier(payload, 1, max) && valid_identifier(signature, 86, 86),
        "Invalid relay credential"
    );
    Ok((payload, signature))
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

#[cfg(test)]
mod cloudflare;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn only_recognized_403_codes_on_authenticated_routes_choose_an_action() {
        use AccountRefused::*;
        let cases = [
            (403, r#"{"code":"pro_required"}"#, Some(NeedsPro)),
            (403, r#"{"code":"access_paused"}"#, Some(Paused)),
            (403, r#"{"code":"device_pass_expired"}"#, Some(PassExpired)),
            (
                403,
                r#"{"code":"group_recovered","recoveryGrant":"ignore"}"#,
                Some(GroupChanged),
            ),
            (403, r#"{"code":"access_denied"}"#, Some(Denied)),
            (
                403,
                r#"{"code":"other","error":"access_paused"}"#,
                Some(Denied),
            ),
            (403, r#"{"error":"pro_required"}"#, Some(Denied)),
            (403, "bad reply", Some(Denied)),
            (503, r#"{"code":"pro_required"}"#, None),
            (401, r#"{"code":"access_paused"}"#, None),
        ];
        let responses = cases
            .iter()
            .map(|(status, body, _)| (*status, (*body).into()))
            .collect();
        let (origin, served) = crate::stand_in::serve(responses);
        let relay = RelayEndpoint::on_this_computer(&origin);
        for (_, body, reason) in cases {
            let reply = relay.admit(MEMBERS, &serde_json::json!({}), Some("account"));
            let error = reply.err().expect("A denial is never an admission");
            assert_eq!(
                error.downcast_ref::<AccountRefused>().copied(),
                reason,
                "{body}"
            );
            assert!(!error.to_string().contains("ignore"));
        }
        served.join().unwrap();
    }

    #[test]
    fn an_invitation_refusal_explains_the_next_step_without_echoing_the_relay() {
        let cases = [
            (
                401,
                "Use a current invitation from a paired device.",
                "fresh invitation",
            ),
            (
                401,
                "The new device could not prove it holds its key.",
                "date and time",
            ),
            (403, "That device group is unavailable.", "Reconnect"),
            (403, "sensitive text", "same Togle account"),
            (409, "sensitive text", "another group"),
            (429, "sensitive text", "Wait a few minutes"),
            (503, "sensitive text", "unavailable"),
        ];
        let responses = cases
            .iter()
            .map(|(status, error, _)| (*status, serde_json::json!({"error":error}).to_string()))
            .collect();
        let (origin, served) = crate::stand_in::serve(responses);
        let relay = RelayEndpoint::on_this_computer(&origin);
        for (_, _, expected) in cases {
            let error = relay
                .admit(INVITATIONS, &serde_json::json!({}), Some("account"))
                .err()
                .unwrap();
            assert!(!error.is::<AccountRefused>());
            let message = error.to_string();
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains("sensitive text"));
        }
        served.join().unwrap();
    }

    #[test]
    fn group_setup_and_invitations_do_not_consume_membership_codes() {
        use AccountRefused::*;
        let (origin, served) = crate::stand_in::serve(vec![
            (403, r#"{"code":"access_paused"}"#.into()),
            (403, r#"{"code":"group_recovered"}"#.into()),
            (403, r#"{"code":"pro_required"}"#.into()),
            (403, r#"{"code":"pro_required"}"#.into()),
        ]);
        let relay = RelayEndpoint::on_this_computer(&origin);
        let body = serde_json::json!({});
        for expected in [Paused, Denied] {
            let reply = relay.confirm_group("/v1/groups", "owner", "account", &body, "failure");
            assert_eq!(
                reply.unwrap_err().downcast_ref::<AccountRefused>(),
                Some(&expected)
            );
        }
        for (path, bearer) in [
            ("/v1/invitations/admission", Some("account")),
            (MEMBERS, None),
        ] {
            let error = relay.admit(path, &body, bearer).err().unwrap();
            assert!(!error.is::<AccountRefused>());
        }
        served.join().unwrap();
    }

    #[test]
    fn a_quiet_invitation_can_be_canceled_before_its_deadline() -> Result<()> {
        use tungstenite::protocol::Role;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let socket = TcpStream::connect(listener.local_addr()?)?;
        let _peer = listener.accept()?;
        let start = Instant::now();
        let mut room = InvitationRoom {
            socket: WebSocket::from_raw_socket(MaybeTlsStream::Plain(socket), Role::Client, None),
            room: Zeroizing::new("local-test".to_string()),
            session: Vec::new(),
            deadline: start + Duration::from_secs(6),
        };
        let error = room
            .receive_interruptible(|| start.elapsed() >= Duration::from_millis(50))
            .unwrap_err();
        assert_eq!(error.to_string(), "Pairing canceled");
        assert!(start.elapsed() < Duration::from_secs(3));
        Ok(())
    }

    /// A device on a relay of its own. The test says what the relay does.
    pub(crate) fn device(name: &str) -> (Courier, WebSocket<TcpStream>) {
        use tungstenite::protocol::Role;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        socket.set_nodelay(true).unwrap();
        let (relay, _) = listener.accept().unwrap();
        relay.set_nodelay(true).unwrap();
        let socket = WebSocket::from_raw_socket(MaybeTlsStream::Plain(socket), Role::Client, None);
        let relay = WebSocket::from_raw_socket(relay, Role::Server, None);
        (Courier::new(socket, name.into(), None).unwrap(), relay)
    }

    /// What the relay accepts this device with.
    pub(crate) fn pass(
        owner: &Identity,
        device: &Identity,
        kind: DeviceKind,
        account: &str,
        at: u64,
    ) -> Result<MemberPass> {
        let claim = Claim {
            keys: device.public_keys(),
            kind,
            account: account.into(),
            owner: owner.public_keys().device,
            issued_at: at,
            expires_at: at + 1000,
        };
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claim)?);
        let sign = owner.sign_text(&format!("{ROSTER_PURPOSE}\n{payload}"));
        MemberPass::verify(
            owner.public_keys(),
            account.into(),
            format!("{payload}.{sign}"),
            device,
            kind,
            at,
        )
    }

    const US: &str = "aaaaaaaaaaaaaaaaaaaaaa";
    const THEM: &str = "bbbbbbbbbbbbbbbbbbbbbb";

    fn packet(from: &str, to: &str) -> EncryptedBox {
        serde_json::from_value(serde_json::json!({
            "from": from, "to": to, "nonce": "0".repeat(16), "box": "sealed",
        }))
        .unwrap()
    }

    fn hears(relay: &mut WebSocket<TcpStream>) -> serde_json::Value {
        serde_json::from_str(relay.read().unwrap().into_text().unwrap().as_ref()).unwrap()
    }

    #[test]
    fn a_wait_ends_when_a_packet_comes_or_someone_calls() -> Result<()> {
        let (mut us, mut relay) = device(US);
        let long = Duration::from_secs(8);
        let start = Instant::now();
        assert!(us.wait(Duration::from_millis(30))?.is_none());
        assert!(start.elapsed() >= Duration::from_millis(20));

        let waker = us.waker();
        // A call that came before the wait is not lost.
        waker.wake();
        assert!(us.wait(long)?.is_none());
        let caller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            waker.wake();
        });
        assert!(us.wait(long)?.is_none());
        caller.join().unwrap();

        // Two packets can come in one piece.
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            let packet = serde_json::json!({"t": "box", "box": packet(THEM, US)}).to_string();
            relay.write(Message::text(packet.clone())).unwrap();
            relay.write(Message::text(packet)).unwrap();
            relay.flush().unwrap();
            relay
        });
        assert_eq!(us.wait(long)?.unwrap().from, THEM);
        assert_eq!(us.wait(long)?.unwrap().from, THEM);
        let _relay = sender.join().unwrap();
        assert!(us.wait(Duration::from_millis(5))?.is_none());
        assert!(start.elapsed() < Duration::from_secs(4));
        Ok(())
    }

    #[test]
    fn packets_go_out_together_and_a_lost_one_names_its_device() -> Result<()> {
        let (mut us, mut relay) = device(US);
        for _ in 0..3 {
            us.post(packet(US, THEM))?;
        }
        us.ask_devices()?;
        us.ask_devices()?;
        let sent: Vec<_> = (0..4).map(|_| hears(&mut relay)).collect();
        assert_eq!(sent[2]["t"], "send");
        assert_eq!(sent[3]["t"], "devices");
        for (at, message) in sent.iter().enumerate() {
            let mut answer = serde_json::json!({"t": "ok", "id": message["id"]});
            if at == 1 {
                answer = serde_json::json!({"t": "error", "id": message["id"], "code": "later"});
            } else if at == 3 {
                answer["devices"] = serde_json::json!([]);
            }
            relay.send(Message::text(answer.to_string()))?;
        }
        while us.devices().is_none() {
            assert!(us.wait(Duration::from_secs(5))?.is_none());
        }
        assert_eq!(us.undelivered().as_deref(), Some(THEM));
        assert!(us.undelivered().is_none() && us.posted.is_empty() && us.asked.is_none());
        Ok(())
    }

    #[test]
    fn no_more_goes_out_in_a_second_than_the_relay_takes() -> Result<()> {
        let (mut us, _relay) = device(US);
        let start = Instant::now();
        assert_eq!(us.spare_in(MESSAGES), Duration::ZERO);
        assert_eq!(us.spare(), MESSAGES);
        for _ in 0..MESSAGES {
            us.post(packet(US, THEM))?;
        }
        assert!(start.elapsed() < Duration::from_millis(700));
        assert!(us.spare_in(1) > Duration::ZERO && us.spare_in(9) >= us.spare_in(1));
        assert_eq!(us.spare(), 0);
        us.post(packet(US, THEM))?;
        assert!(start.elapsed() >= Duration::from_millis(990));
        Ok(())
    }

    #[test]
    fn admission_requires_the_pinned_owner_and_matching_device() -> Result<()> {
        let owner = Identity::generate()?;
        let server = Identity::generate()?;
        let account = "test-account";
        let claim = Claim {
            keys: server.public_keys(),
            kind: DeviceKind::Server,
            account: account.into(),
            owner: owner.public_keys().device,
            issued_at: 1000,
            expires_at: 2000,
        };
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claim)?);
        let pass = format!(
            "{payload}.{}",
            owner.sign_text(&format!("{ROSTER_PURPOSE}\n{payload}"))
        );
        let verified = MemberPass::verify(
            owner.public_keys(),
            account.into(),
            pass.clone(),
            &server,
            DeviceKind::Server,
            1000,
        )?;
        assert!(
            MemberPass::verify(
                owner.public_keys(),
                account.into(),
                pass.clone(),
                &server,
                DeviceKind::Phone,
                1000
            )
            .is_err()
        );
        assert!(
            MemberPass::verify(
                owner.public_keys(),
                account.into(),
                pass,
                &server,
                DeviceKind::Server,
                2000
            )
            .is_err()
        );
        assert!(RelayEndpoint::parse("wss://togle.app@external.example/v1").is_err());
        let endpoint = RelayEndpoint::parse("wss://dev.test.togle.app/v1")?;
        let request = admission_request(&endpoint, &server, &verified, None, 1000)?;
        let text = format!(
            "{ADMISSION_PURPOSE}\n{{\"origin\":\"https://dev.test.togle.app\",\"pass\":\"{}\",\"at\":1000}}",
            verified.pass.as_str()
        );
        server
            .public_keys()
            .verify_text(&text, &request.device_proof.signature)?;
        Ok(())
    }

    #[test]
    fn early_handshake_checks_membership_after_proving_the_device() -> Result<()> {
        let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let address = server.local_addr()?;
        let identity = Identity::generate()?;
        let keys = identity.public_keys();
        let worker = std::thread::spawn(move || -> Result<()> {
            let (stream, _) = server.accept()?;
            stream.set_read_timeout(Some(TIMEOUT))?;
            let mut peer = tungstenite::accept_with_config(stream, Some(config()))?;
            let nonce = "test_courier_challenge_123";
            peer.send(Message::text(format!(
                r#"{{"t":"challenge","nonce":"{nonce}"}}"#
            )))?;
            let proof: serde_json::Value =
                serde_json::from_str(peer.read()?.into_text()?.as_ref())?;
            assert_eq!(proof["t"], "prove");
            crate::verify_relay_proof(&keys, nonce, proof["signature"].as_str().unwrap())?;
            peer.send(Message::text(
                r#"{"t":"welcome","member":true,"owner":"synthetic-owner","connection":"on"}"#,
            ))?;
            Ok(())
        });
        let stream = TcpStream::connect(address)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        let (mut socket, _) =
            tungstenite::client(format!("ws://{address}/v1?handshake=early"), stream)?;
        prove_member(&mut socket, &identity, "synthetic-owner")?;
        worker.join().unwrap()?;
        Ok(())
    }
}
