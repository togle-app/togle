//! Perform account and paired-device operations away from the UI thread.
use super::vault::{Record, Vault};
use super::{
    ACCOUNT, Drafts, EXPO_BETA_SCOPE, Operation, PUBLIC, RELAY, ResumeView, Update, attachment,
    device_channel, device_scope, now, read_project, services, task_list,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use togle_native_reach::{
    Account, AccountSession, Channel, DeviceChat, DeviceKind, DeviceReader, DeviceUpdateRequired,
    GaveWay, JoinedDevice, NotShared, Patience, PictureReply, Refused, RelayEndpoint,
};

pub(super) fn execute(root: PathBuf, operation: Operation) -> Result<Update> {
    let origin = ACCOUNT.context("This build has no account endpoint")?;
    let relay_url = RELAY.context("This build has no relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no account key")?)?;
    let relay = relay(relay_url)?;
    let scope = device_scope(origin, relay_url);
    let vault = services::vault(&root)?;
    let mut session = saved_session(&vault, &account)?;
    let mut recovery_failed = false;
    match operation {
        Operation::Code(email) => {
            account.send_code(&email)?;
            return Ok(Update::CodeSent);
        }
        Operation::SignIn(email, code) => {
            let at = now()?;
            let verified = account.verify(&email, code.trim(), at)?;
            let _one = account_change();
            vault.save(Record::Account, &verified.store_payload()?)?;
            recovery_failed = vault.recover_expo_pairing(&verified, &scope, at).is_err();
            session = Some(verified);
        }
        Operation::SignOut => {
            let _one = account_change();
            if let Some(previous) = session.take()
                && let Some(left) = leave(&vault, &account, previous.user())?
            {
                tell(&account, left, now()?);
            }
        }
        Operation::Pair(request) => {
            let signed_in = session
                .take()
                .context("Sign in with the account that invited this phone")?;
            session = Some(request.join(&vault, &account, signed_in, &scope, &relay)?);
        }
        Operation::SendPicture(..) => unreachable!("Device connection operation"),
        Operation::Invite(..) => unreachable!("Handled before it reaches here"),
        Operation::Sessions(_)
        | Operation::Project(..)
        | Operation::Inbox(..)
        | Operation::TaskFeed(..)
        | Operation::TaskChange(..)
        | Operation::Agent(..)
        | Operation::Plans(..)
        | Operation::PlanSetup(..)
        | Operation::PrepareMeeting(..)
        | Operation::ChangeMeeting(..)
        | Operation::GeniDiscover(..)
        | Operation::Geni(..)
        | Operation::GeniPage(..)
        | Operation::ServiceSetup(..)
        | Operation::Chat(..)
        | Operation::EarlierChat(..)
        | Operation::EarlierRuns(..)
        | Operation::Picture(..)
        | Operation::Act(..)
        | Operation::Resume(..) => {
            unreachable!("Device connection operation")
        }
        Operation::Status => {}
    }
    let signed_in = session.is_some();
    let update = kept(&vault, root, session, scope.clone(), recovery_failed)?;
    if signed_in {
        // A missing directory must never delay sign-in, pairing, or the
        // first session list. A signed-out phone has nothing to publish.
        let _ = std::thread::Builder::new()
            .name("togle-phone-name".into())
            .spawn(move || {
                let _ = register_name(&vault, &account, &scope, origin, None);
            });
    }
    Ok(update)
}

/// Use the account of this particular pairing, even if the sign-in
/// changes while the Add device sheet is looking up other installations.
pub(super) fn account_computers(root: &Path, user: &str) -> Result<Vec<String>> {
    let origin = ACCOUNT.context("No account endpoint")?;
    let account = Account::new(origin, PUBLIC.context("No account key")?)?;
    let scope = device_scope(origin, RELAY.context("No relay endpoint")?);
    let vault = services::vault(root)?;
    let names = register_name(&vault, &account, &scope, origin, Some(user))?;
    Ok(names
        .into_iter()
        .filter(|name| !name.phone)
        .map(|row| row.name)
        .collect())
}

