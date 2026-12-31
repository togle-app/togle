//! What a session does for another session: it takes a message into its queue,
//! gives one back that nobody read, and tells what happened in it.
use super::Journal;
use anyhow::Result;
use togle_session::{
    ChatDelivery, ChatMessage, Delivery, PairedReply, TurnControl,
    collab::{Line, Mailbox, Progress, Speaker, Writer, visible},
};

#[cfg(test)]
pub(crate) use togle_session::collab::LEGACY_REMINDER as WAKE;

/// Where a message to this session is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// It waits in the queue.
    Waits,
    /// Its computer lost its access, so it stays here for good.
    Withheld,
    /// The agent has it.
    Received,
    Unknown,
    /// The agent takes something in at this moment. Look again later.
    Busy,
}

/// Words of a chat for another agent: only what a person can see, no
/// credentials and not too much.
fn shown(text: &str, most: usize) -> (String, bool) {
    if crate::credentials::contains_secret(text) {
        return ("[redacted]".into(), false);
    }
    let text = visible(text);
    let text = text.trim();
    let mut short: String = text.chars().take(most).collect();
    let cut = short.len() < text.len();
    if cut {
        short.push('…');
    }
    (short, cut)
}

fn line(row: &ChatMessage) -> Line {
    let (from, words) = if row.user {
        let (writer, words) = Writer::of(row.sender.as_deref(), &row.text);
        match writer.place() {
            Some(place) => (Speaker::Session, format!("{place}: {words}")),
            None => (Speaker::Person, words.to_owned()),
        }
    } else {
        (Speaker::Agent, row.text.clone())
    };
    let (text, cut) = shown(&words, Progress::LINE);
    Line {
        id: row.id.clone(),
        from,
        text,
        cut,
    }
}

/// Revoked by a change of launch, an interrupt, or a change of the
/// session-wide Togle permission policy, even if it is switched back.
#[derive(Clone)]
pub(crate) struct TaskBinding {
    launch: std::sync::Weak<super::BoundJournal>,
    stops: u64,
    policy: u64,
    pub automatic: bool,
}

/// A host action expires with the turn which confirmed the work.
/// Personal messages and draft changes also invalidate the snapshot.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct EditTurn {
    turn: (Option<u64>, bool),
    lifecycle: Option<super::status::Report>,
    entered: u64,
    personal: Option<String>,
    draft: u64,
}
impl Journal {
    pub(crate) fn edit_turn(&self) -> Result<Option<EditTurn>> {
        let mut lock = self
            .state
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Session busy. Retry the same request."))?;
        let state = &mut *lock;
        let lifecycle = state
            .evidence
            .edit_checkpoint(&state.archive, self.port.osc_status())?;
        if lifecycle.is_some() {
            state.status(&self.port);
        }
        if !self.can_read_mail(state)
            || self.port.has_personal_input()
            || lifecycle.is_some_and(|row| row.event != super::status::Event::Work)
            || state.requests.asks()
            || state.shown.is_some()
            || state.requests.yolo().enabled
            || !state.archive.draft.text.is_empty()
            || !state.archive.draft.images.is_empty()
            || state.archive.draft.quote.is_some()
        {
            return Ok(None);
        }
        Ok(Some(EditTurn {
            turn: state.turns.newest(),
            lifecycle,
            entered: self.port.entered(),
            personal: state
                .archive
                .messages
                .iter()
                .rev()
                .find(|m| m.user && m.sender.is_none())
                .map(|m| m.id.clone()),
            draft: state.archive.draft.version,
        }))
    }
    #[cfg(test)]
    pub(crate) fn simulate_task_stop(&self) {
        self.state.lock().unwrap().hold.stops += 1;
    }
    #[cfg(test)]
    pub(crate) fn simulate_personal_turn(&self) {
        self.port.set_personal_turn(true);
    }
    #[cfg(test)]
    pub(crate) fn simulate_mail_pause(&self) {
        self.state
            .lock()
            .unwrap()
            .hold
            .wait_for_person(self.port.entered());
    }

    pub(crate) fn direct_turn(&self) -> bool {
        self.port.personal_turn()
    }

    pub(crate) fn received_agent_work(&self) {
        self.port.set_personal_turn(false);
    }
}

impl TaskBinding {
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.launch.ptr_eq(&other.launch)
            && self.stops == other.stops
            && self.policy == other.policy
            && self.automatic == other.automatic
    }
}

impl Journal {
    pub(crate) fn task_binding(&self) -> Result<Option<TaskBinding>> {
        let mut state = self
            .state
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Session busy. Retry this check before acting."))?;
        state.terminal_message(&self.port);
        if !self.accepts_agent_mail() || state.was_stopped(&self.port) {
            return Ok(None);
        }
        let policy = self.requests.yolo();
        Ok(Some(TaskBinding {
            launch: std::sync::Arc::downgrade(&self.bound),
            stops: self.port.interrupts().wrapping_add(state.hold.stops),
            policy: policy.version,
            automatic: policy.enabled,
        }))
    }

    pub(crate) fn mailbox(&self) -> Mailbox {
        use std::sync::atomic::Ordering::Relaxed;
        let Some(tools) = self.tools.get().filter(|_| !self.port.ended()) else {
            return Mailbox::Unavailable;
        };
        if tools.checked.load(Relaxed) {
            Mailbox::Checked
        } else if tools.connected.load(Relaxed) {
            Mailbox::Connected
        } else {
            Mailbox::Registered
        }
    }

    pub(crate) fn authenticated(&self, checked: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(tools) = self.tools.get() {
            tools.connected.store(true, Relaxed);
            if checked {
                tools.checked.store(true, Relaxed);
            }
        }
    }

    /// Notify once for a pending batch on this launch. Never claim a letter.
    pub(crate) fn hint_mail(&self, first: &str) -> bool {
        let Some(tools) = self.tools.get() else {
            return false;
        };
        if !self.agent_can_read() {
            return false;
        }
        let mut hinted = tools.hinted.lock().unwrap();
        if hinted.as_deref() == Some(first) {
            return false;
        }
        *hinted = Some(first.to_owned());
        true
    }

    /// Only supported agents with authenticated mailbox tools can receive mail.
    pub(crate) fn accepts_agent_mail(&self) -> bool {
        self.mailbox().accepts()
    }

    /// An authenticated agent may fetch mail during its own turn. Never
    /// wait behind a write or take a turn from a person with a queued reply.
    pub(crate) fn agent_can_read(&self) -> bool {
        self.state
            .try_lock()
            .is_ok_and(|mut state| self.can_read_mail(&mut state))
    }

    fn can_read_mail(&self, state: &mut super::State) -> bool {
        state.terminal_message(&self.port);
        !self.port.ended()
            && !state.was_stopped(&self.port)
            && state.waiting().all(|row| row.by_session())
    }

    pub(crate) fn bridge_pid(&self) -> Option<u32> {
        let pickup = self.tools.get()?.pickup.lock().unwrap();
        match pickup.as_ref() {
            Some(server) => server.pid(),
            None => Some(self.session.pid),
        }
    }

