//! Questions that read agent work and prepare changes. The model runs on its
//! own thread. It reaches this host only through a desk, one short step at a
//! time, and every step checks again who asks and what they may do.
use super::{Host, Mutex};
use crate::geni::work::{Desk, Job, Live, Opening, STOPPED, Tokens};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use togle_session::geni_work::{Outcome, Request, Response};

mod agents;
mod decisions;
mod evidence;
mod inbox;
mod insights;
mod log;
mod meetings;
mod pages;
#[cfg(feature = "reach-setup")]
mod paired;
mod question;
mod registry;
mod resting;
mod review;
mod schedules;
mod sessions;
mod setup;
mod tasks;
#[cfg(test)]
mod tests;
mod topics;

#[cfg(feature = "reach-setup")]
pub(super) use paired::wanted;
pub(super) use question::Viewer;
use question::{Need, Question, Row, Told, told};

/// Other computers get this long. Then the answer goes on without them.
const COMPUTERS: Duration = Duration::from_secs(4);
/// One operation, such as reading a session on another computer.
const OPERATION: Duration = Duration::from_secs(12);
const PAUSE: Duration = Duration::from_millis(60);
const RECORD: Duration = Duration::from_secs(6);
/// What one operation may tell the model.
const RESULT: usize = 4_500;
const FULL: &str = "Read limit reached. Answer with the evidence you have.";
const FAILED: &str = "That operation is unavailable or its inputs changed. Read the relevant list or ask for clarification.";
const CLOSING: &str = "Togle is closing.";

/// What the host keeps between two requests about agent work.
#[derive(Default)]
pub(super) struct Work {
    #[cfg(feature = "reach-setup")]
    fleet: crate::geni::goals::remote::Fleet,
    reviews: BTreeMap<String, review::Held>,
    waits: BTreeMap<String, review::Waiting>,
    log: log::Log,
    yolo: Vec<review::Allowed>,
}

impl Work {
    /// This phone may not ask any more.
    #[cfg(feature = "reach-setup")]
    fn forget(&mut self, device: &str) {
        self.fleet.forget(device);
        self.reviews
            .retain(|_, held| held.viewer.phone() != Some(device));
        self.waits
            .retain(|_, wait| wait.viewer.phone() != Some(device));
    }

    /// Nobody can confirm a review of a closed window any more.
    pub fn close(&mut self, client: u64) {
        let gone = Viewer::Window(client);
        self.reviews.retain(|_, held| held.viewer != gone);
        self.waits.retain(|_, wait| wait.viewer != gone);
    }
}

/// The host stays free while a step waits.
enum Step<T> {
    Done(T),
    /// Another computer answers later.
    #[cfg_attr(not(feature = "reach-setup"), allow(dead_code))]
    Wait,
    /// The record of this conversation can be long. It is read from the disk
    /// before the host is locked again.
    Settle(u64),
}

struct HostDesk {
    host: Weak<Mutex<Host>>,
    live: Arc<Live>,
    question: Question,
}

impl HostDesk {
    /// Runs one step as often as it waits for another computer. After `limit`
    /// the step has to do with what is there.
    fn step<T>(
        &mut self,
        limit: Duration,
        mut run: impl FnMut(&mut Host, &mut Question) -> Result<Step<T>>,
    ) -> Result<T> {
        let until = Instant::now() + limit;
        loop {
            ensure!(!self.live.stopped(), STOPPED);
            let late = Instant::now() >= until;
            let saves = crate::save::Scope::open();
            let step = {
                let host = self.host.upgrade().context(CLOSING)?;
                let mut host = host.lock().map_err(|_| anyhow::anyhow!(CLOSING))?;
                ensure!(!host.shutting_down, CLOSING);
                host.recheck(&mut self.question)?;
                self.question.late = late;
                run(&mut host, &mut self.question)?
            };
            saves.wait()?;
            match step {
                Step::Done(value) => return Ok(value),
                Step::Settle(id) => {
                    let root = crate::codex::dev_home()?;
                    crate::cli::found::settle(&root, id, RECORD);
                    self.question.settled.insert(id);
                }
                Step::Wait if late => {
                    return Err(told("Another computer did not answer. Try again."));
                }
                Step::Wait => std::thread::sleep(PAUSE),
            }
        }
    }

    fn run(&mut self, name: &str, input: &Value) -> Result<String> {
        let (operation, input) = match registry::Call::read(name, input, &mut self.question)? {
            registry::Call::Said(text) => return Ok(text),
            registry::Call::Run(operation, input) => (operation, input),
        };
        self.live.stage(operation.stage());
        let value = self.step(OPERATION, |host, question| {
            host.operate(question, operation, &input)
        })?;
        Ok(match value {
            Value::String(text) => text,
            value => value.to_string(),
        })
    }
}