fn register_name(
    vault: &Vault,
    account: &Account,
    scope: &str,
    origin: &str,
    user: Option<&str>,
) -> Result<Vec<togle_session::AccountDevice>> {
    let at = now()?;
    let saved = saved_session(vault, account)?.context("Sign in first")?;
    ensure!(user.is_none_or(|u| u == saved.user()), "Account changed");
    let session = current(vault, account, saved, at)?.context("Sign in first")?;
    let mut name = super::phone_name().to_owned();
    if let Some(data) = vault.read(Record::Membership)?
        && let Ok((identity, joined)) = JoinedDevice::restore(&data, scope, at)
        && joined.relay_pass.account_id() == session.user()
    {
        let me = identity.public_keys().device;
        if let Some(pass) = joined.roster.trusted(&me, at) {
            name = joined
                .roster
                .display_names(at)
                .display(&me, &pass.name)
                .to_owned();
        }
    }
    let service = togle_native_reach::Service::new(scope, origin);
    Ok(account.device_names(&session, at, &service, &name, true)?)
}

/// The relay of this build. No other channel has an address of this one.
pub(super) fn relay(url: &str) -> Result<RelayEndpoint> {
    let channel = Channel::named(device_channel()).context("This build has no channel")?;
    RelayEndpoint::of_channel(url, channel)
}

