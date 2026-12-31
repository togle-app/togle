//! Drafts are saved before any PTY input is attempted. Never retry a paste
//! automatically after an ambiguous write or a host restart.
use super::*;
use togle_session::{FromDevice, PairedQueue};

/// The terminal changed before anything was typed. It is safe to try again.
#[derive(Debug)]
pub(super) struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The terminal changed. Check the prompt before sending again.")
    }
}

impl std::error::Error for Changed {}

/// Something was typed, and nobody knows whether the agent has the message.
/// It says why. Only a person who looked at the terminal may send it again.
#[derive(Debug)]
pub(crate) struct Typed(String);

#[cfg(test)]
impl From<&str> for Typed {
    fn from(why: &str) -> Self {
        Self(why.into())
    }
}

impl std::fmt::Display for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Typed {}

/// When a message may go in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// At the CLI's empty prompt now, or not at all.
    Now,
    /// As soon as the CLI takes words. It waits until then.
    Possible,
    /// After the turn that is about to be stopped.
    Later,
    /// Join the exact Codex turn that asked this question. Never queue it.
    Question(u64),
}

struct Reply {
    text: String,
    quote: Option<togle_session::Quote>,
    /// The draft this message comes from, if a window sends its own draft.
    version: Option<u64>,
    origin: Option<PairedReply>,
    /// They need their right until the agent has it.
    devices: Vec<FromDevice>,
    /// Another session wrote it.
    sender: Option<Box<togle_session::collab::Party>>,
    asset: Option<(String, String)>,
}

impl Reply {
    fn new(text: String) -> Self {
        Self {
            text,
            quote: None,
            version: None,
            origin: None,
            devices: Vec::new(),
            sender: None,
            asset: None,
        }
    }
}

impl Journal {
    pub(super) fn answer_codex(&self, state: &mut State, request: u64, text: String) -> Result<()> {
        self.submit(state, Reply::new(text), When::Question(request))
            .map(|_| ())
    }

