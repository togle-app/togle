//! The work around saved calls: notes and names that Geni writes, searches, and changes by the person.
//!
//! Everything slow runs on a thread of its own. Its answer is taken by `tick` or by the next question of a window, and only
//! while the call is still what it was when the work began.
use super::{Calls, now, writing};
use crate::geni::writing::Writer;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use togle_session::calls::{
    Call, CallHit, CallNotes, CallOffer, CallRow, NOTES_LIMIT, NamedBy, NotesState, NotesTemplate,
    OWN_NOTES_LIMIT, TitledBy, todos,
};

const TOGETHER: usize = 3;
/// Notes start this long after a call, so that the last words are in it.
const SETTLE: Duration = Duration::from_millis(1_500);
/// While another call runs, nothing else asks the AI.
const POSTPONE: Duration = Duration::from_secs(15);
const NAME_AFTER: Duration = Duration::from_secs(10);
const NAME_AGAIN: i64 = 30 * 60_000;
const SEARCHES: usize = 4;
const SEARCH_KEPT: Duration = Duration::from_secs(10);
const SWEEP_EVERY: Duration = Duration::from_secs(24 * 3_600);

struct Job {
    revision: u64,
    source: String,
    template: NotesTemplate,
    by: String,
    stop: Arc<AtomicBool>,
    answer: Receiver<Result<String>>,
}

struct Naming {
    call: u64,
    key: String,
    answer: Receiver<Result<Option<String>>>,
}

struct Search {
    query: String,
    begun: Instant,
    work: Option<Receiver<Vec<CallHit>>>,
    hits: Vec<CallHit>,
}

pub(crate) struct Desk {
    pub store: Calls,
    jobs: BTreeMap<u64, Job>,
    /// Calls that get notes on their own, and when.
    due: BTreeMap<u64, Instant>,
    naming: Option<Naming>,
    unnamed: Vec<u64>,
    name_at: Option<Instant>,
    searches: Vec<Search>,
    offers: BTreeMap<u64, (u64, Vec<String>)>,
    swept: Option<Instant>,
}

impl Desk {
    pub fn new(store: Calls) -> Self {
        Self {
            store,
            jobs: BTreeMap::new(),
            due: BTreeMap::new(),
            naming: None,
            unnamed: Vec::new(),
            name_at: None,
            searches: Vec::new(),
            offers: BTreeMap::new(),
            swept: None,
        }
    }

    /// Notes are being written, so the host must not stop now.
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub fn list(&mut self) -> Result<Vec<CallRow>> {
        self.collect();
        let rows = self.store.rows()?;
        for id in self.store.unnamed(now()) {
            if self.unnamed.len() < 50 && !self.unnamed.contains(&id) {
                self.unnamed.push(id);
            }
        }
        if !self.unnamed.is_empty() && self.name_at.is_none() {
            self.name_at = Some(Instant::now() + NAME_AFTER);
        }
        Ok(rows)
    }

