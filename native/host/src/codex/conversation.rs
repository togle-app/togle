use super::{
    AccountBinding,
    saved::{Checkpoint, DeliveredImages},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(feature = "reach-setup")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "reach-setup")]
use std::time::{Duration, Instant};
use togle_session::{
    Chat, ChatMessage, ChatPage, ChatRequest, DeliveredReply, Delivery, Draft, ImageAttachment,
    JobState, LimitWindow, PairedReply, Prompt, Question, QueuedMessage, Usage, Yolo,
};

const MAX_MESSAGES: usize = 768;
const MAX_TEXT: usize = 2_000;
const MAX_REQUESTS: usize = 16;
const MAX_QUEUE: usize = 8;
const MAX_DRAFT_IMAGES: usize = 4;
const INTERRUPT: i64 = -2;

struct Pending {
    request: ChatRequest,
    wire_id: Value,
    sent: bool,
}

#[cfg(feature = "reach-setup")]
pub struct RemoteYolo(Mutex<Option<Instant>>);

#[cfg(feature = "reach-setup")]
impl RemoteYolo {
    const GRACE: Duration = Duration::from_secs(5);

    fn start() -> Self {
        Self(Mutex::new(Some(Instant::now() + Self::GRACE)))
    }

    pub fn sustain(&self, enabled: bool) {
        let mut deadline = self.0.lock().unwrap();
        let now = Instant::now();
        *deadline = (enabled && deadline.is_some_and(|deadline| deadline > now))
            .then_some(now + Self::GRACE);
    }

    fn valid(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .is_some_and(|deadline| deadline > Instant::now())
    }
}

#[derive(Default)]
pub struct Conversation {
    thread: Option<String>,
    messages: Vec<ChatMessage>,
    viewing_archive: bool,
    pending: BTreeMap<u64, Pending>,
    next_request: u64,
    next_turn: u64,
    starting_turn: Option<u64>,
    active_turn: Option<String>,
    sign_in_needed: bool,
    checking_account: bool,
    disconnected: bool,
    notice: Option<String>,
    draft: Draft,
    queued: VecDeque<QueuedMessage>,
    inflight: Option<QueuedMessage>,
    delivered_replies: Vec<DeliveredReply>,
    next_message: u64,
    next_image: u64,
    image_assets: BTreeMap<u64, PathBuf>,
    usage: Usage,
    yolo: Yolo,
    #[cfg(feature = "reach-setup")]
    remote_yolo: Option<Arc<RemoteYolo>>,
    interrupting: bool,
    verified_subscription: bool,
    fresh_limits_at: Option<i64>,
    ordinary_usage_allowed: bool,
    job_outcome: Option<JobState>,
    final_text: Option<String>,
    checkpoint: Option<Checkpoint>,
}

impl Conversation {
    pub fn from_checkpoint(checkpoint: Checkpoint) -> Self {
        let queued = checkpoint
            .unsent
            .iter()
            .cloned()
            .map(|mut message| {
                message.state = Delivery::Unconfirmed;
                message
            })
            .collect();
        let mut state = Self::default();
        state.draft = checkpoint.draft.clone();
        state.delivered_replies = checkpoint.delivered_replies.clone();
        state.queued = queued;
        state.next_message = checkpoint.next_message;
        state.next_image = checkpoint.next_image;
        state.image_assets = checkpoint.assets.clone();
        state.checkpoint = Some(checkpoint);
        state
    }

    pub fn can_resume(&self) -> bool {
        self.checkpoint
            .as_ref()
            .is_some_and(Checkpoint::resume_available)
    }

    pub fn bind_account(&mut self, account: AccountBinding, persist: bool) -> Result<()> {
        if let Some(checkpoint) = &mut self.checkpoint {
            checkpoint.account = Some(account);
        }
        if persist {
            self.persist()?;
        }
        Ok(())
    }

    pub fn update_session(&mut self, session: &togle_session::Session) -> Result<()> {
        if let Some(checkpoint) = &mut self.checkpoint {
            checkpoint.session = session.clone();
            if checkpoint.thread.is_some() {
                self.persist()?;
            }
        }
        Ok(())
    }

    fn persist(&mut self) -> Result<()> {
        if let Some(checkpoint) = &mut self.checkpoint {
            if self.thread.is_some() {
                checkpoint.thread.clone_from(&self.thread);
            }
            checkpoint.draft.clone_from(&self.draft);
            checkpoint.unsent = self
                .inflight
                .iter()
                .chain(self.queued.iter())
                .cloned()
                .collect();
            checkpoint
                .delivered_replies
                .clone_from(&self.delivered_replies);
            checkpoint.assets.clone_from(&self.image_assets);
            checkpoint.next_message = self.next_message;
            checkpoint.next_image = self.next_image;
            checkpoint
                .save()
                .context("Could not save the Codex conversation recovery record")?;
        }
        Ok(())
    }