    pub fn draft(
        &self,
        text: String,
        quote: Option<togle_session::Quote>,
        version: u64,
    ) -> Result<Draft> {
        ensure!(text.len() <= 16_000, "Draft is too long");
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.archive.draft.version == version,
            "The draft changed in another window"
        );
        let mut next = state.archive.clone();
        next.draft.text = text;
        next.draft.quote = quote;
        next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        state.replace(next)?;
        Ok(state.archive.draft.clone())
    }

    pub fn remove_image(&self, image: u64, version: u64) -> Result<Draft> {
        let mut state = self.state.lock().unwrap();
        ensure!(
            state.archive.draft.version == version,
            "The draft changed in another window"
        );
        let mut next = state.archive.clone();
        let index = next
            .draft
            .images
            .iter()
            .position(|row| row.id == image)
            .context("This image is no longer attached")?;
        let removed = next.draft.images.remove(index);
        let discard = if removed.copied {
            None
        } else {
            next.asset(image).ok()
        };
        next.native_images.remove(&image);
        next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        state.replace(next)?;
        if let Some(path) = discard {
            let _ = fs::remove_file(path);
        }
        Ok(state.archive.draft.clone())
    }

    /// Sends now, or fails without typing anything.
    pub fn send(
        &self,
        text: String,
        version: Option<u64>,
        quote: Option<togle_session::Quote>,
    ) -> Result<()> {
        self.send_from(text, quote, version, None, None)
    }

    /// Sends a message from Chat, or keeps it until the agent can read it.
    /// With `interrupt` the turn that runs ends first and this message goes
    /// in before the others that wait.
    pub fn send_or_wait(
        &self,
        text: String,
        version: Option<u64>,
        quote: Option<togle_session::Quote>,
        interrupt: bool,
    ) -> Result<()> {
        let reply = Reply {
            quote,
            version,
            ..Reply::new(text)
        };
        self.send_later(reply, interrupt)
    }

    /// The same for paired devices. They need their right until it goes in.
    pub(crate) fn send_for(
        &self,
        devices: Vec<FromDevice>,
        text: String,
        interrupt: bool,
    ) -> Result<()> {
        let reply = Reply {
            devices,
            ..Reply::new(text)
        };
        self.send_later(reply, interrupt)
    }

    fn send_later(&self, reply: Reply, interrupt: bool) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let interrupt = interrupt && !state.status(&self.port).1.rests();
        let how = if interrupt {
            When::Later
        } else {
            When::Possible
        };
        let waits = self.submit(&mut state, reply, how)?;
        if interrupt && let Some(message) = waits {
            // Nothing stops before the message itself is known to be good.
            state.hold.go_first(message);
            if let Err(error) = self.stop(&mut state) {
                state.hold.fail(&error);
                return Err(error);
            }
        }
        Ok(())
    }

    #[cfg(feature = "reach-setup")]
    pub fn send_paired(
        &self,
        text: String,
        quote: Option<togle_session::Quote>,
        origin: PairedReply,
    ) -> Result<()> {
        self.send_from(text, quote, None, Some(origin), None)
    }

    /// Whether a reply from another device waits for the agent. `None` when
    /// this agent has no record of it, or only an uncertain one.
    #[cfg(any(feature = "geni-api", feature = "reach-setup"))]
    pub(crate) fn waits(&self, origin: &PairedReply) -> Option<bool> {
        let state = self.state.lock().unwrap();
        let archive = &state.archive;
        let mut queue = archive.queue.iter();
        let waits = queue
            .any(|row| (row.waits() || row.apart) && row.paired_reply.as_ref() == Some(origin));
        let mut delivered = archive.delivered_replies.iter();
        let has = waits || delivered.any(|reply| reply.origin == *origin);
        has.then_some(waits)
    }

    /// A reply from another device. True if it waits for the agent.
    #[cfg(any(feature = "geni-api", feature = "reach-setup"))]
    pub(crate) fn reply(
        &self,
        text: String,
        quote: Option<togle_session::Quote>,
        origin: PairedReply,
        asset: Option<(String, String)>,
    ) -> Result<bool> {
        self.take_from_elsewhere(Reply {
            quote,
            origin: Some(origin),
            asset,
            ..Reply::new(text)
        })
    }

    /// The same for everyone behind it. They need their right until the agent
    /// has it.
    #[cfg(any(feature = "geni-api", feature = "reach-setup"))]
    pub(super) fn reply_for(
        &self,
        devices: Vec<FromDevice>,
        text: String,
        origin: PairedReply,
    ) -> Result<bool> {
        self.take_from_elsewhere(Reply {
            origin: Some(origin),
            devices,
            ..Reply::new(text)
        })
    }

    /// A message that another session wrote. True if it waits for the agent.
    /// The computer of that session needs its right until the agent has it.
    #[cfg(any(feature = "geni-api", feature = "reach-setup"))]
    pub(crate) fn take_from_session(
        &self,
        devices: Vec<FromDevice>,
        text: String,
        origin: PairedReply,
        sender: togle_session::collab::Party,
    ) -> Result<bool> {
        self.take_from_elsewhere(Reply {
            origin: Some(origin),
            devices,
            sender: Some(Box::new(sender)),
            ..Reply::new(text)
        })
    }

    #[cfg(any(feature = "geni-api", feature = "reach-setup"))]
    fn take_from_elsewhere(&self, reply: Reply) -> Result<bool> {
        let mut state = self.state.lock().unwrap();
        self.submit(&mut state, reply, When::Possible)
            .map(|waits| waits.is_some())
    }

    /// The first words of a session. `sender` is the one whose agent started
    /// it, and the devices behind it need their right until they go in.
    pub(crate) fn begin(
        &self,
        devices: Vec<FromDevice>,
        text: String,
        version: Option<u64>,
        sender: Option<togle_session::collab::Party>,
    ) -> Result<()> {
        let reply = Reply {
            version,
            devices,
            sender: sender.map(Box::new),
            ..Reply::new(text)
        };
        self.send_later(reply, false)
    }

    pub(super) fn send_from(
        &self,
        text: String,
        quote: Option<togle_session::Quote>,
        version: Option<u64>,
        origin: Option<PairedReply>,
        asset: Option<(String, String)>,
    ) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let reply = Reply {
            quote,
            version,
            origin,
            asset,
            ..Reply::new(text)
        };
        self.submit(&mut state, reply, When::Now).map(|_| ())
    }

    /// Returns the message's number if it waits.
    fn submit(&self, state: &mut State, reply: Reply, when: When) -> Result<Option<u64>> {
        let Reply {
            text,
            quote,
            version,
            origin,
            devices,
            sender,
            asset,
        } = reply;
        ensure!(
            matches!(when, When::Question(_)) || togle_session::quote::fits_reply(&text),
            "Enter a message up to 4,000 characters"
        );
        // Check the actual reply first. Prepending a quotation must never
        // turn a command or an empty message into a valid CLI chat input.
        prompt::validate_reply(&text)?;
        ensure!(
            quote.is_none() || !text.trim().is_empty(),
            "Enter a reply to the quote"
        );
        let by_session = origin
            .as_ref()
            .is_some_and(|origin| origin.device == togle_session::collab::SENDER);
        if by_session && let Some(origin) = &origin {
            // A sender retry races tool pickup and the terminal queue. The
            // origin, not the text, identifies this exact message.
            if let Some(row) = state
                .archive
                .queue
                .iter()
                .find(|row| row.paired_reply.as_ref() == Some(origin))
            {
                if row.state == Delivery::Unconfirmed {
                    return Err(Typed(
                        "Check the terminal before sending this message again.".into(),
                    )
                    .into());
                }
                ensure!(!row.withheld, "This message was withdrawn.");
                return Ok(Some(row.id));
            }
            if state
                .archive
                .delivered_replies
                .iter()
                .any(|row| row.origin == *origin)
            {
                return Ok(None);
            }
        }
        // The partner call only puts the words into the mailbox. The queue
        // worker reads the editor later, outside the host's session table.
        let status = if by_session {
            state.status
        } else {
            state.status(&self.port).1
        };
        ensure!(
            !self.port.ended() && (when != When::Now || status == prompt::Prompt::Ready),
            "Open Terminal and check the current CLI prompt first"
        );
        let old = state.archive.clone();
        let mut next = old.clone();
        let images = if let Some(version) = version {
            ensure!(
                version == next.draft.version
                    && text == next.draft.text
                    && quote == next.draft.quote,
                "The draft changed in another window"
            );
            ensure!(
                !next.draft.images.iter().any(|image| image.copied),
                "Save and remove the copied images first"
            );
            next.draft.text.clear();
            next.draft.quote = None;
            next.draft.version = version.checked_add(1).context("Draft version overflow")?;
            std::mem::take(&mut next.draft.images)
        } else if let Some((name, filename)) = asset {
            vec![next.add_image(name, filename)?]
        } else {
            Vec::new()
        };
        let text = togle_session::quote::reply_words(quote.as_ref(), &text);
        // Find out now whether the CLI could take it, also for a message that
        // waits. Quick Task and paired sends never use another window's draft.
        self.compose(&next, &text, &images)?;
        next.next = next.next.checked_add(1).context("Message limit reached")?;
        let id = next.next;
        // A new incoming message never resumes a keyboard queue. Remember
        // the interrupt counter before saving so a concurrent Stop still wins.
        if by_session {
            state.terminal_message(&self.port);
        }
        let entry = self.port.entered();
        let interrupts = self.port.interrupts();
        let stopped = by_session
            && (state.was_stopped(&self.port)
                || state.waiting().next().is_some() && self.interrupted(state));
        let goes = match when {
            _ if by_session => false,
            When::Now | When::Question(_) => true,
            // A message never overtakes the ones that already wait.
            When::Possible => state.waiting().next().is_none() && state.takes(&text, &images),
            When::Later => false,
        };
        // A person's own message takes the next turn before agents. Keep
        // each source in arrival order and never merge the two kinds.
        let at = if by_session {
            next.queue.len()
        } else {
            next.queue
                .iter()
                .position(|row| row.waits() && row.by_session())
                .unwrap_or(next.queue.len())
        };
        next.queue.insert(
            at,
            QueuedMessage {
                id,
                text,
                state: Delivery::Queued,
                legacy_receipt: None,
                paired_reply: origin,
                sender,
                devices,
                withheld: false,
                apart: false,
                images,
            },
        );
        if goes {
            let question = match when {
                When::Question(request) => Some(request),
                _ => None,
            };
            match self.deliver(
                state,
                &next,
                &[id],
                when == When::Possible || question.is_some(),
                question,
            ) {
                Ok(()) => {
                    // A direct Chat message also continues after a stop.
                    // An answer to a pending question is not a new turn.
                    if question.is_none() && state.waiting().next().is_none() {
                        state.hold.resume(interrupts);
                    }
                    return Ok(None);
                }
                // Nothing was typed. A message that can wait does so.
                Err(error) if when == When::Possible && error.is::<Changed>() => {}
                Err(error) => {
                    state.replace(old)?;
                    return Err(error);
                }
            }
        }
        ensure!(state.waiting().count() < queue::MOST, PairedQueue::FULL);
        if by_session {
            crate::save::now(|| state.replace(next))?;
        } else {
            state.replace(next)?;
        }
        if stopped {
            state.hold.wait_for_person(entry);
        } else if !by_session || !state.hold.paused() {
            state.hold.resume(interrupts);
        }
        Ok(Some(id))
    }

    fn compose(
        &self,
        archive: &Archive,
        text: &str,
        images: &[togle_session::ImageAttachment],
    ) -> Result<prompt::Paste> {
        let paths = images
            .iter()
            .map(|image| archive.asset(image.id))
            .collect::<Result<Vec<_>>>()?;
        for path in &paths {
            ensure!(
                path.symlink_metadata()?.is_file(),
                "The image attachment changed"
            );
        }
        let provider = archive
            .session
            .cli
            .as_ref()
            .context("The CLI profile is unavailable")?
            .provider;
        prompt::paste(text, provider, &paths)
    }

    /// Types these rows of the queue as one message, at the empty prompt or,
    /// if it may join a turn, in the box of the working CLI. They are saved as
    /// unconfirmed first. After an error the caller puts the right record back.
    pub(super) fn deliver(
        &self,
        state: &mut State,
        from: &Archive,
        rows: &[u64],
        join: bool,
        question: Option<u64>,
    ) -> Result<()> {
        // Even an explicit release of a pre-upgrade batch must never type
        // an agent reminder. Identical words from the person are their own.
        ensure!(
            !from
                .queue
                .iter()
                .any(|row| rows.contains(&row.id) && row.agent_reminder()),
            "Agent mail waits for check_messages."
        );
        let mut next = from.clone();
        for row in &mut next.queue {
            if rows.contains(&row.id) {
                row.state = Delivery::Unconfirmed;
            }
        }
        // On the disk before a key is typed. A restart cannot send it twice.
        crate::save::now(|| state.replace(next.clone()))?;
        let sending: Vec<_> = next
            .queue
            .extract_if(.., |row| rows.contains(&row.id))
            .collect();
        let text = sending
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let images: Vec<_> = sending
            .iter()
            .flat_map(|row| row.images.iter().cloned())
            .collect();
        let sent = transcript::now();
        let input = self.compose(&next, &text, &images)?;
        // That save can take seconds, and a device can lose its access then.
        if !self.have_access(&sending) {
            return Err(Changed.into());
        }
        let (observed, status) = state.status(&self.port);
        let partner = sending.iter().any(QueuedMessage::by_session);
        if partner
            && (self.interrupted(state)
                || state.hold.paused()
                || state.observed != Some(observed)
                || status != prompt::Prompt::Ready
                || state.partner_block().is_some()
                || !self.have_access(&sending))
        {
            return Err(Changed.into());
        }
        // An asynchronous card changes what the person sees, while Codex
        // continues to take ordinary steering messages in its editor.
        let joins = !partner
            && join
            && (status == prompt::Prompt::Working
                || status == prompt::Prompt::Waiting
                    && state.status == prompt::Prompt::Working
                    && state.requests.has_questions());
        // Whoever only shows the agent can know its prompt by an earlier screen.
        let read = crate::process::ahead::waits() || state.observed == Some(observed);
        let typed = if joins {
            self.join(state, &text, question)
        } else if partner && state.open && input.confirm.is_none() {
            self.paste_wake(state, &sending, observed, input)
        } else if question.is_none() && status == prompt::Prompt::Ready && read {
            self.paste(observed, input)
        } else {
            Err(Changed.into())
        };
        let revision = typed.map_err(|error| {
            if error.is::<Changed>() {
                error
            } else {
                Typed(error.to_string()).into()
            }
        })?;
        state.last_sent = Some(revision);
        #[cfg(feature = "geni-api")]
        self.port.set_personal_turn(
            !partner && question.is_none() && sending.iter().all(|row| row.sender.is_none()),
        );
        state.turns.observe(prompt::Prompt::Working, false);
        state.evidence.begins();
        state.activity.sent();
        state.reported = Some(AgentStatus::Working);
        let message_id = format!(
            "terminal-{}",
            sending.first().context("Choose a message to send")?.id
        );
        let mut sender = None;
        for row in sending {
            sender = sender.or(row.sender);
            if let Some(origin) = row.paired_reply {
                DeliveredReply::record(&mut next.delivered_replies, origin, message_id.clone());
            }
        }
        if joins {
            next.progress.joined(message_id.clone(), sent);
        } else {
            state.follow.line = None;
            next.progress.sent(message_id.clone(), sent);
        }
        next.push(ChatMessage {
            meta: togle_session::ChatMeta::sent(sent),
            id: message_id,
            user: true,
            text,
            images,
            sender,
        });
        // PTY accepted the write. Preserve the unconfirmed record if committing
        // its receipt fails. A retry could execute the same instruction twice.
        let _ = state.replace(next);
        Ok(())
    }

    /// The native editor can turn into an approval while a paste is on
    /// its way. Only press Enter when it echoes the same reminder. After
    /// the first byte, any failure leaves this entry unconfirmed.
    fn paste_wake(
        &self,
        state: &State,
        sending: &[QueuedMessage],
        observed: u64,
        mut input: prompt::Paste,
    ) -> Result<u64> {
        use std::time::{Duration, Instant};
        let [one] = sending else {
            return Err(Changed.into());
        };
        let provider = self
            .session
            .cli
            .as_ref()
            .context("No agent is attached")?
            .provider;
        if !input.images.is_empty()
            || input.submit.pop() != Some(b'\r')
            || !self.port.paste_if_current(observed, input.submit)?
        {
            return Err(Changed.into());
        }
        let deadline = Instant::now() + Duration::from_millis(1250);
        while !self.port.ended() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(12));
            let current = self.port.activity().0;
            if current == observed {
                continue;
            }
            let Some((frame, editing)) = self.port.frame(current) else {
                continue;
            };
            let prompt = prompt::inspect(&frame, provider, editing);
            if editing
                || self.interrupted(state)
                || state.requests.asks()
                || matches!(prompt, prompt::Prompt::Waiting | prompt::Prompt::Working)
                || requests::shown(&frame, provider).is_some()
            {
                break;
            }
            if prompt == prompt::Prompt::Typed
                && prompt::echoes_reminder(&frame, provider, &one.text)
                && self.have_access(sending)
                && self.port.paste_if_current(current, vec![b'\r'])?
            {
                return Ok(current);
            }
        }
        anyhow::bail!("Couldn’t confirm the agent reminder. Check Terminal before continuing.")
    }

    fn paste(&self, mut revision: u64, input: prompt::Paste) -> Result<u64> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1250);
        let mut typed = false;
        let mut write = |revision, bytes| {
            if self.port.paste_if_current(revision, bytes)? {
                typed = true;
                Ok(())
            } else if typed {
                Err(anyhow::anyhow!(Changed.to_string()))
            } else {
                Err(Changed.into())
            }
        };
        for (index, image) in input.images.into_iter().enumerate() {
            // Separate bracketed pastes in a single write may be coalesced by
            // the CLI. Wait for the real editor before sending any text or Enter.
            write(revision, image)?;
            revision = self.await_editor(
                revision,
                deadline,
                |frame| prompt::codex_images(frame, index + 1),
                "Codex did not confirm the image. Check Terminal before retrying.",
            )?;
        }
        if let Some((provider, text)) = input.confirm {
            write(revision, format!("\x1b[200~{text}\x1b[201~").into_bytes())?;
            revision = self.await_editor(
                revision,
                deadline,
                |frame| prompt::echoed(frame, provider, &text),
                "The agent did not show the expected message. Check Terminal before retrying.",
            )?;
        }
        write(revision, input.submit)?;
        Ok(revision)
    }

    /// Types into the box of an agent that works. It takes the words in at its
    /// next step. Enter follows once the box shows them. A question that came
    /// up meanwhile takes the place of the box, so Enter can't answer it.
    fn join(&self, state: &mut State, text: &str, question: Option<u64>) -> Result<u64> {
        use std::time::{Duration, Instant};
        let provider = self
            .session
            .cli
            .as_ref()
            .context("No agent is attached")?
            .provider;
        let paste = format!("\x1b[200~{}\x1b[201~", prompt::literal_end(text));
        // A working CLI redraws all the time. Look and type until the typing
        // follows the very screen that was read.
        let start = Instant::now();
        let typed = loop {
            let revision = state.status(&self.port).0;
            if state.observed == Some(revision) {
                if !state.open {
                    return Err(Changed.into());
                }
                if let Some(id) = question {
                    state.confirm_question(id)?;
                }
                if self
                    .port
                    .paste_if_current(revision, paste.clone().into_bytes())?
                {
                    break revision;
                }
            }
            if start.elapsed() >= Duration::from_millis(250) {
                return Err(Changed.into());
            }
            std::thread::sleep(Duration::from_millis(8));
        };
        let start = Instant::now();
        let mut shown = None;
        loop {
            std::thread::sleep(Duration::from_millis(12));
            let current = self.port.activity().0;
            if current != typed
                && let Some((frame, _)) = self.port.frame(current)
            {
                match prompt::draft(&frame, provider) {
                    Some(draft) if !draft.is_empty() => {
                        let since = *shown.get_or_insert_with(Instant::now);
                        // Some symbols come back in another form.
                        if prompt::holds(&draft, text, provider, question.is_some())
                            || !provider.interactive_only()
                                && question.is_none()
                                && since.elapsed() >= Duration::from_millis(600)
                        {
                            if let Some(id) = question {
                                state.confirm_question(id)?;
                            }
                            if self.port.paste_if_current(current, vec![b'\r'])? {
                                return Ok(current);
                            }
                        }
                    }
                    _ => shown = None,
                }
            }
            if self.port.ended() || start.elapsed() >= Duration::from_millis(1250) {
                if question.is_some() {
                    anyhow::bail!(
                        "Couldn’t confirm your answer. Check the draft in Terminal before trying again."
                    );
                }
                anyhow::bail!(
                    "The agent did not take the message. Check Terminal before sending it again."
                );
            }
        }
    }

    fn await_editor(
        &self,
        revision: u64,
        deadline: std::time::Instant,
        matches: impl Fn(&togle_session::Frame) -> bool,
        error: &'static str,
    ) -> Result<u64> {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(12));
            let current = self.port.activity().0;
            if current != revision
                && let Some((frame, _)) = self.port.frame(current)
                && matches(&frame)
            {
                return Ok(current);
            }
            ensure!(
                !self.port.ended() && std::time::Instant::now() < deadline,
                error
            );
        }
    }

    /// Send only the non-deleting command to the same idle PTY. Some
    /// editors treat an Enter bundled with text as part of a paste.
    pub(crate) fn finish_terminal(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let provider = self
            .session
            .cli
            .as_ref()
            .context("No agent is attached")?
            .provider;
        // A redraw (for example the Hermes clock) can overtake a snapshot.
        // Re-inspect the actual editor only if the host queued zero bytes.
        // Never repeat a command or Enter after an accepted or ambiguous write.
        let start = std::time::Instant::now();
        let observed = loop {
            let (revision, status) = state.status(&self.port);
            ensure!(
                self.session.agent_item() && !self.port.ended() && status == prompt::Prompt::Ready,
                "Wait for an empty agent prompt before finishing this session."
            );
            if self.port.paste_if_current(revision, b"/exit".to_vec())? {
                break revision;
            }
            ensure!(
                start.elapsed() < std::time::Duration::from_millis(150),
                "The terminal changed. Check the prompt before finishing."
            );
            std::thread::sleep(std::time::Duration::from_millis(8));
        };
        state.last_sent = Some(observed);
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1250);
        loop {
            let revision = self.await_editor(
                observed,
                deadline,
                |frame| prompt::exit_command(frame, provider),
                "The agent did not show the exit command. Check Terminal before trying again.",
            )?;
            if self.port.paste_if_current(revision, vec![b'\r'])? {
                state.last_sent = Some(revision);
                state.exit_sent = true;
                break;
            }
            ensure!(
                std::time::Instant::now() < deadline,
                "The terminal changed. Check the exit command."
            );
        }
        Ok(())
    }

    pub fn remove(&self, message: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let mut next = state.archive.clone();
        next.queue.retain(|reply| reply.id != message);
        state.replace(next)
    }
}