    pub(crate) fn has_pickup(&self) -> bool {
        self.tools.get().is_some_and(|t| {
            t.claude.lock().unwrap().listening()
                || t.pickup
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|s| s.pid().is_some())
        })
    }

    pub(crate) fn mail_policy_blocked(&self) -> bool {
        self.state
            .try_lock()
            .is_ok_and(|state| state.requests.yolo().enabled)
    }

    pub(crate) fn personal_input_waiting(&self) -> bool {
        self.port.has_personal_input()
            || self.state.try_lock().is_ok_and(|state| {
                let draft = &state.archive.draft;
                !draft.text.is_empty() || !draft.images.is_empty() || draft.quote.is_some()
            })
    }

    fn mail_revision(&self) -> Option<u64> {
        if !self.accepts_agent_mail() || self.port.ended() || self.port.has_personal_input() {
            return None;
        }
        let revision = self.check_idle(true).ok()?;
        let state = self.state.try_lock().ok()?;
        let usage = state.archive.progress.usage();
        if state.was_stopped(&self.port)
            || state.requests.asks()
            || state.requests.yolo().enabled
            || [usage.primary, usage.secondary]
                .into_iter()
                .flatten()
                .any(|window| window.used_percent >= 100)
        {
            return None;
        }
        Some(revision)
    }

    pub(crate) fn idle_for_mail(&self) -> bool {
        self.mail_revision().is_some()
    }

    pub(crate) fn ready_for_mail(&self) -> Option<crate::codex::mail::Ready> {
        self.mail_revision()?;
        let state = self.state.try_lock().ok()?;
        let saved = state.archive.resume.clone();
        let launch = match (&saved, &state.launch) {
            (Some(_), _) => None,
            // Once someone submitted input, wait for the verified transcript.
            (None, Some(super::Launch::Codex(start))) if self.port.entered() == 0 => {
                Some(start.clone())
            }
            _ => return None,
        };
        drop(state);
        let session = self.session.clone();
        self.tools
            .get()?
            .pickup
            .lock()
            .unwrap()
            .as_mut()?
            .poll(move || {
                if let Some(saved) = saved {
                    saved.verify(&session)?;
                    let file = saved.codex_pickup_file()?;
                    Ok(Some((saved.thread, file)))
                } else {
                    let launch = launch.ok_or_else(|| anyhow::anyhow!("No fresh launch"))?;
                    anyhow::ensure!(
                        *launch.goal_folder()? == session.folder.canonicalize()?,
                        "Project changed"
                    );
                    Ok(None)
                }
            })
    }

    pub(crate) fn signal_mail(
        &self,
        ready: crate::codex::mail::Ready,
        attempted: &mut bool,
    ) -> Result<()> {
        self.at_mail_prompt(|| ready.signal(attempted))
    }
    pub(super) fn at_mail_prompt(&self, signal: impl FnOnce() -> Result<()>) -> Result<()> {
        let revision = self
            .mail_revision()
            .ok_or_else(|| anyhow::anyhow!("The agent is busy"))?;
        let state = self
            .state
            .try_lock()
            .map_err(|_| anyhow::anyhow!("The agent is busy"))?;
        // A Togle draft is separate from the CLI. Nothing below types or
        // submits it. Pending viewer keys and the CLI editor are checked at
        // the terminal under the same lock as the signal.
        anyhow::ensure!(
            !state.requests.asks() && !state.was_stopped(&self.port),
            "The agent is busy"
        );
        self.port.at_idle_prompt(revision, signal)
    }

    /// Whether a key is the one that this very agent got.
    pub(crate) fn holds(&self, key: &str) -> bool {
        !self.port.ended() && self.tools.get().is_some_and(|tools| tools.fits(key))
    }

    /// Where a message is. It never waits for an agent that takes something in.
    pub(crate) fn place(&self, origin: &PairedReply) -> Place {
        #[cfg(test)]
        if self.busy.load(std::sync::atomic::Ordering::Relaxed) {
            return Place::Busy;
        }
        let Ok(state) = self.state.try_lock() else {
            return Place::Busy;
        };
        let archive = &state.archive;
        let mut queue = archive.queue.iter();
        if let Some(row) = queue.find(|row| row.paired_reply.as_ref() == Some(origin)) {
            if row.waits() || row.apart {
                Place::Waits
            } else if row.withheld {
                Place::Withheld
            } else {
                Place::Unknown
            }
        } else if archive
            .delivered_replies
            .iter()
            .any(|row| row.origin == *origin)
        {
            Place::Received
        } else {
            Place::Unknown
        }
    }

    /// The right behind a message ended. The queue can be busy at that moment
    /// and typing this very message next, so it looks here right before.
    pub(crate) fn keep_back(&self, origin: &PairedReply) {
        let mut kept = self.kept_back.lock().unwrap();
        if !kept.contains(origin) {
            kept.push(origin.clone());
        }
    }

    pub(crate) fn keeps_back(&self, origin: &PairedReply) -> bool {
        self.kept_back.lock().unwrap().contains(origin)
    }

    /// The message left the queue, one way or the other.
    pub(crate) fn settled(&self, origin: &PairedReply) {
        self.kept_back.lock().unwrap().retain(|one| one != origin);
    }

    /// Takes a message out of the queue that the agent has not read.
    pub(crate) fn take_back(&self, origin: &PairedReply) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        let mut queue = state.archive.queue.iter();
        let row = queue
            .find(|row| row.state == Delivery::Queued && row.paired_reply.as_ref() == Some(origin));
        let Some(message) = row.map(|row| row.id) else {
            return false;
        };
        self.apply(&mut state, TurnControl::Remove { message })
            .is_ok()
    }

    /// Explicit pickup by the recipient requires no terminal input. Claim
    /// exactly one pending message while holding the same lock as release.
    /// A restored or failed keyboard queue can yield its fixed reminder
    /// without resuming other work. A person's stop and revocation still win.
    #[cfg(test)]
    fn take_for_agent(&self, origin: &PairedReply) -> bool {
        self.take_from(origin, None)
    }

    pub(crate) fn take_from(
        &self,
        origin: &PairedReply,
        sender: Option<&togle_session::team::Key>,
    ) -> bool {
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        if !self.can_read_mail(&mut state) {
            return false;
        }
        let Some(row) = state.waiting().next() else {
            return false;
        };
        if !row.by_session()
            || sender.is_some_and(|key| {
                !super::queue::reminder(row)
                    || row.sender.as_ref().is_none_or(|party| &party.key != key)
            })
            || state.hold.paused() && !super::queue::reminder(row)
            || row.paired_reply.as_ref() != Some(origin)
            || !self.have_access(std::slice::from_ref(row))
        {
            return false;
        }
        let id = row.id;
        let mut next = state.archive.clone();
        next.queue.retain(|row| row.id != id);
        super::DeliveredReply::record(
            &mut next.delivered_replies,
            origin.clone(),
            format!("tool-{id}"),
        );
        if crate::save::now(|| state.replace(next)).is_err() {
            return false;
        }
        let empty = state.waiting().next().is_none();
        state.hold.collected(empty);
        true
    }

    /// What was said after `cursor`, for another session that may read it. It
    /// has no draft, nothing that waits, no command and no screen.
    pub(crate) fn progress(&self, cursor: Option<&str>) -> Result<Progress> {
        let live = self.live();
        let state = self.state.lock().unwrap();
        let archive = &state.archive;
        let said: Vec<&ChatMessage> = archive
            .messages
            .iter()
            .filter(|row| {
                !archive.progress.tentative(&row.id)
                    && (!row.user || row.meta.delivery == Some(ChatDelivery::Delivered))
                    && !visible(&row.text).trim().is_empty()
            })
            .collect();
        let start = match cursor {
            Some(cursor) => said
                .iter()
                .position(|row| row.id == cursor)
                .map(|at| at + 1),
            None => Some(said.len().saturating_sub(Progress::ENTRIES)),
        };
        let mut skipped = start.is_none() || cursor.is_none() && start != Some(0);
        let mut size = 0;
        let mut entries: Vec<Line> = said[start.unwrap_or(0)..]
            .iter()
            .rev()
            .map(|row| line(row))
            .take(Progress::ENTRIES)
            .take_while(|line| {
                size += line.text.len();
                size <= Progress::SIZE
            })
            .collect();
        entries.reverse();
        let first = entries.first().map(|line| line.id.as_str());
        skipped |= first.is_some() && first != said.get(start.unwrap_or(0)).map(|r| r.id.as_str());
        let last = said.iter().rev().find(|row| !row.user);
        Ok(Progress {
            state: state_words(live.ended, live.agent_status).into(),
            report: last.map(|row| shown(&row.text, Progress::LINE).0),
            entries,
            skipped,
            cursor: said.last().map(|row| row.id.clone()),
        })
    }
}