    pub fn restore_history(&mut self, history: &Value) {
        let Some(turns) = history.as_array() else {
            return;
        };
        let mut archival = if self.viewing_archive && !turns.is_empty() {
            self.viewing_archive = false;
            std::mem::take(&mut self.messages)
                .into_iter()
                .filter(|row| !row.images.is_empty())
                .map(|row| ((row.id, row.user), row.images))
                .collect::<std::collections::BTreeMap<_, _>>()
        } else {
            std::collections::BTreeMap::new()
        };
        for turn in turns.iter().skip(turns.len().saturating_sub(MAX_MESSAGES)) {
            if let Some(items) = turn["items"].as_array() {
                for item in items {
                    if let Some(id) = item["id"].as_str() {
                        if item["type"] == "userMessage" {
                            if let Some(content) = item["content"].as_array() {
                                let text = content
                                    .iter()
                                    .filter_map(|part| part["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                self.message(id, true, &text);
                            }
                        } else if item["type"] == "agentMessage"
                            && item["phase"] != "commentary"
                            && let Some(text) = item["text"].as_str()
                        {
                            self.message(id, false, text);
                        }
                        if let Some(message) = self.messages.iter_mut().find(|row| row.id == id) {
                            let delivered =
                                self.checkpoint.as_ref().filter(|_| message.user).and_then(
                                    |checkpoint| {
                                        checkpoint
                                            .delivered_images
                                            .iter()
                                            .find(|entry| entry.message == id)
                                    },
                                );
                            if let Some(images) = delivered
                                .map(|entry| entry.images.clone())
                                .or_else(|| archival.remove(&(id.to_owned(), message.user)))
                            {
                                message.images = images;
                            }
                        }
                    }
                }
            }
        }
    }

    pub(super) fn use_archive(&mut self, messages: Vec<ChatMessage>) {
        self.messages = messages;
        self.viewing_archive = true;
    }
    pub fn job_progress(&self) -> (bool, Option<JobState>) {
        let ready = self.thread.is_some()
            && !self.checking_account
            && !self.sign_in_needed
            && !self.disconnected;
        let outcome = if self.disconnected {
            Some(JobState::Failed)
        } else {
            self.job_outcome
        };
        (ready, outcome)
    }

    pub fn final_text(&self) -> Option<String> {
        self.final_text.clone()
    }

    pub fn verified_subscription(&mut self, verified: bool) {
        self.verified_subscription = verified;
    }

    pub fn automatic_ready(&self, at: i64) -> bool {
        let fresh = self
            .fresh_limits_at
            .is_some_and(|seen| (0..=300).contains(&(at - seen)));
        let included_limits: Vec<_> = [&self.usage.primary, &self.usage.secondary]
            .into_iter()
            .flatten()
            .collect();
        self.job_progress().0
            && self.verified_subscription
            && fresh
            && self.ordinary_usage_allowed
            && !included_limits.is_empty()
            && included_limits.iter().all(|limit| {
                limit.used_percent < 85 && limit.resets_at.is_some_and(|reset| reset > at as u64)
            })
    }
    pub fn is_ready(&self) -> bool {
        self.thread.is_some() || self.sign_in_needed
    }

    pub fn can_begin_sign_in(&self) -> bool {
        self.sign_in_needed && self.thread.is_none()
    }

    pub fn live_status(&self) -> (bool, u16, bool) {
        let waiting = self
            .pending
            .values()
            .filter(|pending| !pending.sent)
            .count();
        (self.disconnected, waiting as u16, self.working())
    }

    pub fn attention(&self) -> Vec<(u64, bool)> {
        self.pending
            .values()
            .filter(|pending| !pending.sent)
            .map(|pending| {
                (
                    pending.request.id,
                    matches!(pending.request.prompt, Prompt::Questions { .. }),
                )
            })
            .collect()
    }

    pub fn busy(&self) -> bool {
        self.starting_turn.is_some()
            || self.active_turn.is_some()
            || !self.pending.is_empty()
            || !self.queued.is_empty()
            || self.inflight.is_some()
    }

    pub fn thread(&self) -> Result<&str> {
        ensure!(!self.disconnected, "Codex is disconnected");
        ensure!(!self.sign_in_needed, "Sign in to this Codex profile first");
        self.thread.as_deref().context("Codex is starting")
    }

    pub fn set_thread(&mut self, id: &str) -> Result<()> {
        ensure!(super::valid_thread_id(id), "Invalid Codex thread ID");
        self.thread = Some(id.to_owned());
        self.next_turn = 4;
        self.persist()
    }

    pub fn set_sign_in_needed(&mut self, needed: bool) {
        self.sign_in_needed = needed;
    }

    pub fn check_account(&mut self, checking: bool) {
        self.checking_account = checking;
        if checking {
            self.revoke_yolo();
            self.fresh_limits_at = None;
        }
    }

    pub fn account_ready(&self) -> Result<()> {
        ensure!(
            !self.checking_account,
            "Checking the selected Codex account. Try again shortly."
        );
        ensure!(!self.sign_in_needed, "Sign in to this Codex profile first");
        Ok(())
    }

    pub fn disconnect(&mut self, error: String) {
        self.disconnected = true;
        self.starting_turn = None;
        self.active_turn = None;
        self.pending.clear();
        self.revoke_yolo();
        self.interrupting = false;
        self.usage.primary = None;
        self.usage.secondary = None;
        self.mark_unconfirmed();
        self.notice = Some(error);
    }

    pub fn snapshot(&self) -> Chat {
        let recent = crate::chat_history::recent(&self.messages);
        Chat {
            ready: self.ready(),
            working: self.working(),
            disconnected: self.disconnected,
            can_resume: self.disconnected && self.can_resume(),
            can_save_copied_images: false,
            messages: recent.messages,
            earlier: recent.earlier,
            pending: self
                .pending
                .values()
                .filter(|p| !p.sent)
                .map(|p| p.request.clone())
                .collect(),
            notice: self.notice.clone().or_else(|| {
                self.sign_in_needed
                    .then(|| "Sign in to this Native Dev Codex profile before sending.".to_owned())
            }),
            draft: self.draft.clone(),
            queued: self
                .inflight
                .iter()
                .chain(self.queued.iter())
                .cloned()
                .collect(),
            delivered_replies: self.delivered_replies.clone(),
            usage: self.usage.clone(),
            yolo: self.yolo,
            can_interrupt: self.active_turn.is_some()
                && !self.interrupting
                && !self.checking_account,
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.thread.is_some()
            && !self.checking_account
            && !self.sign_in_needed
            && !self.disconnected
    }

    pub fn earlier(&self, before: &str) -> Result<ChatPage> {
        crate::chat_history::before(&self.messages, before)
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn shared_picture_asset(&self, message: &str, image: u64) -> Option<PathBuf> {
        let checkpoint = self.checkpoint.as_ref()?;
        checkpoint.delivered_images.iter().find(|entry| {
            entry.message == message
                && entry
                    .images
                    .iter()
                    .any(|item| item.id == image && !item.copied)
        })?;
        self.image_assets.get(&image).cloned()
    }

    fn working(&self) -> bool {
        !self.disconnected && (self.starting_turn.is_some() || self.active_turn.is_some())
    }

    pub fn set_yolo(&mut self, enabled: bool, version: u64) -> Result<()> {
        self.refresh_yolo();
        self.thread()?;
        self.account_ready()?;
        ensure!(
            self.yolo.version == version,
            "YOLO changed in another window"
        );
        #[cfg(feature = "reach-setup")]
        if let Some(remote) = self.remote_yolo.take() {
            remote.sustain(false);
        }
        self.yolo.enabled = enabled;
        self.yolo.version += 1;
        Ok(())
    }

    fn revoke_yolo(&mut self) {
        #[cfg(feature = "reach-setup")]
        if let Some(remote) = self.remote_yolo.take() {
            remote.sustain(false);
        }
        if self.yolo.enabled {
            self.yolo.enabled = false;
            self.yolo.version += 1;
        }
    }

    pub fn refresh_yolo(&mut self) {
        #[cfg(feature = "reach-setup")]
        if self
            .remote_yolo
            .as_ref()
            .is_some_and(|lease| !lease.valid())
        {
            self.revoke_yolo();
        }
    }

    #[cfg(feature = "reach-setup")]
    pub fn set_remote_yolo(
        &mut self,
        current: Option<&Arc<RemoteYolo>>,
        enabled: bool,
        version: u64,
    ) -> Result<Option<Arc<RemoteYolo>>> {
        self.refresh_yolo();
        self.thread()?;
        self.account_ready()?;
        ensure!(
            self.yolo.version == version,
            "YOLO changed. Review the current session."
        );
        let owned = current
            .zip(self.remote_yolo.as_ref())
            .is_some_and(|(ours, active)| Arc::ptr_eq(ours, active));
        ensure!(
            !self.yolo.enabled || owned,
            "YOLO is controlled by another window"
        );
        if !enabled {
            self.revoke_yolo();
            return Ok(None);
        }
        self.revoke_yolo();
        let grant = Arc::new(RemoteYolo::start());
        self.remote_yolo = Some(grant.clone());
        self.yolo.enabled = true;
        self.yolo.version += 1;
        Ok(Some(grant))
    }

    #[cfg(feature = "reach-setup")]
    pub fn remote_yolo_status(&mut self, current: Option<&Arc<RemoteYolo>>) -> (Yolo, bool) {
        self.refresh_yolo();
        let owned = current
            .zip(self.remote_yolo.as_ref())
            .is_some_and(|(ours, active)| Arc::ptr_eq(ours, active));
        (self.yolo, owned)
    }

    pub fn dispatch_auto_approval(
        &mut self,
        project: &Path,
        send: impl FnOnce(Value) -> Result<()>,
    ) -> Result<()> {
        self.refresh_yolo();
        #[cfg(feature = "reach-setup")]
        let grant = self.remote_yolo.clone();
        #[cfg(feature = "reach-setup")]
        let _deadline = if let Some(grant) = &grant {
            let deadline = grant.0.lock().unwrap();
            if deadline.is_none_or(|deadline| deadline <= Instant::now()) {
                return Ok(());
            }
            Some(deadline)
        } else {
            None
        };
        if let Some((request, response)) = self.next_auto_approval(project) {
            send(response)?;
            self.sent(request);
        }
        Ok(())
    }

    fn next_auto_approval(&self, project: &Path) -> Option<(u64, Value)> {
        if !self.yolo.enabled
            || self.checking_account
            || self.interrupting
            || self.disconnected
            || self.pending.is_empty()
        {
            return None;
        }
        let project = project.canonicalize().ok()?;
        self.pending.iter().find_map(|(&id, pending)| {
            let Prompt::Command {
                folder,
                approve: true,
                ..
            } = &pending.request.prompt
            else {
                return None;
            };
            if pending.sent
                || !Path::new(folder)
                    .canonicalize()
                    .is_ok_and(|folder| folder.starts_with(&project))
            {
                return None;
            }
            self.decision(id, true).ok().map(|response| (id, response))
        })
    }

    pub fn interrupt(&self) -> Result<Value> {
        self.account_ready()?;
        let thread = self.thread()?;
        let turn = self
            .active_turn
            .as_ref()
            .filter(|_| !self.interrupting)
            .context("There is no active Codex turn to interrupt")?;
        Ok(
            json!({"id":INTERRUPT, "method":"turn/interrupt", "params":{"threadId":thread,"turnId":turn}}),
        )
    }

    pub fn interrupt_sent(&mut self) {
        self.interrupting = true;
        self.revoke_yolo();
    }

    pub fn update_limits(&mut self, result: &Value, replace: bool) {
        let limits = result["rateLimitsByLimitId"]
            .get("codex")
            .unwrap_or(&result["rateLimits"]);
        if replace {
            self.fresh_limits_at = Some(crate::workspace::now());
            self.ordinary_usage_allowed = result["ordinaryUsageAllowed"] == true;
        }
        if limits["spendControlReached"] == true || !limits["rateLimitReachedType"].is_null() {
            self.ordinary_usage_allowed = false;
        }
        for (kind, slot) in [
            ("primary", &mut self.usage.primary),
            ("secondary", &mut self.usage.secondary),
        ] {
            let window = &limits[kind];
            let previous = if replace { None } else { slot.as_ref() };
            let parsed = window["usedPercent"]
                .as_u64()
                .filter(|value| *value <= 1_000)
                .map(|value| LimitWindow {
                    used_percent: value as u16,
                    duration_mins: window["windowDurationMins"]
                        .as_u64()
                        .and_then(|duration| duration.try_into().ok())
                        .or_else(|| previous.and_then(|window| window.duration_mins)),
                    resets_at: window["resetsAt"]
                        .as_u64()
                        .or_else(|| previous.and_then(|window| window.resets_at)),
                });
            if replace || parsed.is_some() {
                *slot = parsed;
            }
        }
    }

    pub fn send(&mut self, message: &str, draft_version: Option<u64>) -> Result<()> {
        self.send_from(message, draft_version, None)
    }

    pub fn send_from(
        &mut self,
        message: &str,
        draft_version: Option<u64>,
        paired_reply: Option<PairedReply>,
    ) -> Result<()> {
        if let Some(version) = draft_version {
            self.check_draft(version)?;
        }
        let previous = self.draft.clone();
        let images = draft_version.map_or_else(Vec::new, |_| self.draft.images.clone());
        self.enqueue(message, images, paired_reply)?;
        if draft_version.is_some() {
            self.clear_draft();
        }
        if let Err(error) = self.persist() {
            self.queued.pop_back();
            self.draft = previous;
            return Err(error);
        }
        Ok(())
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn send_paired_image(
        &mut self,
        text: &str,
        reply: PairedReply,
        name: String,
        bytes: &[u8],
    ) -> Result<()> {
        let id = self
            .next_image
            .checked_add(1)
            .context("Too many image attachments")?;
        let asset = super::images::stage(&super::dev_home()?.join("attachments"), bytes)?;
        ensure!(
            asset.path().to_str().is_some(),
            "The Native Dev attachment path is invalid"
        );
        self.enqueue(
            text,
            vec![ImageAttachment {
                id,
                name,
                copied: false,
            }],
            Some(reply),
        )?;
        let saved = asset
            .keep()
            .map_err(anyhow::Error::from)
            .and_then(|(_, path)| {
                self.next_image = id;
                self.image_assets.insert(id, path);
                self.persist()
            });
        if let Err(error) = saved {
            self.queued.pop_back();
            self.discard_asset(id);
            return Err(error);
        }
        Ok(())
    }

    fn enqueue(
        &mut self,
        message: &str,
        images: Vec<ImageAttachment>,
        paired_reply: Option<PairedReply>,
    ) -> Result<()> {
        self.thread()?;
        self.account_ready()?;
        ensure!(
            (!message.trim().is_empty() || !images.is_empty())
                && message.len() <= 16_000
                && message
                    .chars()
                    .all(|ch| !ch.is_control() || ch == '\n' || ch == '\t'),
            "Enter a text message up to 16 KB"
        );
        ensure!(
            self.queued.len() < MAX_QUEUE,
            "The Codex message queue is full"
        );
        self.next_message += 1;
        self.queued.push_back(QueuedMessage {
            id: self.next_message,
            text: message.to_owned(),
            state: Delivery::Queued,
            legacy_receipt: None,
            paired_reply,
            images,
        });
        Ok(())
    }

    pub fn next_send(&mut self) -> Option<Value> {
        if self.starting_turn.is_some()
            || self.active_turn.is_some()
            || self.inflight.is_some()
            || !self.pending.is_empty()
            || self.sign_in_needed
            || self.checking_account
            || self
                .queued
                .front()
                .is_some_and(|message| message.state != Delivery::Queued)
        {
            return None;
        }
        let thread = self.thread().ok()?.to_owned();
        let mut message = self.queued.pop_front()?;
        let id = format!("togle-{thread}-{}", message.id);
        let mut inputs = Vec::new();
        if !message.text.trim().is_empty() {
            inputs.push(json!({"type":"text", "text":message.text, "text_elements":[]}));
        }
        for image in &message.images {
            if let Some(path) = self.image_assets.get(&image.id) {
                inputs.push(json!({"type":"localImage", "path":path}));
            }
        }
        let send = json!({"id": self.next_turn, "method": "turn/start", "params": {
            "threadId":thread, "clientUserMessageId":id,
            "input":inputs
        }});
        message.state = Delivery::Sending;
        self.inflight = Some(message);
        self.turn_queued();
        Some(send)
    }

    pub fn remove_queued(&mut self, id: u64) -> Result<()> {
        if self
            .inflight
            .as_ref()
            .is_some_and(|message| message.id == id && message.state == Delivery::Unconfirmed)
        {
            let removed = self.inflight.take();
            if let Err(error) = self.persist() {
                self.inflight = removed;
                return Err(error);
            }
        } else {
            let index = self
                .queued
                .iter()
                .position(|message| message.id == id)
                .context("The message is no longer queued")?;
            if let Some(message) = self.queued.remove(index) {
                if let Err(error) = self.persist() {
                    self.queued.insert(index, message);
                    return Err(error);
                }
                if message.state == Delivery::Queued {
                    for image in message.images {
                        self.discard_asset(image.id);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn set_draft(&mut self, text: String, version: u64) -> Result<Draft> {
        self.check_draft(version)?;
        ensure!(text.len() <= 16_000, "Enter a draft up to 16 KB");
        if self.draft.text != text {
            let previous = self.draft.clone();
            self.draft.text = text;
            self.draft.version += 1;
            if let Err(error) = self.persist() {
                self.draft = previous;
                return Err(error);
            }
        }
        Ok(self.draft.clone())
    }

    pub fn add_image(&mut self, source: &Path, version: u64) -> Result<Draft> {
        self.check_draft(version)?;
        ensure!(
            self.draft.images.len() < MAX_DRAFT_IMAGES,
            "Attach up to four images per message"
        );
        let (name, asset) = super::images::copy(source)?;
        self.next_image += 1;
        self.image_assets.insert(self.next_image, asset);
        self.draft.images.push(ImageAttachment {
            id: self.next_image,
            name,
            copied: false,
        });
        self.draft.version += 1;
        if let Err(error) = self.persist() {
            self.draft.images.pop();
            self.draft.version -= 1;
            self.discard_asset(self.next_image);
            return Err(error);
        }
        Ok(self.draft.clone())
    }

    pub fn remove_image(&mut self, id: u64, version: u64) -> Result<Draft> {
        self.check_draft(version)?;
        let index = self
            .draft
            .images
            .iter()
            .position(|image| image.id == id)
            .context("This image is no longer in the draft")?;
        let removed = self.draft.images.remove(index);
        self.draft.version += 1;
        if let Err(error) = self.persist() {
            self.draft.images.insert(index, removed);
            self.draft.version -= 1;
            return Err(error);
        }
        self.discard_asset(id);
        Ok(self.draft.clone())
    }

    fn discard_asset(&mut self, id: u64) {
        if let Some(asset) = self.image_assets.remove(&id) {
            let _ = std::fs::remove_file(asset);
        }
    }

    fn check_draft(&self, version: u64) -> Result<()> {
        ensure!(
            version == self.draft.version,
            "The draft changed in another window"
        );
        Ok(())
    }

    fn clear_draft(&mut self) {
        self.draft = Draft {
            text: String::new(),
            version: self.draft.version + 1,
            images: Vec::new(),
        };
    }

    fn turn_queued(&mut self) {
        self.starting_turn = Some(self.next_turn);
        self.job_outcome = None;
        self.final_text = None;
        self.next_turn += 1;
        self.notice = None;
    }

    fn mark_unconfirmed(&mut self) {
        if let Some(message) = &mut self.inflight {
            message.state = Delivery::Unconfirmed;
        }
    }

    pub fn answer(&self, request: u64, answers: Vec<(String, String)>) -> Result<Value> {
        let pending = self.pending_request(request)?;
        let Prompt::Questions { ref questions } = pending.request.prompt else {
            bail!("This request is not a question");
        };
        ensure!(questions.len() == answers.len(), "Answer each question");
        let mut selected = Map::new();
        for (id, answer) in answers {
            let question = questions
                .iter()
                .find(|q| q.id == id)
                .context("Unknown question")?;
            ensure!(!selected.contains_key(&id), "A question has two answers");
            ensure!(
                !answer.trim().is_empty() && answer.len() <= 4_000,
                "Enter an answer up to 4 KB"
            );
            ensure!(
                question.free || question.options.contains(&answer),
                "Choose a listed answer"
            );
            selected.insert(id, json!({"answers":[answer]}));
        }
        Ok(json!({"id":pending.wire_id, "result":{"answers":selected}}))
    }

    pub fn decision(&self, request: u64, allow: bool) -> Result<Value> {
        let pending = self.pending_request(request)?;
        let Prompt::Command { approve, deny, .. } = pending.request.prompt else {
            bail!("This request is not a command approval");
        };
        ensure!(
            if allow { approve } else { deny },
            "Codex did not offer this decision"
        );
        let decision = if allow { "accept" } else { "decline" };
        Ok(json!({"id":pending.wire_id, "result":{"decision":decision}}))
    }

    fn pending_request(&self, id: u64) -> Result<&Pending> {
        self.thread()?;
        self.pending
            .get(&id)
            .filter(|p| !p.sent)
            .context("The request is no longer waiting")
    }

    pub fn sent(&mut self, request: u64) {
        if let Some(pending) = self.pending.get_mut(&request) {
            pending.sent = true;
        }
    }

    pub fn update(&mut self, packet: &Value) {
        let Some(method) = packet["method"].as_str() else {
            if packet["id"].as_i64() == Some(INTERRUPT) && packet.get("error").is_some() {
                self.interrupting = false;
                self.notice = Some("Codex did not interrupt the turn.".into());
            }
            if packet["id"].as_u64() == self.starting_turn && self.starting_turn.is_some() {
                self.starting_turn = None;
                if let Some(id) = packet["result"]["turn"]["id"].as_str() {
                    self.active_turn = Some(id.to_owned());
                } else {
                    self.mark_unconfirmed();
                    self.job_outcome = Some(JobState::Failed);
                    self.notice = Some(
                        "Codex did not start the turn. Check the profile in Terminal.".to_owned(),
                    );
                }
            }
            return;
        };
        let params = &packet["params"];
        if self
            .thread
            .as_deref()
            .is_none_or(|id| params["threadId"].as_str() != Some(id))
        {
            return;
        }
        match method {
            "thread/tokenUsage/updated" => {
                if let Some(tokens) = params["tokenUsage"]["total"]["totalTokens"].as_u64() {
                    self.usage.session_tokens = Some(tokens);
                }
            }
            "turn/started" => {
                self.active_turn = params["turn"]["id"].as_str().map(str::to_owned);
                self.starting_turn = None;
                self.notice = None;
            }
            "turn/completed" if self.active_turn.as_deref() == params["turn"]["id"].as_str() => {
                self.starting_turn = None;
                self.active_turn = None;
                self.interrupting = false;
                self.job_outcome = Some(match params["turn"]["status"].as_str() {
                    Some("completed") => JobState::Finished,
                    Some("interrupted") => JobState::Interrupted,
                    _ => JobState::Failed,
                });
                self.mark_unconfirmed();
                if params["turn"]["status"] == "failed" {
                    self.notice = Some("The Codex turn failed. Check Terminal for details.".into());
                }
            }
            "item/agentMessage/delta" => {
                if let (Some(id), Some(delta)) =
                    (params["itemId"].as_str(), params["delta"].as_str())
                {
                    self.delta(id, delta);
                }
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                if let Some(id) = item["id"].as_str() {
                    match item["type"].as_str() {
                        Some("agentMessage") => {
                            if let Some(text) = item["text"].as_str() {
                                if method == "item/completed"
                                    && (item["phase"].is_null() || item["phase"] == "final_answer")
                                {
                                    self.final_text =
                                        (text.len() <= 24_000).then(|| text.to_owned());
                                }
                                self.message(id, false, text);
                            }
                        }
                        Some("userMessage") => {
                            let mut confirmed = None;
                            if let Some(message) = &self.inflight {
                                let thread = self.thread.as_deref().unwrap_or_default();
                                let client_id = format!("togle-{thread}-{}", message.id);
                                if item["clientId"] == client_id {
                                    confirmed = self.inflight.take();
                                    if let Some(message) = &confirmed {
                                        self.record_delivered_images(id, &message.images);
                                    }
                                    if let Some(origin) = confirmed
                                        .as_ref()
                                        .and_then(|entry| entry.paired_reply.clone())
                                    {
                                        DeliveredReply::record(
                                            &mut self.delivered_replies,
                                            origin,
                                            id.into(),
                                        );
                                    }
                                    if self.persist().is_err() {
                                        self.notice = Some("Delivery was confirmed. The local recovery record could not be updated.".into());
                                    }
                                }
                            }
                            if let Some(items) = item["content"].as_array() {
                                let text = items
                                    .iter()
                                    .filter_map(|part| part["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                self.message(id, true, &text);
                                if let Some(confirmed) = confirmed
                                    && let Some(saved) =
                                        self.messages.iter_mut().find(|message| message.id == id)
                                {
                                    saved.images = confirmed.images;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "serverRequest/resolved" => {
                self.pending.retain(|_, p| p.wire_id != params["requestId"])
            }
            "item/tool/requestUserInput" => self.request(packet, questions(params)),
            "item/commandExecution/requestApproval" => self.request(packet, command(params)),
            _ if packet.get("id").is_some() => {
                self.notice = Some("Codex needs a decision in Terminal.".into())
            }
            _ => {}
        }
    }

    fn delta(&mut self, id: &str, delta: &str) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            let length = MAX_TEXT.saturating_sub(message.text.len());
            append(&mut message.text, delta, length);
        } else {
            self.message(id, false, delta);
        }
    }

    fn message(&mut self, id: &str, user: bool, text: &str) {
        if id.len() > 128 {
            return;
        }
        let mut content = String::new();
        append(&mut content, text, MAX_TEXT);
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.text = content;
        } else {
            if self.messages.len() >= MAX_MESSAGES {
                self.messages.remove(0);
            }
            self.messages.push(ChatMessage {
                id: id.into(),
                user,
                text: content,
                images: Vec::new(),
            });
        }
    }

    fn record_delivered_images(&mut self, id: &str, images: &[ImageAttachment]) {
        let Some(checkpoint) = self.checkpoint.as_mut() else {
            return;
        };
        if id.is_empty()
            || id.len() > 128
            || images.is_empty()
            || checkpoint
                .delivered_images
                .iter()
                .any(|row| row.message == id)
        {
            return;
        }
        if checkpoint.delivered_images.len() >= MAX_MESSAGES {
            checkpoint.delivered_images.remove(0);
        }
        checkpoint.delivered_images.push(DeliveredImages {
            message: id.into(),
            images: images.to_vec(),
        });
    }

    fn request(&mut self, packet: &Value, prompt: Option<Prompt>) {
        let wire_id = &packet["id"];
        if !(wire_id.is_i64() || wire_id.as_str().is_some_and(|id| id.len() <= 128))
            || self
                .pending
                .values()
                .any(|pending| pending.wire_id == *wire_id)
        {
            return;
        }
        if let Some(prompt) = prompt.filter(|_| self.pending.len() < MAX_REQUESTS) {
            self.next_request += 1;
            self.pending.insert(
                self.next_request,
                Pending {
                    request: ChatRequest {
                        id: self.next_request,
                        prompt,
                    },
                    wire_id: wire_id.clone(),
                    sent: false,
                },
            );
        } else {
            self.notice = Some("Review this Codex request in Terminal.".into());
        }
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        if self.checkpoint.is_some() {
            return;
        }
        for image in std::mem::take(&mut self.draft.images) {
            self.discard_asset(image.id);
        }
        for message in std::mem::take(&mut self.queued) {
            for image in message.images {
                self.discard_asset(image.id);
            }
        }
    }
}

fn append(destination: &mut String, text: &str, mut budget: usize) {
    for ch in text
        .chars()
        .filter(|&ch| !ch.is_control() || ch == '\n' || ch == '\t')
    {
        if ch.len_utf8() > budget {
            break;
        }
        budget -= ch.len_utf8();
        destination.push(ch);
    }
}

fn questions(params: &Value) -> Option<Prompt> {
    let array = params["questions"].as_array()?;
    if array.is_empty() || array.len() > 8 {
        return None;
    }
    let mut questions: Vec<Question> = Vec::new();
    for question in array {
        let id = complete_text(&question["id"], 120)?;
        if questions.iter().any(|existing| existing.id == id) {
            return None;
        }
        let text = complete_text(&question["question"], 1024)?;
        let mut options = Vec::new();
        if let Some(list) = question["options"].as_array() {
            if list.len() > 12 {
                return None;
            }
            for option in list {
                options.push(complete_text(&option["label"], 256)?);
            }
        }
        questions.push(Question {
            id,
            text,
            free: options.is_empty() || question["isOther"] == true,
            options,
            secret: question["isSecret"] == true,
        });
    }
    Some(Prompt::Questions { questions })
}

fn command(params: &Value) -> Option<Prompt> {
    if !params["networkApprovalContext"].is_null() || !params["additionalPermissions"].is_null() {
        return None;
    }
    let command = complete_text(&params["command"], 4_000)?;
    let folder = complete_text(&params["cwd"], 1_000)?;
    let decisions = params["availableDecisions"].as_array();
    let approve = decisions.is_none_or(|list| list.iter().any(|value| value == "accept"));
    let deny = decisions.is_none_or(|list| list.iter().any(|value| value == "decline"));
    (approve || deny).then_some(Prompt::Command {
        command,
        folder,
        approve,
        deny,
    })
}

fn complete_text(value: &Value, limit: usize) -> Option<String> {
    let text = value.as_str()?;
    let readable = !text.trim().is_empty()
        && text.len() <= limit
        && text
            .chars()
            .all(|ch| !ch.is_control() || ch == '\n' || ch == '\t');
    readable.then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    const THREAD: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    #[test]
    fn yolo_approves_one_eligible_command_and_revokes_on_interrupt() {
        let mut chat = Conversation::default();
        chat.set_thread(THREAD).unwrap();
        chat.update(
            &json!({"method":"turn/started","params":{"threadId":THREAD,"turn":{"id":"turn-a"}}}),
        );
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let approval = |id, folder: &Path| {
            json!({
                "method":"item/commandExecution/requestApproval","id":id,"params":{
                    "threadId":THREAD,"command":"echo native-dev","cwd":folder,"availableDecisions":["accept","decline"]
                }
            })
        };
        chat.update(&approval(10, outside.path()));
        chat.update(&approval(11, project.path()));
        assert!(chat.next_auto_approval(project.path()).is_none());
        chat.set_yolo(true, 0).unwrap();
        assert!(chat.set_yolo(false, 0).is_err());
        let (id, response) = chat.next_auto_approval(project.path()).unwrap();
        assert_eq!(response["id"], 11);
        assert_eq!(response["result"]["decision"], "accept");
        chat.sent(id);
        assert!(chat.next_auto_approval(project.path()).is_none());
        assert_eq!(chat.interrupt().unwrap()["params"]["turnId"], "turn-a");
        chat.interrupt_sent();
        assert!(!chat.snapshot().yolo.enabled);
        assert!(chat.interrupt().is_err());
    }

    #[cfg(feature = "reach-setup")]
    #[test]
    fn remote_yolo_revokes_without_approving_the_next_command() -> Result<()> {
        let mut chat = Conversation::default();
        chat.set_thread(THREAD)?;
        let project = tempfile::tempdir()?;
        let command = |id| {
            json!({
                "method": "item/commandExecution/requestApproval", "id": id, "params": {
                    "threadId": THREAD, "command": "echo allowed", "cwd": project.path(),
                    "availableDecisions": ["accept","decline"],
                }
            })
        };
        let grant = chat
            .set_remote_yolo(None, true, 0)?
            .context("missing remote authorization")?;
        assert!(chat.set_remote_yolo(None, false, 1).is_err());
        chat.update(&command(1));
        let mut approved = Vec::new();
        chat.dispatch_auto_approval(project.path(), |reply| {
            approved.push(reply["id"].clone());
            Ok(())
        })?;
        assert_eq!(approved, [json!(1)]);
        grant.sustain(false);
        grant.sustain(true);
        chat.update(&command(2));
        chat.dispatch_auto_approval(project.path(), |_| {
            panic!("a revoked grant must not dispatch")
        })?;
        assert!(!chat.snapshot().yolo.enabled);
        assert!(chat.set_remote_yolo(Some(&grant), true, 1).is_err());
        Ok(())
    }

    #[test]
    fn follow_up_during_work_accepts_each_question_once() {
        let mut chat = Conversation::default();
        chat.set_thread(THREAD).unwrap();
        chat.turn_queued();
        chat.update(
            &json!({"method":"turn/started","params":{"threadId":THREAD,"turn":{"id":"turn-a"}}}),
        );
        let question = |thread: &str| {
            json!({
                "method":"item/tool/requestUserInput", "id":"wire-a",
                "params":{"threadId":thread,"isBlocking":false, "questions":[
                    {"id":"project","question":"Which project?","options":[{"label":"Personal"},{"label":"Company"}]},
                    {"id":"note","question":"Add a note","isOther":true}
                ]}
            })
        };
        chat.update(&question(OTHER));
        assert!(chat.snapshot().pending.is_empty());
        chat.update(&question(THREAD));
        chat.update(&question(THREAD));
        let view = chat.snapshot();
        assert!(view.working);
        assert_eq!(view.pending.len(), 1);
        let id = view.pending[0].id;
        assert!(
            chat.answer(
                id,
                vec![
                    ("project".into(), "Any".into()),
                    ("note".into(), "Note".into())
                ]
            )
            .is_err()
        );
        let answers = || {
            vec![
                ("project".into(), "Company".into()),
                ("note".into(), "Note".into()),
            ]
        };
        assert_eq!(
            chat.answer(id, answers()).unwrap(),
            json!({"id":"wire-a","result":{"answers":{
                "project":{"answers":["Company"]},"note":{"answers":["Note"]}
            }}})
        );
        chat.sent(id);
        chat.update(&question(THREAD));
        assert!(chat.answer(id, answers()).is_err());
        assert!(chat.snapshot().pending.is_empty());
        chat.update(&json!({"method":"serverRequest/resolved","params":{"threadId":THREAD,"requestId":"wire-a"}}));
        assert!(chat.pending.is_empty());
    }

    #[test]
    fn command_approval_stays_bound_to_the_readable_request() {
        let mut chat = Conversation::default();
        chat.set_thread(THREAD).unwrap();
        let event = |id: u64, options: Value| {
            json!({
                "id":id, "method":"item/commandExecution/requestApproval",
                "params":{"threadId":THREAD, "command":"git status --short", "cwd":"C:/Example",
                    "availableDecisions":options}
            })
        };
        chat.update(&event(10, json!(["decline"])));
        let id = chat.snapshot().pending[0].id;
        assert!(chat.decision(id, true).is_err());
        assert_eq!(
            chat.decision(id, false).unwrap(),
            json!({"id":10,"result":{"decision":"decline"}})
        );
        chat.update(
            &json!({"method":"serverRequest/resolved","params":{"threadId":THREAD,"requestId":10}}),
        );
        assert!(chat.decision(id, false).is_err());
        let mut network = event(11, json!(["accept"]));
        network["params"]["networkApprovalContext"] = json!({"host":"example.org"});
        chat.update(&network);
        assert!(chat.snapshot().pending.is_empty());
    }

    #[test]
    fn queue_waits_for_a_turn_and_exact_delivery_receipt() {
        let mut chat = Conversation::default();
        chat.set_thread(THREAD).unwrap();
        let origin = PairedReply {
            device: "phone".into(),
            membership: 7,
            request: "000000000000000000000001".into(),
        };
        chat.enqueue("Same text", Vec::new(), Some(origin.clone()))
            .unwrap();
        chat.enqueue("Next", Vec::new(), None).unwrap();
        let send = chat.next_send().unwrap();
        assert!(chat.next_send().is_none());
        let client = send["params"]["clientUserMessageId"].clone();
        chat.update(&json!({"id":4,"result":{"turn":{"id":"turn-a"}}}));
        chat.update(&json!({"method":"item/completed","params":{"threadId":THREAD,
            "item":{"id":"old","type":"userMessage","content":[{"type":"text","text":"Same text"}]}}}));
        assert_eq!(chat.snapshot().queued[0].state, Delivery::Sending);
        assert!(chat.snapshot().delivered_replies.is_empty());
        chat.update(&json!({"method":"item/completed","params":{"threadId":THREAD,
            "item":{"id":"new","clientId":client,"type":"userMessage","content":[{"type":"text","text":"Same text"}]}}}));
        assert_eq!(chat.snapshot().queued.len(), 1);
        let delivered = chat.snapshot().delivered_replies;
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].origin.request, origin.request);
        assert_eq!(delivered[0].message, "new");
        assert!(chat.next_send().is_none());
        chat.update(&json!({"method":"turn/completed","params":{"threadId":THREAD,"turn":{"id":"turn-a","status":"completed"}}}));
        assert_eq!(
            chat.next_send().unwrap()["params"]["input"][0]["text"],
            "Next"
        );
        chat.disconnect("Connection dropped".into());
        assert!(chat.next_send().is_none());
        assert_eq!(chat.snapshot().queued[0].state, Delivery::Unconfirmed);
    }

    #[test]
    fn recovered_image_only_delivery_matches_only_its_confirmed_user_row() -> Result<()> {
        let session = serde_json::from_value(json!({"id":9,"pid":0,"folder":"project",
            "codex_profile":"personal"}))?;
        let mut checkpoint = Checkpoint::new(session, "codex".into());
        assert!(
            serde_json::to_value(&checkpoint)?
                .get("delivered_images")
                .is_none()
        );
        let asset = PathBuf::from("attachments/image-example.png");
        checkpoint.assets.insert(6, asset.clone());
        let images = vec![ImageAttachment {
            id: 6,
            name: "Example.png".into(),
            copied: false,
        }];
        let mut chat = Conversation::from_checkpoint(checkpoint);
        chat.record_delivered_images("delivered", &images);
        let stored = serde_json::to_string(&chat.checkpoint)?;
        let mut recovered = Conversation::from_checkpoint(serde_json::from_str(&stored)?);
        recovered.restore_history(&json!([{"items":[
            {"id":"unrelated","type":"userMessage","content":[{"type":"localImage"}]},
            {"id":"delivered","type":"userMessage","content":[{"type":"localImage"}]}
        ]}]));
        assert!(recovered.messages[0].images.is_empty());
        assert!(recovered.messages[1].text.is_empty());
        assert_eq!(recovered.messages[1].images[0].id, 6);
        #[cfg(feature = "reach-setup")]
        {
            assert_eq!(recovered.shared_picture_asset("delivered", 6), Some(asset));
            assert!(recovered.shared_picture_asset("delivered", 5).is_none());
            assert!(recovered.shared_picture_asset("unrelated", 6).is_none());
        }
        Ok(())
    }
}