/// Who is signed in to this service. A sign-in that this service or nobody can
/// use counts as none, so that someone can sign in again.
fn saved_session(vault: &Vault, account: &Account) -> Result<Option<AccountSession>> {
    match vault.read(Record::Account) {
        Ok(saved) => Ok(saved.and_then(|saved| account.restore(&saved).ok())),
        Err(error) if services::is_damage(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// What this phone has on its own disk.
fn kept(
    vault: &Vault,
    root: PathBuf,
    session: Option<AccountSession>,
    scope: String,
    recovery_failed: bool,
) -> Result<Update> {
    let mut drafts = None;
    let mut computers = Vec::new();
    let membership = vault.read(Record::Membership)?;
    let devices = if let Some(data) = &membership {
        let time = now()?;
        if let Ok((identity, joined)) = JoinedDevice::restore(data, &scope, time)
            && let Some(account) = session
                .as_ref()
                .filter(|account| account.user() == joined.relay_pass.account_id())
        {
            let draft_scope = [
                account.user().into(),
                joined.roster.owner().device.clone(),
                identity.public_keys().device,
            ];
            drafts = Some(Drafts::open(vault, draft_scope));
            let names = joined.roster.display_names(time);
            joined
                .roster
                .devices(time)
                .filter(|pass| pass.role.can_host())
                .map(|pass| {
                    let entry = (
                        pass.keys.device.clone(),
                        names.display(&pass.keys.device, &pass.name).to_owned(),
                    );
                    if pass.role == DeviceKind::Computer {
                        computers.push(entry.clone());
                    }
                    entry
                })
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let personal_tasks = session.as_ref().map(|account| {
        let mut tasks = task_list::PersonalTasks::new(scope.clone(), account.user().into());
        restore_personal_tasks(&root, &mut tasks);
        tasks
    });
    let elsewhere = if membership.is_some() {
        None
    } else {
        services::elsewhere(&root, vault, session.is_some())?
    };
    Ok(Update::Status {
        account: session.map(|session| session.email().into()),
        personal_tasks,
        devices,
        computers,
        picture_drafts: drafts
            .as_ref()
            .and_then(|drafts| attachment::Drafts::restore(&root, &drafts.scope).ok()),
        drafts,
        membership_saved: membership.is_some(),
        elsewhere,
        recovery_failed,
    })
}

/// Opening the account page and reconnecting devices can happen together.
/// Only one background reader may rotate a refresh token at a time.
fn account_change() -> MutexGuard<'static, ()> {
    static CHANGE: Mutex<()> = Mutex::new(());
    CHANGE.lock().unwrap_or_else(|error| error.into_inner())
}

/// With the account lock held, re-read before renewing. Another background
/// operation may already have renewed this session or signed out.
fn renew(
    vault: &Vault,
    account: &Account,
    expected: &str,
    at: u64,
) -> Result<Option<AccountSession>> {
    let Some(saved) = vault.read(Record::Account)? else {
        return Ok(None);
    };
    let latest = account.restore(&saved)?;
    ensure!(latest.user() == expected, "The Togle account changed");
    if latest.access(at).is_some() {
        return Ok(Some(latest));
    }
    let renewed = account.refresh(&latest, at)?;
    if let Some(session) = &renewed {
        vault.save(Record::Account, &session.store_payload()?)?;
    }
    Ok(renewed)
}

/// Signs out on this phone. This works without the account service, so an
/// outage keeps nobody signed in. Returns the session that it can be told
/// about.
fn leave(vault: &Vault, account: &Account, expected: &str) -> Result<Option<AccountSession>> {
    let Some(saved) = vault.read(Record::Account)? else {
        return Ok(None);
    };
    let latest = account.restore(&saved)?;
    ensure!(latest.user() == expected, "The Togle account changed");
    vault.forget_account()?;
    Ok(Some(latest))
}

/// Ends the session in the account service too, if that answers.
fn tell(account: &Account, left: AccountSession, at: u64) {
    let current = match left.access(at) {
        Some(_) => Some(left),
        None => account.refresh(&left, at).ok().flatten(),
    };
    if let Some(current) = current {
        let _ = account.sign_out(&current);
    }
}

pub(super) fn current(
    vault: &Vault,
    account: &Account,
    saved: AccountSession,
    at: u64,
) -> Result<Option<AccountSession>> {
    if saved.access(at).is_some() {
        return Ok(Some(saved));
    }
    let _one = account_change();
    renew(vault, account, saved.user(), at)
}

pub(super) fn restore_personal_tasks(root: &Path, tasks: &mut task_list::PersonalTasks) {
    let vault = Vault::new(root.to_owned());
    match vault.read(Record::PersonalTasks) {
        Ok(stored) => tasks.load(stored.as_deref().map(String::as_str)),
        Err(_) => tasks.read_failed(),
    }
    let (scope, user) = tasks.scope();
    if !tasks.needs_import() || scope != EXPO_BETA_SCOPE {
        return;
    }
    let legacy = (|| -> Result<_> {
        let (Some(origin), Some(public)) = (ACCOUNT, PUBLIC) else {
            return Ok(None);
        };
        let Some(saved) = services::vault(root)?.read(Record::Account)? else {
            return Ok(None);
        };
        let session = Account::new(origin, public)?.restore(&saved)?;
        if session.user() != user || session.access(now()?).is_none() {
            return Ok(None);
        }
        Vault::expo_personal_tasks(scope, user)
    })();
    match legacy {
        Ok(Some(source)) => match std::str::from_utf8(&source) {
            Ok(json) => {
                tasks.import_expo(json, |data| vault.save(Record::PersonalTasks, data).is_ok())
            }
            Err(_) => tasks.import_failed(),
        },
        Ok(None) => {}
        Err(_) => tasks.import_failed(),
    }
}

pub(super) fn remote_operation(reader: &mut DeviceReader, operation: Operation) -> Result<Update> {
    match operation {
        Operation::Sessions(host) => Ok(Update::Sessions(host, reader.tasks()?)),
        Operation::Project(host, page) => read_project(reader, host, page),
        Operation::Inbox(host, request) => {
            let response = reader.inbox_chat(&request)?;
            Ok(Update::Inbox(host, request, response))
        }
        Operation::TaskFeed(host, suggested, review) => {
            let sessions = reader.tasks()?;
            let report = if sessions.project_tasks {
                Some(reader.project_tasks_for_review(review.as_deref())?)
            } else {
                None
            };
            let suggestions = if suggested && sessions.project_inbox && report.is_some() {
                match reader.project_inbox() {
                    Ok(items) => Some(
                        items
                            .into_iter()
                            .filter(|item| {
                                !item.handled && !item.added && !item.next.trim().is_empty()
                            })
                            .collect(),
                    ),
                    Err(error) if error.is::<DeviceUpdateRequired>() || error.is::<GaveWay>() => {
                        return Err(error);
                    }
                    Err(_) => None,
                }
            } else {
                Some(Vec::new())
            };
            Ok(Update::TaskFeed(host, sessions, report, suggestions))
        }
        Operation::TaskChange(host, change) => {
            use super::task_feeds::Edit;
            let edited = matches!(&change, Edit::Create(_) | Edit::Manage(..));
            match change {
                Edit::Add(add) => {
                    let result = reader.add_project_task(&add)?;
                    return Ok(Update::TaskAdded(host, add, result));
                }
                Edit::Start { target, text } => {
                    return Ok(Update::TaskStarted(
                        host,
                        reader.start_project_task(&target, &text)?,
                    ));
                }
                Edit::Manage(change) => {
                    if let Some(task) = reader.manage_schedule(&change)? {
                        // A reader may have reconnected while inspecting this job.
                        // Require a fresh list from the very same connection.
                        let report = reader.project_tasks()?;
                        return Ok(Update::ScheduleDraft(
                            host,
                            change.job,
                            task,
                            Box::new(report),
                        ));
                    }
                }
                Edit::Create(create) => reader.create_schedule(&create)?,
                Edit::Task(change) => reader.change_project_task(&change)?,
                Edit::Schedule(change) => reader.change_schedule(&change)?,
            }
            Ok(Update::TaskSaved(host, edited))
        }
        Operation::Agent(_, operation) => {
            let response = reader.agent_setup(serde_json::to_value(operation)?)?;
            Ok(Update::Agent(serde_json::from_value(response)?))
        }
        Operation::Plans(host, command) => {
            Ok(Update::Plans(host, Box::new(reader.plans(&command)?)))
        }
        Operation::PlanSetup(host) => {
            let request = togle_session::DeviceAgentRequest::Inventory;
            let response = reader.agent_setup(serde_json::to_value(request)?)?;
            Ok(Update::PlanSetup(host, serde_json::from_value(response)?))
        }
        Operation::PrepareMeeting(host, meeting) => {
            let response = reader.prepare_meeting(meeting)?;
            Ok(Update::MeetingPreparation(
                host,
                serde_json::from_value(response)?,
            ))
        }
        Operation::ChangeMeeting(host, change) => {
            let result = reader.change_meeting(&change)?;
            Ok(Update::MeetingChange(host, result))
        }
        Operation::ServiceSetup(query) => {
            let reply = reader.service_agent(&query.request)?;
            Ok(Update::ServiceSetup(query, reply))
        }
        Operation::GeniDiscover(host) => {
            let reply = reader.geni(serde_json::to_value(
                togle_session::DeviceGeniRequest::Status,
            )?)?;
            Ok(Update::GeniDiscovery(host, serde_json::from_value(reply)?))
        }
        Operation::GeniPage(host, page) => Ok(Update::GeniPage(host, page, reader.tasks()?)),
        Operation::Geni(host, request) => {
            let result = reader.geni(serde_json::to_value(&request)?)?;
            Ok(Update::Geni(host, request, serde_json::from_value(result)?))
        }
        Operation::Chat(host, task) => {
            let chat = reader.chat(&task);
            chat_update(host, task, chat)
        }
        Operation::EarlierRuns(host, query) => {
            let runs = reader.earlier_runs(&query)?;
            Ok(Update::EarlierRuns(host, query.target.id, runs))
        }
        Operation::EarlierChat(host, task, cursor) => {
            Ok(match shared(reader.earlier_chat(&task, &cursor))? {
                Some(page) => Update::EarlierChat(host, page.into()),
                None => Update::ChatUnshared(host, task),
            })
        }
        Operation::Picture(request) => {
            let canceled = || request.canceled();
            let picture = reader.picture(&request.task, &request.picture, request.most(), canceled);
            if picture
                .as_ref()
                .is_err_and(|error| error.is::<DeviceUpdateRequired>())
            {
                return Err(picture.err().expect("a protocol update was required"));
            }
            let picture = picture
                .ok()
                .filter(|_| !request.canceled())
                .and_then(|picture| request.read(picture).ok());
            Ok(Update::Picture(request, picture))
        }
        Operation::SendPicture(request) => {
            let attempt = &request.attempt;
            let outcome = reader.send_picture(
                PictureReply {
                    task: &attempt.task,
                    id: &attempt.id,
                    text: &request.draft.text,
                    quote: request.draft.quote.as_ref(),
                    conversation: request.attempt.conversation.as_deref(),
                    name: &request.name,
                    bytes: &request.bytes,
                },
                || attempt.canceled(),
                || attempt.mark_committing(),
            );
            Ok(Update::PictureSent(request.attempt, outcome))
        }
        Operation::Act(_, task, conversation, action) => {
            let answer = reader.act_in(&task, conversation.as_deref(), action);
            Ok(Update::Acted(match answer {
                Ok(()) => None,
                Err(error) => Some(error.downcast::<Refused>()?.0),
            }))
        }
        Operation::Resume(_, view) => {
            let sessions = reader.tasks()?;
            let mut terminal = None;
            let view = match view {
                ResumeView::Chat(task)
                    if sessions
                        .tasks
                        .iter()
                        .any(|row| row.key == task && row.can_read) =>
                {
                    shared(reader.chat(&task))?
                }
                ResumeView::Terminal {
                    task,
                    pane,
                    return_to_chat,
                } => {
                    let listed = sessions.tasks.iter().find(|row| row.key == task);
                    terminal = listed
                        .filter(|row| row.remote_terminal)
                        .cloned()
                        .map(|row| (row, pane));
                    if return_to_chat && listed.is_some_and(|row| row.can_read) {
                        shared(reader.chat(&task))?
                    } else {
                        None
                    }
                }
                _ => None,
            };
            Ok(Update::Resumed {
                sessions,
                view: view.map(Box::new),
                terminal,
            })
        }
        _ => unreachable!("Expected a paired device action"),
    }
}

/// What a page gets for its read of a conversation.
pub(super) fn chat_update(host: String, task: String, chat: Result<DeviceChat>) -> Result<Update> {
    Ok(match shared(chat)? {
        Some(chat) => Update::Chat(host, chat.into()),
        None => Update::ChatUnshared(host, task),
    })
}

/// A conversation, or nothing when its computer does not share it any more.
fn shared(chat: Result<DeviceChat>) -> Result<Option<DeviceChat>> {
    match chat {
        Err(error) if error.is::<NotShared>() => Ok(None),
        chat => chat.map(Some),
    }
}

pub(super) fn reconnect_device(root: PathBuf, host: &str, generation: u32) -> Result<DeviceReader> {
    let mut retries = 2;
    loop {
        ensure!(
            crate::foreground::generation() == generation,
            "The app went to the background"
        );
        match connect_device(root.clone(), host.to_owned()) {
            // The host presence may briefly disappear while the old relay connection closes.
            Err(error) if retries > 0 && error.to_string() == "This host is offline" => {
                retries -= 1;
                std::thread::sleep(Duration::from_secs(2));
            }
            result => return result,
        }
    }
}

pub(super) fn connect_device(root: PathBuf, peer: String) -> Result<DeviceReader> {
    connect_device_by(root, peer, Patience::default())
}

pub(super) fn connect_device_by(
    root: PathBuf,
    peer: String,
    patience: impl Into<Patience>,
) -> Result<DeviceReader> {
    let origin = ACCOUNT.context("This build has no account endpoint")?;
    let relay_url = RELAY.context("This build has no relay endpoint")?;
    let account = Account::new(origin, PUBLIC.context("This build has no account key")?)?;
    let relay = relay(relay_url)?;
    let scope = device_scope(origin, relay_url);
    let vault = services::vault(&root)?;
    let signed_in = saved_session(&vault, &account)?.context("Sign in to Togle first")?;
    let data = vault
        .read(Record::Membership)?
        .context("Pair this phone first")?;
    let at = now()?;
    let (identity, joined) = JoinedDevice::restore(&data, &scope, at)?;
    let signed_in = current(&vault, &account, signed_in, at)?.context("Sign in to Togle again")?;
    ensure!(
        signed_in.user() == joined.relay_pass.account_id(),
        "Sign in with the account that paired this phone"
    );
    let access = signed_in.access(at).context("The Togle sign-in expired")?;
    DeviceReader::connect_by(
        &relay,
        identity,
        joined,
        peer,
        access,
        patience,
        move |identity, joined, at| {
            let payload = joined
                .store_payload(identity, &scope, at)
                .or_else(|_| joined.ended_payload(&scope))?;
            vault.save(Record::Membership, &payload)
        },
    )
}

#[cfg(test)]
#[path = "connection/tests.rs"]
mod tests;