    /// Has the notes written. `revision` is the one the person saw; nothing means that Togle asks on its own.
    pub fn write(
        &mut self,
        id: u64,
        template: Option<NotesTemplate>,
        seen: Option<Option<u64>>,
        writer: impl FnOnce() -> Result<Writer>,
    ) -> Result<()> {
        self.collect();
        if self.jobs.contains_key(&id) {
            return Ok(());
        }
        ensure!(
            self.jobs.len() < TOGETHER,
            "Other notes are being written. Try again when they are ready."
        );
        let call = self.store.get(id)?;
        ensure!(
            !call.is_live(),
            "End this call before generating its notes."
        );
        ensure!(
            !call.lines.is_empty(),
            "No transcript was saved for this call."
        );
        let before = call.notes.clone().unwrap_or_default();
        let template = template.unwrap_or(before.template);
        let source = writing::source(&call, template)?;
        match seen {
            Some(seen) => ensure!(
                seen == call.notes.as_ref().map(|notes| notes.revision),
                "These notes changed. Reopen them before generating again."
            ),
            None => {
                let settled = before.source.as_ref() == Some(&source)
                    && matches!(before.state, NotesState::Ready | NotesState::Failed);
                if before.edited || settled {
                    return Ok(());
                }
            }
        }
        let writer = if writing::chunks(&call).len() > writing::MOST_CHUNKS {
            Err(anyhow::anyhow!(writing::TOO_LONG))
        } else {
            writer()
        };
        let revision = before.revision + 1;
        let writer = match writer {
            Ok(writer) => writer,
            Err(error) => {
                let problem = error.to_string();
                self.store.change(id, |call| {
                    call.notes = Some(CallNotes {
                        state: NotesState::Failed,
                        template,
                        revision,
                        source: Some(source),
                        problem: Some(problem),
                        ..before
                    });
                    Ok(())
                })?;
                return if seen.is_some() { Err(error) } else { Ok(()) };
            }
        };
        let by = writer.label().to_owned();
        let call = self.store.change(id, |call| {
            call.notes = Some(CallNotes {
                state: NotesState::Writing,
                template,
                revision,
                source: Some(source.clone()),
                problem: None,
                ..before
            });
            Ok(())
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        let (send, answer) = channel();
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("call-notes".into())
            .spawn(move || {
                let _ = send.send(writing::notes(&writer, &call, template, &stopped));
            })?;
        self.jobs.insert(
            id,
            Job {
                revision,
                source,
                template,
                by,
                stop,
                answer,
            },
        );
        Ok(())
    }

    /// Stops the writing. The notes from before stay.
    pub fn stop(&mut self, id: u64) -> Result<()> {
        let Some(job) = self.jobs.remove(&id) else {
            return Ok(());
        };
        job.stop.store(true, Ordering::Release);
        self.settle(id, &job, None)
    }

    /// Takes the answers that arrived.
    fn collect(&mut self) {
        let mut done = Vec::new();
        for (&id, job) in &self.jobs {
            match job.answer.try_recv() {
                Ok(answer) => done.push((id, answer)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => done.push((
                    id,
                    Err(anyhow::anyhow!(
                        "The model did not return usable notes. Try again."
                    )),
                )),
            }
        }
        for (id, answer) in done {
            if let Some(job) = self.jobs.remove(&id) {
                // A call that was deleted meanwhile takes its answer with it.
                let _ = self.settle(id, &job, Some(answer));
            }
        }
        self.collect_name();
    }

    /// Puts an answer into the call. Without an answer, or for a call that changed, the notes only stop being written.
    fn settle(&mut self, id: u64, job: &Job, answer: Option<Result<String>>) -> Result<()> {
        let call = self.store.get(id)?;
        if call.notes.as_ref().map(|notes| notes.revision) != Some(job.revision) {
            return Ok(());
        }
        let current = !call.is_live() && writing::source(&call, job.template)? == job.source;
        self.store.change(id, |call| {
            let notes = call.notes.get_or_insert_default();
            notes.revision += 1;
            match answer.filter(|_| current) {
                Some(Ok(text)) => {
                    notes.text = text;
                    notes.state = NotesState::Ready;
                    notes.edited = false;
                    notes.at = Some(now());
                    notes.by = Some(job.by.clone());
                    notes.problem = None;
                }
                Some(Err(error)) => {
                    notes.state = NotesState::Failed;
                    notes.problem = Some(error.to_string());
                }
                None => {
                    notes.state = if notes.text.trim().is_empty() {
                        NotesState::Idle
                    } else {
                        NotesState::Ready
                    };
                    notes.source = None;
                    notes.problem = None;
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Notes that the person changed. Togle does not write over them on its own.
    pub fn save_notes(&mut self, id: u64, seen: Option<u64>, text: String) -> Result<()> {
        self.collect();
        ensure!(
            text.chars().count() <= NOTES_LIMIT,
            "Keep meeting notes under 60,000 characters."
        );
        self.store.change(id, |call| {
            ensure!(
                seen == call.notes.as_ref().map(|notes| notes.revision),
                "These notes changed. Reopen them before saving."
            );
            let notes = call.notes.get_or_insert_default();
            notes.text = text;
            notes.state = NotesState::Ready;
            notes.revision += 1;
            notes.edited = true;
            notes.problem = None;
            Ok(())
        })?;
        self.drop_job(id);
        Ok(())
    }

    pub fn save_own_notes(&mut self, id: u64, before: &str, text: String) -> Result<()> {
        self.collect();
        ensure!(
            text.chars().count() <= OWN_NOTES_LIMIT,
            "Keep personal notes under 20,000 characters."
        );
        self.store.change(id, |call| {
            ensure!(
                call.own_notes == before,
                "Your notes changed. Reopen them before saving."
            );
            call.own_notes = text;
            if let Some(notes) = &mut call.notes {
                notes.revision += 1;
                notes.state = if notes.text.trim().is_empty() {
                    NotesState::Idle
                } else {
                    NotesState::Ready
                };
                notes.source = None;
                notes.problem = None;
            }
            Ok(())
        })?;
        self.drop_job(id);
        Ok(())
    }

    fn drop_job(&mut self, id: u64) {
        if let Some(job) = self.jobs.remove(&id) {
            job.stop.store(true, Ordering::Release);
        }
    }

    /// Gives a voice its name on every line. The notes are written again with it, unless the person changed them.
    pub fn name(&mut self, id: u64, voice: &str, name: &str) -> Result<()> {
        let name: String = name
            .chars()
            .filter(|letter| !letter.is_control() && !matches!(letter, '[' | ']' | '<' | '>'))
            .collect::<String>()
            .trim()
            .chars()
            .take(60)
            .collect();
        ensure!(!name.is_empty(), "Enter a speaker name.");
        let call = self.store.change(id, |call| {
            let mut found = false;
            for line in &mut call.lines {
                if let Some(other) = line.voice.as_mut().filter(|other| other.id == voice) {
                    if other.name.as_ref() != Some(&name) {
                        other.person = None;
                    }
                    other.name = Some(name.clone());
                    other.named_by = Some(NamedBy::User);
                    found = true;
                }
            }
            ensure!(found, "That speaker is no longer in this call.");
            Ok(())
        })?;
        if !call.is_live() {
            self.notes_later(id);
        }
        Ok(())
    }

    /// Has the notes of a call written soon, if the person wants that.
    pub fn notes_later(&mut self, id: u64) {
        if self.store.automatic_notes() {
            self.due.insert(id, Instant::now() + SETTLE);
        }
    }

    pub fn remove(&mut self, id: u64) -> Result<()> {
        self.store.remove(id)?;
        self.drop_job(id);
        self.due.remove(&id);
        self.offers.remove(&id);
        self.unnamed.retain(|other| *other != id);
        if self.naming.as_ref().is_some_and(|naming| naming.call == id) {
            self.naming = None;
        }
        self.searches.clear();
        Ok(())
    }

    /// What the notes of the calls since `midnight` ask of the person.
    pub fn offers(&mut self, midnight: i64) -> Result<Vec<CallOffer>> {
        let mut offers = Vec::new();
        for row in self.store.rows()? {
            let today = row.ended_at.unwrap_or(row.started_at) >= midnight;
            if !today || row.notes != NotesState::Ready || !row.has_notes {
                continue;
            }
            if self
                .offers
                .get(&row.id)
                .is_none_or(|(version, _)| *version != row.version)
            {
                let open = self.store.get(row.id)?.open_todos();
                self.offers.insert(row.id, (row.version, open));
            }
            for text in &self.offers[&row.id].1 {
                offers.push(CallOffer {
                    call: row.id,
                    title: row.title.clone(),
                    text: text.clone(),
                });
            }
        }
        Ok(offers)
    }

    /// The person added this to-do to their list, or does not want it. It must still be in the notes.
    pub fn check_todo(&mut self, id: u64, text: &str) -> Result<Call> {
        let call = self.store.get(id)?;
        ensure!(
            call.open_todos().iter().any(|open| todos::same(open, text)),
            "The meeting notes changed. Review the current suggestions."
        );
        Ok(call)
    }

    pub fn handle_todo(&mut self, id: u64, text: &str) -> Result<()> {
        self.store.change(id, |call| {
            call.handled.push(text.to_owned());
            Ok(())
        })?;
        Ok(())
    }

    /// The calls with these words, or nothing while the search still runs.
    pub fn find(&mut self, query: &str) -> Result<Option<Vec<CallHit>>> {
        let query: String = query.trim().chars().take(200).collect();
        if query.is_empty() {
            return Ok(Some(Vec::new()));
        }
        self.searches
            .retain(|search| search.work.is_some() || search.begun.elapsed() < SEARCH_KEPT);
        if let Some(search) = self
            .searches
            .iter_mut()
            .find(|search| search.query == query)
        {
            if let Some(work) = &search.work {
                match work.try_recv() {
                    Ok(hits) => search.hits = hits,
                    Err(TryRecvError::Empty) => return Ok(None),
                    Err(TryRecvError::Disconnected) => {}
                }
                search.work = None;
                search.begun = Instant::now();
            }
            return Ok(Some(search.hits.clone()));
        }
        let finder = self.store.finder()?;
        let (send, work) = channel();
        let words = query.clone();
        std::thread::Builder::new()
            .name("call-search".into())
            .spawn(move || {
                let _ = send.send(finder.find(&words));
            })?;
        if self.searches.len() == SEARCHES {
            self.searches.remove(0);
        }
        self.searches.push(Search {
            query,
            begun: Instant::now(),
            work: Some(work),
            hits: Vec::new(),
        });
        Ok(None)
    }

    /// Runs about once a second: saves the running call, takes answers and starts what is due.
    pub fn tick(&mut self, writer: &mut dyn FnMut() -> Result<Writer>) {
        self.store.tick();
        self.collect();
        if self.swept.is_none_or(|at| at.elapsed() >= SWEEP_EVERY) {
            self.swept = Some(Instant::now());
            self.store.sweep();
        }
        for id in self.store.take_ended() {
            self.notes_later(id);
        }
        let calling = self.store.running().is_some();
        let due: Vec<_> = self
            .due
            .iter()
            .filter(|(_, at)| **at <= Instant::now())
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            if calling || self.jobs.len() >= TOGETHER {
                self.due.insert(id, Instant::now() + POSTPONE);
                continue;
            }
            self.due.remove(&id);
            // A call without words has no notes, and one that is gone needs none.
            let _ = self.write(id, None, None, &mut *writer);
        }
        if self.name_at.is_some_and(|at| at <= Instant::now()) && self.naming.is_none() {
            self.name_at = None;
            self.name_next(calling, writer);
        }
    }

    fn name_next(&mut self, calling: bool, writer: &mut dyn FnMut() -> Result<Writer>) {
        let Some(&id) = self.unnamed.first() else {
            return;
        };
        if calling || self.jobs.contains_key(&id) || self.due.contains_key(&id) {
            self.name_at = Some(Instant::now() + POSTPONE);
            return;
        }
        self.unnamed.remove(0);
        let mut wait = SETTLE;
        if let Ok(call) = self.store.get(id)
            && call.titled_by == TitledBy::Nobody
            && !call.is_live()
        {
            if writing::can_be_named(&call) {
                let input = writing::title_input(&call);
                let key = writing::title_key(&input);
                match writer() {
                    Ok(writer) => {
                        let (send, answer) = channel();
                        std::thread::spawn(move || {
                            let _ = send.send(writing::call_title(&writer, input));
                        });
                        self.naming = Some(Naming {
                            call: id,
                            key,
                            answer,
                        });
                        return;
                    }
                    Err(_) => {
                        let _ = self.store.asked_name(id, Some(now() + NAME_AGAIN));
                        wait = Duration::from_secs(60);
                    }
                }
            } else {
                let _ = self.store.asked_name(id, None);
            }
        }
        if !self.unnamed.is_empty() {
            self.name_at = Some(Instant::now() + wait);
        }
    }

    fn collect_name(&mut self) {
        let Some(naming) = &self.naming else {
            return;
        };
        let answer = match naming.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("No title")),
            Ok(answer) => answer,
        };
        let Some(naming) = self.naming.take() else {
            return;
        };
        let retry = answer.is_err().then(|| now() + NAME_AGAIN);
        if let Ok(Some(title)) = answer {
            // A name that the person gave, or newer notes, always win.
            let _ = self.store.change(naming.call, |call| {
                ensure!(
                    !call.is_live()
                        && writing::title_key(&writing::title_input(call)) == naming.key,
                    "The call changed"
                );
                call.name_after(Some(&title));
                Ok(())
            });
        }
        let _ = self.store.asked_name(naming.call, retry);
        if !self.unnamed.is_empty() {
            let wait = if retry.is_some() {
                Duration::from_secs(60)
            } else {
                SETTLE
            };
            self.name_at = Some(Instant::now() + wait);
        }
    }

    /// Saves the call as a text file where the person wants it.
    pub fn export(&mut self, id: u64, path: &std::path::Path) -> Result<()> {
        ensure!(
            path.is_absolute() && path.file_name().is_some(),
            "Choose where to save the file."
        );
        let text = super::export::markdown(&self.store.get(id)?);
        let folder = path.parent().context("Choose where to save the file.")?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.persist(path)?;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn hurry(&mut self) {
        let now = Instant::now();
        for at in self.due.values_mut() {
            *at = now;
        }
        if self.name_at.is_some() {
            self.name_at = Some(now);
        }
    }

    #[cfg(test)]
    pub(super) fn wait(&mut self) {
        let end = Instant::now() + Duration::from_secs(10);
        while (self.busy() || self.naming.is_some()) && Instant::now() < end {
            self.collect();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!self.busy() && self.naming.is_none());
    }
}