impl Desk for HostDesk {
    fn open(&mut self) -> Result<Opening> {
        self.live.stage(self.question.topic.stage());
        self.step(COMPUTERS, |host, question| host.gather(question))?;
        self.step(COMPUTERS, |host, question| host.excerpts(question))?;
        self.step(Duration::ZERO, |host, question| {
            host.opening(question).map(Step::Done)
        })
    }

    fn call(&mut self, name: &str, input: &Value) -> String {
        if self.question.calls == 0 || self.question.room == 0 {
            return FULL.into();
        }
        self.question.calls -= 1;
        let mut text = self.run(name, input).unwrap_or_else(|error| {
            error
                .downcast_ref::<Told>()
                .map_or_else(|| FAILED.to_owned(), |told| told.0.clone())
        });
        let most = RESULT.min(self.question.room);
        if let Some((at, _)) = text.char_indices().nth(most) {
            text.truncate(at);
            text.push_str(" [truncated]");
        }
        self.question.room = self.question.room.saturating_sub(text.chars().count());
        text
    }

    fn spent(&mut self, tokens: Tokens) {
        if let Some(host) = self.host.upgrade()
            && let Ok(mut host) = host.lock()
        {
            host.note_tokens(tokens);
        }
    }

    fn close(&mut self, text: &str) -> Result<(String, Outcome)> {
        self.step(Duration::ZERO, |host, question| {
            host.finish_question(question, text).map(Step::Done)
        })
    }
}

/// For a request whose answer nobody reads.
fn nothing() -> Response {
    Response::Done {
        text: String::new(),
        show: None,
        setting: None,
    }
}

impl Host {
    /// The work behind one question. Nothing of it stays in the host if
    /// nobody waits for the answer.
    pub(super) fn work_job(
        &mut self,
        viewer: Viewer,
        context: &str,
        folder: &Path,
        words: &str,
    ) -> Result<Job> {
        let mut question = Question::new(viewer, context, folder, words);
        self.recheck(&mut question)?;
        let live = Arc::new(Live::default());
        Ok(Job {
            desk: Box::new(HostDesk {
                host: self.me.clone(),
                live: live.clone(),
                question,
            }),
            live,
        })
    }

    /// The connection, the grant and the permissions as they are now.
    fn recheck(&mut self, question: &mut Question) -> Result<()> {
        if question.fresh() {
            return Ok(());
        }
        let connection = self.geni.connection()?;
        ensure!(
            connection.context.as_deref() == Some(&question.context),
            "The Geni connection changed. Open Ask Geni again."
        );
        question.rights = self.rights(&question.viewer)?;
        question.name = connection
            .assistant
            .map_or_else(|| "Geni".to_owned(), |identity| identity.name);
        question.checked();
        Ok(())
    }

    pub(super) fn geni_work(
        &mut self,
        client: u64,
        context: String,
        folder: PathBuf,
        request: Request,
    ) -> Result<Response> {
        if let Request::Watch { ticket } = &request {
            let progress = ticket
                .parse()
                .ok()
                .and_then(|ticket| self.geni.progress(client, ticket))
                .context("This question is no longer open.")?;
            return Ok(Response::Progress { progress });
        }
        self.work_request(Viewer::Window(client), &context, &folder, request)
    }

    /// The same requests from a window and from a paired phone.
    fn work_request(
        &mut self,
        viewer: Viewer,
        context: &str,
        folder: &Path,
        request: Request,
    ) -> Result<Response> {
        let mut question = Question::new(viewer, context, folder, "");
        self.recheck(&mut question)?;
        let mut kept = false;
        let result = match request {
            Request::Watch { .. } => anyhow::bail!("This question is no longer open."),
            Request::Prepare { wish } => self.prepare_wish(&mut question, wish),
            Request::Apply { ticket, decision } => {
                let result = self.apply_review(&mut question, &ticket, &decision);
                kept = self.geni_work.reviews.contains_key(&ticket);
                result
            }
            Request::Check { ticket } => self.check_wait(&mut question, &ticket),
            Request::Discard { ticket } => {
                self.discard_review(&question, &ticket);
                Ok(nothing())
            }
            Request::Read { insights } => self.read_insights(&insights).map(|()| nothing()),
            Request::Overview => self.work_overview(&mut question),
            Request::Activity { before } => self.earlier_entries(&mut question, before),
            Request::Sessions => self.work_sessions(&mut question),
            Request::Session { target } => self.work_session(&mut question, &target),
            Request::Dismiss { insight } => {
                self.dismiss_insight(&question, &insight)?;
                self.work_overview(&mut question)
            }
        };
        result.or_else(|error| match error.downcast::<Told>() {
            Ok(Told(text)) => Ok(Response::Changed { text, kept }),
            Err(error) => Err(error),
        })
    }

    /// Once a second. YOLO that Geni turned on ends by itself.
    pub(super) fn tick_work(&mut self) {
        self.end_yolo();
        self.note_decisions();
        review::expire(&mut self.geni_work);
    }
}