/// What a session does, in words for another agent.
pub(crate) fn state_words(ended: bool, status: Option<togle_session::AgentStatus>) -> &'static str {
    use togle_session::AgentStatus;
    match status {
        _ if ended => "stopped",
        Some(AgentStatus::Waiting) => "waits for the person",
        Some(status) => status.as_str(),
        None => "idle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::scripted::{Cli, Mode};
    use togle_session::{
        ChatMeta, FromDevice, Provider,
        collab::{Letter, Party, Receipt, SENDER, with_header},
        team::Key,
    };

    fn letter(title: &str) -> Letter {
        let party = |session, title: &str| Party {
            key: Key::here(session),
            title: title.into(),
            provider: Provider::Codex,
            computer: "Studio PC".into(),
        };
        Letter {
            id: "m-0123456789abcdef".into(),
            from: party(5, title),
            to: party(6, "Release checks"),
            text: "Is the export ready?".into(),
            at: 1_000,
            answers: None,
            step: 1,
            since: 0,
            only_receipt: false,
            receipt: Receipt::Sending,
        }
    }

    fn origin(request: &str) -> PairedReply {
        PairedReply {
            device: SENDER.into(),
            membership: 0,
            request: request.into(),
        }
    }

    fn says(cli: &Cli, id: &str, user: bool, text: &str) {
        let mut state = cli.journal.state.lock().unwrap();
        state.archive.messages.push(ChatMessage {
            meta: ChatMeta {
                delivery: user.then_some(ChatDelivery::Delivered),
                ..ChatMeta::default()
            },
            id: id.into(),
            user,
            text: text.into(),
            images: Vec::new(),
            sender: None,
        });
    }

    fn put(cli: &Cli, id: &str) -> bool {
        put_words(cli, id, format!("Check {id}"))
    }

    fn put_words(cli: &Cli, id: &str, words: String) -> bool {
        cli.journal
            .take_from_session(Vec::new(), words, origin(id), letter("Reviewer").from)
            .unwrap()
    }

    #[test]
    fn silent_pickup_preserves_a_parked_second_viewer_draft() -> Result<()> {
        viewer_race_prompt(None)
    }

    #[test]
    fn viewer_race_second_viewer_typing() -> Result<()> {
        viewer_race_prompt(Some(b"private words"))
    }

    #[test]
    fn viewer_race_second_viewer_paste_start() -> Result<()> {
        viewer_race_prompt(Some(b"\x1b[200~"))
    }

    #[test]
    fn viewer_race_split_paste_marker() -> Result<()> {
        viewer_race_prompt(Some(b"\x1b[20"))
    }

    fn viewer_race_prompt(keys: Option<&[u8]>) -> Result<()> {
        use crate::geni::collab::{Book, Wake};
        use crate::server::terminals::Hold;
        let cli = Cli::new(Mode::Idle);
        let root = cli.program.root.path();
        let j = &cli.journal;
        j.keep_tools(Some(crate::cli::tools::Tools::scripted(root)));
        let mut book = Book::new(root);
        let mut mail = letter("Review");
        mail.to.key = Key::here(7);
        mail.receipt = Receipt::Waiting;
        let ids = std::collections::BTreeSet::from([mail.id.clone()]);
        book.add_for_tool(mail, "fixture", Wake::Quiet)?;
        book.set_automatic(7, true)?;
        let mut viewers = Hold::default();
        let first = viewers.take(1)?;
        let seq = viewers.take(2)?;
        let terminal = cli.terminal();
        let writer = terminal.fixture_writer();
        let type_keys = |bytes: Vec<u8>| {
            terminal.scripted_keys(&bytes);
            Ok(None)
        };
        let blocked = || {
            assert!(j.at_mail_prompt(|| panic!("unexpected wake")).is_err());
        };
        assert!(j.mail_revision().is_some());
        book.signal_batch(7, &ids)?;
        if let Some(keys) = keys {
            viewers.send(2, seq, keys.to_vec(), type_keys)?;
            assert_eq!(viewers.next_input_for(2), Some(seq + 1));
            assert!(viewers.send(2, seq, keys.to_vec(), type_keys).is_err());
        } else {
            j.draft("second viewer private draft".into(), None, 0)?;
            viewers.release(2)?;
            j.at_mail_prompt(|| book.offer(7, &ids))?;
            assert!(j.check_update_idle().is_err());
            assert_eq!(j.chat().draft.text, "second viewer private draft");
            assert!(writer.try_recv().is_err());
            assert!(book.offer(7, &ids).is_err());
            return Ok(());
        }
        blocked();
        viewers.release(2)?;
        cli.program.act(|_| {});
        blocked();
        book.unwritten_batch(7, &ids)?;
        assert!(Book::new(root).open()?[0].can_signal());
        terminal.fixture_finish_turn();
        if let Some(keys) = keys {
            let paste = keys.starts_with(b"\x1b");
            if keys == b"\x1b[20" {
                assert!(writer.try_recv().is_err());
                viewers.send(1, first, b"0~".to_vec(), type_keys)?;
            }
            let packet = writer.try_recv()?;
            assert_eq!(
                packet.bytes,
                if paste { b"\x1b[200~".as_slice() } else { keys }
            );
            terminal.fixture_flush(packet);
            cli.program.act(|_| {});
            blocked();
            let mut next = viewers.next_input_for(1).unwrap();
            if paste {
                viewers.send(1, next, b"private words\x1b[201~".to_vec(), type_keys)?;
                next += 1;
                let packet = writer.try_recv()?;
                assert_eq!(packet.bytes, b"private words\x1b[201~");
                terminal.fixture_flush(packet);
            }
            cli.program.act(|s| s.typed = "private words".into());
            blocked();
            let submit = !paste;
            let key = if submit { b"\r" } else { b"\x15" };
            viewers.send(1, next, key.to_vec(), type_keys)?;
            cli.program.act(|s| s.typed.clear());
            terminal.prints(b"redraw");
            blocked();
            let packet = writer.try_recv()?;
            assert_eq!(packet.bytes, key);
            terminal.fixture_flush(packet);
            blocked(); // Need a fresh frame after the write.
            if submit {
                cli.program.act(|s| s.mode = Mode::Working);
                blocked();
            }
            cli.program.act(|s| s.mode = Mode::Idle);
        }
        cli.stays();
        book.signal_batch(7, &ids)?;
        j.at_mail_prompt(|| book.offer(7, &ids))?;
        assert!(book.signal_batch(7, &ids).is_err());
        assert!(book.offer(7, &ids).is_err());
        assert!(writer.try_recv().is_err());
        assert!(cli.sent().is_empty());
        Ok(())
    }

    #[test]
    fn codex_sample_turn_is_fresh_even_before_the_next_badge_poll() -> Result<()> {
        use crate::cli::{ResumeRecord, profile};
        use std::io::Write;
        let cli = Cli::new(Mode::Idle);
        let j = &cli.journal;
        let home = cli.program.root.path().canonicalize()?;
        let thread = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let relative =
            std::path::PathBuf::from(format!("sessions/2026/12/30/rollout-test-{thread}.jsonl"));
        std::fs::create_dir_all(home.join(relative.parent().unwrap()))?;
        let mut log = std::fs::File::create(home.join(&relative))?;
        let emit = |log: &mut std::fs::File, kind: &str| {
            writeln!(
                log,
                "{}",
                serde_json::json!({
                    "type": "event_msg",
                    "timestamp": chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).to_rfc3339(),
                    "payload": {"type": kind, "thread_id": thread}
                })
            )
        };
        let binding =
            profile::Binding::record(&crate::local::Account::own(Provider::Codex, &home))?;
        {
            let mut state = j.state.lock().unwrap();
            state.archive.session.cli.as_mut().unwrap().provider = Provider::Codex;
            state.archive.resume = Some(ResumeRecord {
                rollout: Some(relative),
                found: true,
                ..ResumeRecord::new(thread.into(), home, binding)
            });
            assert!(j.edit_turn().is_err(), "busy must be retryable");
        }
        emit(&mut log, "task_started")?;
        emit(&mut log, "task_complete")?;
        assert!(j.edit_turn()?.is_none());
        let cached = j.state.lock().unwrap().turns.newest();
        emit(&mut log, "task_started")?;
        // The old confirmation copied this idle value. Its next status
        // poll observed a different turn, despite no intervening input.
        assert_eq!(j.state.lock().unwrap().turns.newest(), cached);
        let confirmed = j.edit_turn()?.expect("current wake turn");
        assert_ne!(confirmed.turn, cached);
        assert!(confirmed.turn.1);
        for _ in 0..3 {
            j.chat();
            assert!(j.edit_turn()?.as_ref() == Some(&confirmed));
        }
        // Both edges can occur between display polls. Even if the screen
        // stays busy, another lifecycle record must invalidate the attempt.
        emit(&mut log, "task_complete")?;
        emit(&mut log, "task_started")?;
        let newer = j.edit_turn()?.expect("new turn");
        assert_ne!(newer.lifecycle, confirmed.lifecycle);
        assert!(newer != confirmed);
        write!(log, "{{")?;
        assert!(j.edit_turn().is_err());
        Ok(())
    }

    #[test]
    fn resumed_codex_idle_is_not_a_stop_and_fresh_mail_can_be_collected() {
        let cli = Cli::new(Mode::Idle);
        cli.journal
            .state
            .lock()
            .unwrap()
            .archive
            .session
            .cli
            .as_mut()
            .unwrap()
            .provider = Provider::Codex;
        let cli = cli.restarted();
        let journal = &cli.journal;
        {
            let mut state = journal.state.lock().unwrap();
            let archive = state.archive.clone();
            state.evidence.age(std::time::Duration::from_secs(5));
            state
                .evidence
                .look(&archive, Some((togle_session::AgentStatus::Idle, true, 9)));
            assert_eq!(
                state.evidence.report(None).unwrap().event,
                crate::cli::status::Event::Interrupted
            );
        }
        assert!(put_words(&cli, "fresh", WAKE.into()));
        assert!(!journal.chat().queue.paused);
        assert!(journal.agent_can_read());
        assert!(journal.take_for_agent(&origin("fresh")));
        assert!(!journal.take_for_agent(&origin("fresh")));
        assert!(cli.sent().is_empty());
    }

    #[test]
    fn a_person_can_still_send_the_same_literal_words() {
        let cli = Cli::new(Mode::Idle);
        cli.journal.send(WAKE.to_owned(), None, None).unwrap();
        cli.until(|s| s.sent == [WAKE]);
    }

    #[test]
    fn an_unsent_reminder_survives_resume_without_replaying_any_work() {
        let cli = Cli::new(Mode::Working);
        assert!(put_words(&cli, "wake", WAKE.into()));
        let cli = cli.restarted();
        let journal = &cli.journal;
        assert!(!journal.take_from(&origin("wake"), Some(&Key::here(99))));
        journal.confirm_reminder(&origin("wake"), &Key::here(99));
        assert!(journal.chat().queue.paused);
        journal.confirm_reminder(&origin("another"), &Key::here(5));
        assert!(journal.chat().queue.paused);
        journal.confirm_reminder(&origin("wake"), &Key::here(5));
        assert!(!journal.chat().queue.paused);
        assert!(journal.take_for_agent(&origin("wake")));
        assert_eq!(journal.place(&origin("wake")), Place::Received);
        assert!(!put_words(&cli, "wake", WAKE.into()));
        assert!(put(&cli, "next"));
        cli.later(3);
        cli.until(|s| s.sent == ["Check next"]);
        assert_eq!(cli.sent(), ["Check next"]);
    }

    #[test]
    fn a_restored_keyboard_queue_does_not_lock_the_mailbox_or_replay_old_input() {
        let cli = Cli::new(Mode::Working);
        assert!(put_words(&cli, "wake", WAKE.into()));
        assert!(put(&cli, "old"));
        let cli = cli.restarted();
        let journal = &cli.journal;
        journal.confirm_reminder(&origin("wake"), &Key::here(5));
        assert!(journal.chat().queue.paused);
        assert!(journal.agent_can_read());
        assert!(journal.take_for_agent(&origin("wake")));
        assert!(!journal.take_for_agent(&origin("old")));
        assert!(
            journal
                .wait_reason(&origin("old"))
                .unwrap()
                .contains("restored")
        );
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.queued(), ["Check old"]);
    }

    #[test]
    fn a_new_stop_or_revocation_wins_over_confirmation_of_a_restored_reminder() {
        for stop in [true, false] {
            let cli = Cli::new(Mode::Working);
            assert!(put_words(&cli, "one", WAKE.into()));
            let cli = cli.restarted();
            if stop {
                cli.escape_in_terminal();
            } else {
                cli.journal.keep_back(&origin("one"));
            }
            cli.journal.confirm_reminder(&origin("one"), &Key::here(5));
            cli.later(4);
            assert!(cli.journal.chat().queue.paused);
            assert!(!cli.journal.take_for_agent(&origin("one")));
            assert!(cli.sent().is_empty());
        }
    }

    #[test]
    fn explicit_pickup_of_a_failed_reminder_cannot_send_it_or_hold_future_mail() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        assert!(put_words(&cli, "one", WAKE.into()));
        journal
            .state
            .lock()
            .unwrap()
            .hold
            .fail(&anyhow::anyhow!("private error"));
        assert!(
            journal
                .wait_reason(&origin("one"))
                .unwrap()
                .contains("Delivery failed")
        );
        assert!(journal.take_for_agent(&origin("one")));
        assert!(put(&cli, "two"));
        cli.later(2);
        cli.until(|s| s.sent == ["Check two"]);
        assert_eq!(cli.sent(), ["Check two"]);
    }

    #[test]
    fn concurrent_pickup_claims_a_quiet_reminder_exactly_once() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        assert!(put_words(&cli, "one", WAKE.into()));
        assert!(journal.due_after(2).is_none());
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let claim = || {
                start.wait();
                journal.take_for_agent(&origin("one"))
            };
            let a = scope.spawn(claim);
            let b = scope.spawn(claim);
            assert_ne!(a.join().unwrap(), b.join().unwrap());
        });
        assert!(cli.sent().is_empty());
        let cli = cli.restarted();
        assert_eq!(cli.journal.place(&origin("one")), Place::Received);
        assert!(!put_words(&cli, "one", WAKE.into()));
        assert!(cli.queued().is_empty());
    }

    #[test]
    fn a_person_stopping_an_active_turn_before_new_mail_holds_it_until_they_continue() {
        for terminal in [true, false] {
            let cli = Cli::new(Mode::Working);
            let journal = &cli.journal;
            if terminal {
                cli.escape_in_terminal();
                cli.act(|s| s.mode = Mode::Idle);
            } else {
                journal.control(TurnControl::Stop).unwrap();
                cli.until(|s| s.mode == Mode::Idle);
            }
            assert!(put(&cli, "new"));
            cli.later(5);
            assert!(cli.sent().is_empty() && journal.chat().queue.paused);
            assert!(!journal.take_for_agent(&origin("new")));
            assert!(
                journal
                    .wait_reason(&origin("new"))
                    .unwrap()
                    .contains("stopped")
            );
            journal.control(TurnControl::Send).unwrap();
            cli.until(|s| s.sent == ["Check new"]);
        }
    }

    #[test]
    fn a_new_terminal_message_resumes_mail_after_escape() {
        let cli = Cli::new(Mode::Working);
        cli.journal
            .keep_tools(Some(crate::cli::tools::Tools::scripted(
                cli.program.root.path(),
            )));
        let terminal = cli.terminal();
        assert!(put_words(&cli, "wake", WAKE.into()));
        cli.escape_in_terminal();
        cli.act(|s| s.mode = Mode::Idle);
        cli.later(3);
        assert!(cli.journal.chat().queue.paused);
        terminal.scripted_keys(b"Review the fix");
        cli.until(|s| s.typed == "Review the fix");
        cli.later(3);
        assert!(!cli.journal.take_for_agent(&origin("wake")));
        terminal.scripted_keys(b"\r");
        cli.until(|s| s.mode == Mode::Working);
        assert!(cli.journal.port.continued_after(0).is_some());
        assert!(cli.journal.direct_turn());
        cli.later(3);
        assert_eq!(cli.sent(), ["Review the fix"]);
        cli.act(|s| s.mode = Mode::Idle);
        cli.later(3);
        let chat = cli.journal.chat();
        assert!(
            !chat.queue.paused,
            "{:?} {}",
            chat.queue.note,
            cli.journal.why_it_waits()
        );
        assert!(cli.journal.take_for_agent(&origin("wake")));
        assert_eq!(cli.sent(), ["Review the fix"]);
    }

    #[test]
    fn answering_a_question_or_pressing_empty_enter_does_not_continue_stopped_mail() {
        for stop_in_chat in [false, true] {
            let cli = Cli::new(Mode::Working);
            let terminal = cli.terminal();
            let journal = &cli.journal;
            assert!(put_words(&cli, "wake", WAKE.into()));
            if stop_in_chat {
                journal.control(TurnControl::Stop).unwrap();
                cli.until(|s| s.mode == Mode::Idle);
            } else {
                cli.escape_in_terminal();
                cli.act(|s| s.mode = Mode::Idle);
            }
            cli.later(3);
            // Wait for the fixture to process the blank Enter before
            // replacing its prompt with a question.
            let revision = journal.port.activity().0;
            terminal.scripted_keys(b"\r");
            cli.until(|_| journal.port.activity().0 >= revision + 2);
            assert!(!journal.agent_can_read());
            cli.act(|s| s.mode = Mode::Asking);
            cli.later(5);
            assert!(cli.sent().is_empty());
            terminal.scripted_keys(b"\r");
            cli.until(|s| s.sent == ["an answer"]);
            cli.act(|s| s.mode = Mode::Idle);
            cli.later(4);
            assert!(journal.chat().queue.paused);
            assert!(!journal.take_for_agent(&origin("wake")));
            terminal.scripted_keys(b"Run the tests");
            cli.until(|s| s.typed == "Run the tests");
            terminal.scripted_keys(b"\r");
            cli.program.until(|s| s.mode == Mode::Working);
            // No queue worker or viewer needs to run first.
            assert!(journal.take_for_agent(&origin("wake")));
            assert!(!journal.take_for_agent(&origin("wake")));
            cli.act(|s| s.mode = Mode::Idle);
            cli.later(4);
            assert_eq!(cli.sent(), ["an answer", "Run the tests"]);
        }
    }

    #[test]
    fn a_later_escape_still_wins_and_continue_is_not_forgotten() {
        let cli = Cli::new(Mode::Working);
        cli.journal
            .keep_tools(Some(crate::cli::tools::Tools::scripted(
                cli.program.root.path(),
            )));
        let terminal = cli.terminal();
        let journal = &cli.journal;
        assert!(put_words(&cli, "first", WAKE.into()));
        cli.escape_in_terminal();
        cli.act(|s| s.mode = Mode::Idle);
        cli.later(3);
        terminal.scripted_keys(b"Check the branch");
        cli.until(|s| s.typed == "Check the branch");
        terminal.scripted_keys(b"\r");
        cli.program.until(|s| s.mode == Mode::Working);
        cli.escape_in_terminal();
        cli.act(|s| s.mode = Mode::Idle);
        cli.later(3);
        assert!(!journal.take_for_agent(&origin("first")));
        assert_eq!(cli.sent(), ["Check the branch"]);
        for control in [TurnControl::Send, TurnControl::StopAndSend] {
            assert!(journal.control(control).is_err());
            assert!(!journal.take_for_agent(&origin("first")));
        }
        terminal.scripted_keys(b"Continue review");
        cli.until(|s| s.typed == "Continue review");
        terminal.scripted_keys(b"\r");
        cli.until(|s| s.sent == ["Check the branch", "Continue review"]);
        assert!(journal.take_for_agent(&origin("first")));
        assert!(put_words(&cli, "next", WAKE.into()));
        assert!(journal.take_for_agent(&origin("next")));
    }

    #[test]
    fn chat_or_terminal_resumes_future_mail_even_if_nothing_was_queued() {
        for in_terminal in [false, true] {
            let cli = Cli::new(Mode::Working);
            let journal = &cli.journal;
            cli.escape_in_terminal();
            cli.act(|s| s.mode = Mode::Idle);
            assert!(!journal.agent_can_read());
            if in_terminal {
                let terminal = cli.terminal();
                terminal.scripted_keys(b"Start again");
                cli.until(|s| s.typed == "Start again");
                assert!(!journal.agent_can_read());
                terminal.scripted_keys(b"\r");
            } else {
                journal.send("Start again".into(), None, None).unwrap();
            }
            cli.until(|s| s.sent == ["Start again"]);
            cli.act(|s| s.mode = Mode::Idle);
            assert!(journal.agent_can_read());
            assert!(put_words(&cli, "next", WAKE.into()));
            assert!(journal.take_for_agent(&origin("next")));
        }
    }

    #[test]
    fn a_terminal_message_does_not_replay_human_work_or_an_unverified_reminder() {
        for restored in [false, true] {
            let cli = Cli::new(Mode::Working);
            assert!(put_words(&cli, "wake", WAKE.into()));
            let cli = if restored {
                cli.restarted()
            } else {
                cli.journal
                    .send_or_wait("Hold this".into(), None, None, false)
                    .unwrap();
                cli
            };
            let terminal = cli.terminal();
            cli.escape_in_terminal();
            cli.act(|s| s.mode = Mode::Idle);
            cli.later(3);
            terminal.scripted_keys(b"A different task");
            cli.until(|s| s.typed == "A different task");
            terminal.scripted_keys(b"\r");
            cli.until(|s| s.mode == Mode::Working);
            cli.act(|s| s.mode = Mode::Idle);
            cli.later(5);
            assert!(cli.journal.chat().queue.paused);
            assert_eq!(cli.sent(), ["A different task"]);
            if !restored {
                assert_eq!(cli.queued(), ["Hold this", WAKE]);
                assert!(!cli.journal.take_for_agent(&origin("wake")));
            }
        }
    }

    fn follow_up() -> togle_session::Frame {
        use crate::cli::scripted::screen;
        use togle_session::CellStyle;
        let mut follow_up = screen(
            "● Done.\n──────────────────\n❯ Continue now\n──────────────────\n  ? for shortcuts",
        );
        follow_up.cursor = Some((2, 2));
        for cell in &mut follow_up.rows[2][2..] {
            cell.style.flags = CellStyle::FAINT;
        }
        follow_up
    }

    fn after_first() -> Cli {
        let cli = Cli::new(Mode::Idle);
        assert!(put(&cli, "first"));
        cli.later(2);
        cli.until(|s| s.sent == ["Check first"]);
        cli.program.act(|s| s.mode = Mode::Idle);
        cli
    }

    fn quiet_claude(frame: togle_session::Frame, answered: bool) -> Cli {
        use crate::cli::{
            prompt::Prompt,
            status::{Event, Report},
            tools::Tools,
        };
        let cli = Cli::new(Mode::Idle);
        let j = &cli.journal;
        j.keep_tools(Some(Tools::scripted(cli.program.root.path())));
        // Refresh the revision as well as the picture. No prior host Enter.
        cli.program.act(|_| {});
        *cli.program.hold() = frame;
        cli.stays();
        if answered {
            j.state.lock().unwrap().activity.observe(
                Prompt::Unknown,
                false,
                true,
                Some(Report {
                    event: Event::Answer,
                    at: 0,
                    position: 1,
                }),
                0,
            );
        }
        cli
    }

    #[test]
    fn quiet_claude_suggestion_can_wake_but_cannot_authorize_input_or_update() -> Result<()> {
        let cli = quiet_claude(follow_up(), true);
        let j = &cli.journal;
        assert!(!j.port.last_input_was_host_enter());
        assert!(j.check_update_idle().is_err());
        let mut woke = false;
        j.simulate_personal_turn();
        j.at_mail_prompt(|| {
            woke = true;
            Ok(())
        })?;
        assert!(woke);
        assert!(!j.direct_turn());
        assert!(j.check_update_idle().is_err());
        let saved = j.draft("Unsent".into(), None, 0)?;
        j.at_mail_prompt(|| Ok(()))?;
        assert_eq!(j.chat().draft.text, "Unsent");
        assert!(j.check_update_idle().is_err());
        j.draft(String::new(), None, saved.version)?;
        let ready = j.mail_revision().unwrap();
        cli.terminal().scripted_keys(b"my own input");
        assert!(
            j.port
                .at_idle_prompt(ready, || panic!("stale revision"))
                .is_err()
        );
        assert!(j.at_mail_prompt(|| panic!("viewer input")).is_err());
        assert!(cli.sent().is_empty());
        Ok(())
    }

    #[test]
    fn quiet_claude_requires_an_answer_and_a_complete_unambiguous_hint() {
        use crate::cli::scripted::screen;
        for case in [
            "no answer",
            "not a hint",
            "partly dim",
            "no cursor",
            "wrong column",
            "unfinished redraw",
            "approval",
            "auth",
            "password",
            "working",
        ] {
            let mut frame = follow_up();
            match case {
                "no answer" => {}
                "not a hint" => frame.rows[2].iter_mut().for_each(|c| c.style.flags = 0),
                "partly dim" => frame.rows[2][4].style.flags = 0,
                "no cursor" => frame.cursor = None,
                "wrong column" => frame.cursor = Some((4, 2)),
                "unfinished redraw" => frame.rows.truncate(4),
                "approval" => frame.rows[4] = screen("Enter to confirm").rows.remove(0),
                "auth" => frame.rows[0] = screen("Approve in your browser").rows.remove(0),
                "password" => frame.rows[0] = screen("Password:").rows.remove(0),
                "working" => frame.rows[4] = screen("  esc to interrupt").rows.remove(0),
                _ => unreachable!(),
            }
            let cli = quiet_claude(frame, case != "no answer");
            assert!(
                cli.journal
                    .at_mail_prompt(|| panic!("woke during {case}"))
                    .is_err()
            );
            assert!(cli.sent().is_empty(), "{case}");
        }
    }

    #[test]
    fn a_second_claude_wake_replaces_a_faint_follow_up_only_at_a_clear_prompt() {
        let cli = after_first();
        *cli.program.hold() = follow_up();
        cli.stays();
        assert!(put(&cli, "second"));
        cli.later(2);
        assert_eq!(cli.journal.place(&origin("second")), Place::Received);
        cli.until(|s| s.sent.len() == 2);
        assert_eq!(cli.sent(), ["Check first", "Check second"]);
    }

    #[test]
    fn a_previous_wake_does_not_authorize_writing_into_an_ambiguous_editor() {
        use crate::cli::scripted::screen;
        for case in [
            "draft",
            "partly dim",
            "missing cursor",
            "wrong column",
            "Home",
            "approval",
            "password",
            "merged",
        ] {
            let cli = after_first();
            let mut frame = follow_up();
            match case {
                "draft" => frame.rows[2].iter_mut().for_each(|c| c.style.flags = 0),
                "partly dim" => frame.rows[2][3].style.flags = 0,
                "missing cursor" => frame.cursor = None,
                "wrong column" => frame.cursor = Some((4, 2)),
                "Home" => {
                    let port = &cli.journal.port;
                    assert!(
                        port.paste_if_current(port.activity().0, b"\x1b[H".to_vec())
                            .unwrap()
                    );
                    cli.program.until(|s| !s.typed.is_empty());
                    cli.program.act(|s| s.typed.clear());
                }
                "approval" => frame.rows[4] = screen("Enter to confirm").rows.remove(0),
                "password" => frame.rows[0] = screen("Password:").rows.remove(0),
                // The CLI inserted a suggestion into the incoming paste.
                // Even after a safe first key this must never get Enter.
                "merged" => cli.program.act(|s| s.typed = "Continue now".into()),
                _ => unreachable!(),
            }
            *cli.program.hold() = frame;
            cli.stays();
            assert!(put(&cli, "second"));
            cli.later(3);
            cli.later(3);
            assert_eq!(cli.sent(), ["Check first"], "{case}");
            if case == "merged" {
                assert_eq!(cli.journal.place(&origin("second")), Place::Unknown);
                assert!(!cli.journal.take_for_agent(&origin("second")));
            } else {
                assert!(cli.see(|s| s.typed.is_empty()), "{case}");
                assert!(cli.journal.take_for_agent(&origin("second")), "{case}");
            }
        }
    }

    #[test]
    fn an_idle_claude_with_a_missed_frame_recovers_without_a_viewer() {
        use crate::cli::{
            prompt::Prompt,
            scripted::screen,
            status::{Event, Report},
        };
        let cli = Cli::new(Mode::Idle);
        // A partial final redraw was cached just after the last answer.
        cli.program.act(|_| {});
        let complete = cli.program.hold().clone();
        *cli.program.hold() = screen("● Done.\nRedrawing…");
        cli.stays();
        let journal = &cli.journal;
        {
            let mut state = journal.state.lock().unwrap();
            state.activity.observe(
                Prompt::Unknown,
                false,
                true,
                Some(Report {
                    event: Event::Answer,
                    at: 0,
                    position: 1,
                }),
                0,
            );
        }
        assert_eq!(
            journal.live().agent_status,
            Some(togle_session::AgentStatus::Ready)
        );
        for id in ["first", "second", "third"] {
            assert!(put(&cli, id));
        }
        cli.later(5);
        assert!(cli.sent().is_empty());
        let why = journal.wait_reason(&origin("first")).unwrap();
        assert!(why.contains("empty terminal prompt"));
        assert_eq!(journal.chat().queue.note.as_deref(), Some(why));
        assert!(
            journal
                .wait_reason(&origin("second"))
                .unwrap()
                .contains("earlier")
        );
        // No additional bytes arrive, so the terminal revision stays fixed.
        *cli.program.hold() = complete;
        cli.later(5);
        assert!(cli.sent().is_empty(), "a fresh screen still has to settle");
        for count in 1..=3 {
            cli.later(2);
            cli.until(|s| s.sent.len() == count);
            cli.act(|s| s.mode = Mode::Idle);
        }
        assert_eq!(cli.sent(), ["Check first", "Check second", "Check third"]);
        assert_eq!(journal.wait_reason(&origin("first")), None);
    }

    #[test]
    fn partner_delivery_never_steers_a_turn_or_overwrites_a_draft() {
        let cli = Cli::new(Mode::Working);
        assert!(put(&cli, "a"));
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("turn to finish")
        );
        cli.act(|s| s.mode = Mode::Asking);
        cli.later(5);
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("approval")
        );
        cli.act(|s| {
            s.mode = Mode::Idle;
            s.typed = "still writing".into();
        });
        cli.later(5);
        assert!(
            cli.journal
                .wait_reason(&origin("a"))
                .unwrap()
                .contains("draft")
        );
        assert!(cli.see(|s| s.sent.is_empty() && s.typed == "still writing"));
        cli.act(|s| s.typed.clear());
        let draft = cli.journal.draft("From Chat".into(), None, 0).unwrap();
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.chat().draft.text, "From Chat");
        cli.journal.draft("".into(), None, draft.version).unwrap();
        cli.later(2);
        cli.until(|s| s.sent == ["Check a"]);
    }

    #[test]
    fn an_explicit_tool_call_can_read_while_working_but_never_skips_a_person() {
        let cli = Cli::new(Mode::Working);
        let journal = &cli.journal;
        assert!(put(&cli, "a"));
        assert!(journal.agent_can_read());
        {
            let _busy = journal.state.lock().unwrap();
            assert!(!journal.agent_can_read());
        }
        assert!(journal.take_for_agent(&origin("a")));
        cli.act(|s| s.mode = Mode::Asking);
        journal
            .send_or_wait("Me first".into(), None, None, false)
            .unwrap();
        assert!(put(&cli, "b"));
        assert!(!journal.agent_can_read());
        assert!(!journal.take_for_agent(&origin("b")));
        journal.control(TurnControl::RemoveAll).unwrap();
        assert!(journal.agent_can_read());
        cli.escape_in_terminal();
        assert!(!journal.agent_can_read());
        cli.end();
        assert!(!journal.agent_can_read());
    }

    #[test]
    fn a_tool_pickup_beats_a_reserved_terminal_write_and_survives_retries() {
        let cli = Cli::new(Mode::Idle);
        assert!(put(&cli, "a"));
        assert!(put(&cli, "a"));
        assert!(put(&cli, "b"));
        assert_eq!(cli.queued(), ["Check a", "Check b"]);
        let message = cli.journal.chat().queued[0].id;
        assert!(cli.journal.control(TurnControl::Edit { message }).is_err());
        assert!(cli.journal.chat().draft.text.is_empty());
        let due = cli.journal.due_after(2).expect("first message reserved");
        assert!(!cli.journal.take_for_agent(&origin("b")));
        assert!(cli.journal.take_for_agent(&origin("a")));
        assert!(!cli.journal.take_for_agent(&origin("a")));
        due.release();
        assert!(!put(&cli, "a"));
        assert_eq!(cli.journal.place(&origin("a")), Place::Received);
        assert_eq!(cli.queued(), ["Check b"]);
        assert!(
            cli.sent().is_empty(),
            "the reservation cannot send a different row"
        );
        cli.later(2);
        cli.until(|s| s.sent == ["Check b"]);
        assert!(!cli.journal.take_for_agent(&origin("b")));
        assert!(!put(&cli, "b"));
        let cli = cli.restarted();
        assert!(!put(&cli, "a") && !put(&cli, "b"));
        assert!(cli.queued().is_empty());
    }

    #[test]
    fn a_person_may_act_after_reservation_and_before_the_first_key() {
        for act in [
            "interrupt",
            "draft",
            "approval",
            "submit",
            "stop",
            "cancel",
            "revoke",
        ] {
            let cli = Cli::new(Mode::Idle);
            assert!(put(&cli, "a"));
            let journal = &cli.journal;
            let due = journal.due_after(2).unwrap();
            match act {
                "interrupt" => cli.escape_in_terminal(),
                "draft" => cli.program.act(|s| s.typed = "please keep this".into()),
                "approval" => cli.program.act(|s| s.mode = Mode::Asking),
                "submit" => journal
                    .send_or_wait("Me first".into(), None, None, false)
                    .unwrap(),
                "stop" => journal
                    .state
                    .lock()
                    .unwrap()
                    .hold
                    .wait_for_person(journal.port.entered()),
                "cancel" => assert!(journal.take_back(&origin("a"))),
                "revoke" => journal.keep_back(&origin("a")),
                _ => unreachable!(),
            }
            due.release();
            assert!(cli.sent().is_empty(), "{act}");
            match act {
                "submit" => {
                    assert!(!journal.take_for_agent(&origin("a")));
                    cli.later(2);
                    cli.until(|s| s.sent == ["Me first"]);
                    assert_eq!(cli.queued(), ["Check a"]);
                }
                "interrupt" | "stop" | "revoke" => {
                    assert!(!journal.take_for_agent(&origin("a")));
                    assert_eq!(journal.place(&origin("a")), Place::Waits);
                }
                "draft" => assert!(cli.see(|s| s.typed == "please keep this")),
                "cancel" => assert_eq!(journal.place(&origin("a")), Place::Unknown),
                _ => assert_eq!(cli.queued(), ["Check a"]),
            }
        }
    }

    #[test]
    fn an_approval_opening_during_a_wake_gets_no_enter_and_no_replay() {
        let cli = Cli::new(Mode::Idle);
        cli.act(|script| script.asks_next = true);
        assert!(put(&cli, "a"));
        cli.later(2);
        cli.until(|s| s.mode == Mode::Asking);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.place(&origin("a")), Place::Unknown);
        assert!(!cli.journal.take_for_agent(&origin("a")));
        assert!(cli.journal.agent_can_read(), "the mailbox is independent");
        assert_eq!(cli.journal.chat().queued[0].state, Delivery::Unconfirmed);
        cli.act(|s| {
            s.mode = Mode::Idle;
            s.typed.clear();
        });
        cli.later(3);
        assert!(cli.sent().is_empty());
    }

    #[test]
    fn a_crash_after_reserving_the_write_never_replays_an_unconfirmed_message() {
        let cli = Cli::new(Mode::Idle);
        assert!(put(&cli, "a"));
        cli.journal.state.lock().unwrap().archive.queue[0].state = Delivery::Unconfirmed;
        let cli = cli.restarted();
        assert_eq!(cli.journal.place(&origin("a")), Place::Unknown);
        assert!(!cli.journal.take_for_agent(&origin("a")));
        assert!(
            cli.journal
                .take_from_session(
                    Vec::new(),
                    "Check a".into(),
                    origin("a"),
                    letter("Reviewer").from,
                )
                .is_err()
        );
        cli.later(10);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.chat().queued[0].state, Delivery::Unconfirmed);
    }

    #[test]
    fn a_message_of_an_agent_goes_in_alone() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        journal
            .ask("First from an agent".into(), origin("a"), Vec::new())
            .unwrap();
        journal
            .reply(
                "From the person".into(),
                None,
                PairedReply {
                    device: "phone".into(),
                    ..origin("b")
                },
                None,
            )
            .unwrap();
        journal
            .ask("Second from an agent".into(), origin("c"), Vec::new())
            .unwrap();
        assert_eq!(journal.place(&origin("a")), Place::Waits);
        assert_eq!(journal.place(&origin("x")), Place::Unknown);
        for sent in 1..=3 {
            cli.act(|script| script.mode = Mode::Idle);
            cli.later(5);
            cli.until(|script| script.sent.len() == sent);
        }
        assert_eq!(
            cli.sent(),
            [
                "From the person",
                "First from an agent",
                "Second from an agent"
            ]
        );
        assert_eq!(journal.place(&origin("a")), Place::Received);
    }

    /// The row with its sender is on the disk before a key is typed. A host
    /// that ends in between knows who wrote it and never sends it twice.
    #[test]
    fn nothing_is_typed_before_the_sender_is_saved() {
        let cli = Cli::new(Mode::Asking);
        cli.stays();
        let file = cli.program.root.path().join("7.json");
        let aside = file.with_extension("aside");
        let blocked = |on: bool| {
            if on {
                std::fs::rename(&file, &aside).unwrap();
                std::fs::create_dir(&file).unwrap();
            } else {
                std::fs::remove_dir(&file).unwrap();
                std::fs::rename(&aside, &file).unwrap();
            }
        };
        let saved = || {
            let words = std::fs::read(&file).unwrap();
            let archive: crate::cli::Archive = serde_json::from_slice(&words).unwrap();
            let row = archive.queue.first()?;
            Some((row.text.clone(), row.sender.clone()?.title))
        };
        let sender = letter("Release notes").from;
        let first = |words: &str| Some((words.to_owned(), "Release notes".to_owned()));

        // It waits, and its row has the sender.
        let words = "Is the export ready?";
        cli.journal
            .take_from_session(Vec::new(), words.into(), origin("a"), sender.clone())
            .unwrap();
        assert_eq!(saved(), first(words));
        // Its turn comes while nothing can be saved.
        blocked(true);
        cli.act(|script| script.mode = Mode::Idle);
        cli.stays();
        cli.later(5);
        assert!(cli.see(|script| script.typed.is_empty() && script.sent.is_empty()));
        blocked(false);
        assert_eq!(saved(), first(words));

        // The same for an agent that could take it at once.
        let cli = Cli::new(Mode::Idle);
        cli.stays();
        let file = cli.program.root.path().join("7.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        let taken = cli
            .journal
            .take_from_session(Vec::new(), words.into(), origin("b"), sender);
        assert!(taken.is_err());
        cli.later(5);
        assert!(cli.see(|script| script.typed.is_empty() && script.sent.is_empty()));
    }

    #[test]
    fn a_message_that_waits_can_be_taken_back_and_a_read_one_cannot() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        journal
            .ask("Never mind".into(), origin("a"), Vec::new())
            .unwrap();
        assert!(!journal.take_back(&origin("b")));
        assert!(journal.take_back(&origin("a")));
        assert!(!journal.take_back(&origin("a")));
        cli.act(|script| script.mode = Mode::Idle);
        cli.later(5);
        assert!(cli.sent().is_empty());
        journal
            .ask("Go on".into(), origin("c"), Vec::new())
            .unwrap();
        cli.later(2);
        cli.until(|script| script.sent.len() == 1);
        assert!(!journal.take_back(&origin("c")));
    }

    /// The computer of the other session lost its access. Its words stay
    /// here until the host takes them back, also when the access is there
    /// again.
    #[test]
    fn a_message_of_a_computer_without_access_is_only_taken_back() {
        let cli = Cli::new(Mode::Asking);
        let journal = &cli.journal;
        let take = |computer: &str, request: &str, words: &str| {
            let device = FromDevice {
                device: computer.into(),
                membership: 1,
            };
            let sender = letter("Release notes").from;
            let waits =
                journal.take_from_session(vec![device], words.into(), origin(request), sender);
            assert!(waits.unwrap());
        };
        take("laptop", "a", "Delete the old export");
        take("studio", "b", "Read the report");
        assert_eq!(journal.place(&origin("a")), Place::Waits);
        cli.program
            .act(|script| script.lost = vec!["laptop".into()]);
        cli.act(|script| script.mode = Mode::Idle);
        cli.later(2);
        cli.until(|script| script.sent == ["Read the report"]);
        assert_eq!(journal.place(&origin("a")), Place::Withheld);
        cli.program.act(|script| script.lost.clear());
        cli.later(5);
        assert_eq!(cli.sent(), ["Read the report"]);
        assert_eq!(journal.place(&origin("a")), Place::Withheld);
        assert!(journal.take_back(&origin("a")));
        assert_eq!(journal.place(&origin("a")), Place::Unknown);
    }

    #[test]
    fn an_agent_does_not_let_a_queue_go_on_that_a_person_stopped() {
        let cli = Cli::new(Mode::Asking);
        cli.journal
            .ask("Wait for me".into(), origin("a"), Vec::new())
            .unwrap();
        // The host starts again, and what waited needs a person.
        let cli = cli.restarted();
        cli.journal
            .ask("And this".into(), origin("b"), Vec::new())
            .unwrap();
        cli.later(5);
        assert!(cli.sent().is_empty());
        assert_eq!(cli.journal.place(&origin("b")), Place::Waits);
        cli.journal.control(TurnControl::Send).unwrap();
        cli.until(|script| script.sent.len() == 1);
        assert_eq!(cli.sent(), ["Wait for me"]);
    }

    /// The record of the CLI has only the words. Its row keeps the sender.
    #[test]
    fn progress_names_the_session_that_wrote_a_message() {
        let cli = Cli::new(Mode::Idle);
        let journal = &cli.journal;
        let letter = letter("Fix answers in the FAQ");
        let words = with_header(&letter, true);
        let from = letter.from.clone();
        journal
            .take_from_session(Vec::new(), words.clone(), origin(&letter.id), from)
            .unwrap();
        cli.later(2);
        cli.until(|script| script.sent.len() == 1);
        assert_eq!(cli.sent(), [words.as_str()]);
        cli.recorded();
        says(&cli, "older", true, &words);
        says(&cli, "own", true, "Go on");
        let all = journal.progress(None).unwrap();
        let from: Vec<_> = all.entries.iter().map(|line| line.from.clone()).collect();
        assert_eq!(from, [Speaker::Session, Speaker::Session, Speaker::Person]);
        assert_eq!(
            all.entries[0].text,
            "“Fix answers in the FAQ” (Codex on Studio PC): Is the export ready?"
        );
        assert!(all.entries[1].text.starts_with("From another session: "));
    }

    #[test]
    fn progress_comes_after_the_cursor_and_hides_credentials() {
        let cli = Cli::new(Mode::Idle);
        says(&cli, "one", true, "Fix the export");
        says(&cli, "two", false, "I read the\tcode.\x1b");
        says(&cli, "three", true, "My password: hunter2");
        says(&cli, "four", false, &"a".repeat(Progress::LINE + 5));
        let all = cli.journal.progress(None).unwrap();
        assert!(!all.skipped);
        let ids: Vec<_> = all.entries.iter().map(|line| line.id.as_str()).collect();
        assert_eq!(ids, ["one", "two", "three", "four"]);
        assert_eq!(all.entries[0].from, Speaker::Person);
        assert_eq!(all.entries[1].text, "I read the    code.");
        assert_eq!(all.entries[2].text, "[redacted]");
        assert!(all.entries[3].cut);
        assert_eq!(all.cursor.as_deref(), Some("four"));
        let rest = cli.journal.progress(Some("two")).unwrap();
        assert_eq!(rest.entries.len(), 2);
        assert!(!rest.skipped);
        let none = cli.journal.progress(Some("four")).unwrap();
        assert!(none.entries.is_empty() && !none.skipped);
        let lost = cli.journal.progress(Some("gone")).unwrap();
        assert!(lost.skipped && lost.entries.len() == 4);
    }

    #[test]
    fn progress_has_a_limit_and_keeps_the_newest() {
        let cli = Cli::new(Mode::Idle);
        for at in 0..Progress::ENTRIES + 5 {
            says(&cli, &format!("row-{at}"), false, "A step");
        }
        let all = cli.journal.progress(None).unwrap();
        assert!(all.skipped);
        assert_eq!(all.entries.len(), Progress::ENTRIES);
        assert_eq!(all.entries[0].id, "row-5");
        let after = cli.journal.progress(Some("row-0")).unwrap();
        assert!(after.skipped, "Four entries are missing.");
        assert_eq!(after.entries.last().unwrap().id, "row-34");
    }
}
