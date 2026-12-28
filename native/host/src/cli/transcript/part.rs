//! A real conversation can take more than a gigabyte. Chat opens its newest
//! part and reads an older one when somebody asks for it. The agent's own
//! record stays the only copy of what is not on screen.
use super::{
    Archive, Cursor, Message, Provider, Read, ResumeRecord, count, hermes, jsonl, turn::Phase,
};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    fs::File,
    sync::Mutex,
    time::{Duration, Instant},
};
use togle_session::ChatPage;

/// The first step back in a file, and the longest one.
const STEP: u64 = 1024 * 1024;
const MOST: u64 = 64 * 1024 * 1024;
/// Cards that fill a page. A part with fewer looks further back.
const ENOUGH: usize = 40;
/// Hermes keeps rows in a database.
const ROWS: i64 = 200;

impl Read {
    /// Everything up to `until`, or up to the last complete record.
    fn all(&mut self) -> Result<Vec<Message>> {
        let mut messages = Vec::new();
        loop {
            let start = self.cursor.offset;
            if self.source.binding.provider == Provider::Antigravity {
                super::agy::read(self)?;
            } else if self.source.binding.provider == Provider::Hermes {
                hermes::read(self)?;
            } else {
                jsonl::read(self)?;
            }
            messages.append(&mut self.messages);
            if self.cursor.offset == start {
                return Ok(messages);
            }
        }
    }
}

/// Records from one place on, up to `until`.
fn read(source: &ResumeRecord, from: u64, until: Option<u64>) -> Result<(Vec<Message>, Cursor)> {
    let mut cursor = Cursor::default();
    cursor.bind(source)?;
    let mut input = Read {
        source: source.clone(),
        cursor,
        messages: Vec::new(),
        more: false,
        until,
    };
    if matches!(
        source.binding.provider,
        Provider::Hermes | Provider::Antigravity
    ) {
        input.cursor.offset = from.saturating_sub(1);
    } else if from > 0 {
        let mut file = File::open(source.file()?)?;
        jsonl::begin(&mut input, &mut file)?;
        input.cursor.offset = from;
        input.cursor.anchor = jsonl::anchor(&mut file, from)?;
    }
    let messages = input.all()?;
    Ok((messages, input.cursor))
}

fn cards(messages: &[Message]) -> usize {
    let shown = |message: &&Message| {
        matches!(message.phase, Phase::Final | Phase::Pending)
            && (!message.text.is_empty() || message.images > 0)
    };
    messages.iter().filter(shown).count()
}

struct Part {
    messages: Vec<Message>,
    cursor: Cursor,
    /// Records that begin before this place are not in it.
    from: u64,
}

impl Part {
    /// The newest records that begin before `until`, enough for a page.
    fn before(source: &ResumeRecord, until: Option<u64>) -> Result<Self> {
        let mut part = if matches!(
            source.binding.provider,
            Provider::Hermes | Provider::Antigravity
        ) {
            let from = if source.binding.provider == Provider::Antigravity {
                super::agy::back(source, until, ROWS)?
            } else {
                hermes::back(source, until, ROWS)?
            };
            let (messages, cursor) = read(source, from, until)?;
            Self {
                messages,
                cursor,
                from,
            }
        } else {
            let mut file = File::open(source.file()?)?;
            let size = file.metadata()?.len();
            let end = until.unwrap_or(size).min(size);
            let mut step = STEP;
            loop {
                let from = jsonl::record_from(&mut file, end.saturating_sub(step))?;
                let (messages, cursor) = read(source, from, until)?;
                if from == 0 || step >= MOST || cards(&messages) >= ENOUGH {
                    break Self {
                        messages,
                        cursor,
                        from,
                    };
                }
                step *= 4;
            }
        };
        part.begin_with_a_request();
        Ok(part)
    }

    /// A page reads better when it starts with what a person asked.
    fn begin_with_a_request(&mut self) {
        let asked = |message: &Message| message.user && message.phase == Phase::Final;
        if self.from > 0
            && let Some(first) = self.messages.iter().position(asked)
            && cards(&self.messages[first..]) >= ENOUGH / 4
        {
            self.messages.drain(..first);
            self.from = self.messages[0].position;
        }
    }
}

impl Archive {
    /// Fill an empty record with the newest part of its conversation, or add
    /// what its agent wrote since the last look. The other looks also count
    /// what the agent used before that part.
    pub(in crate::cli) fn follow_found(&mut self, line: &mut Option<String>) -> Result<()> {
        let source = self.resume.clone().context("No saved conversation")?;
        if self.progress.empty() {
            let mut part = Part::before(&source, None)?;
            count::size(&source, &mut part.cursor);
            self.merge(part.messages).apply(line);
            self.progress.cursor = part.cursor;
            self.progress.from = part.from;
            return Ok(());
        }
        let mut input = Read {
            source,
            cursor: self.progress.cursor.clone(),
            messages: Vec::new(),
            more: false,
            until: None,
        };
        let messages = input.all()?;
        self.merge(messages).apply(line);
        // The conversation goes on without these figures.
        let _ = count::earlier(&input.source, &mut input.cursor);
        count::size(&input.source, &mut input.cursor);
        self.progress.cursor = input.cursor;
        Ok(())
    }

    /// The part before a card, when only the agent's record has it.
    pub(in crate::cli) fn older(&self, before: &str) -> Option<Older> {
        let until = match self.messages.iter().position(|card| card.id == before) {
            Some(0) => self.progress.older(&self.messages)?,
            Some(_) => return None,
            None => before.strip_prefix("cli-")?.parse().ok()?,
        };
        let source = self.resume.clone().filter(|_| until > 0)?;
        Some(Older { source, until })
    }

    pub(in crate::cli) fn page_before(&self, before: &str) -> Result<ChatPage> {
        if let Some(older) = self.older(before) {
            return older.page();
        }
        let mut page = crate::chat_history::before(&self.messages, before)?;
        let id = |cards: &[togle_session::ChatMessage]| cards.first().map(|card| card.id.clone());
        page.earlier |=
            self.progress.has_older(&self.messages) && id(&page.messages) == id(&self.messages);
        Ok(page)
    }
}

/// Cards right before a place in the agent's record. Reading them can take a
/// while, so `load` does it before the answer is needed.
#[derive(Clone)]
pub(crate) struct Older {
    source: ResumeRecord,
    until: u64,
}

struct Kept {
    key: String,
    until: u64,
    read: Instant,
    page: ChatPage,
}

/// The pages that were read last.
static PAGES: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());
const MOST_KEPT: usize = 16;
const KEPT_FOR: Duration = Duration::from_secs(60);

impl Older {
    pub(crate) fn load(&self) {
        let _ = self.page();
    }

    fn page(&self) -> Result<ChatPage> {
        let mut place = Cursor::default();
        place.bind(&self.source)?;
        let key = place.key;
        let known = |kept: &&Kept| {
            kept.key == key && kept.until == self.until && kept.read.elapsed() < KEPT_FOR
        };
        if let Some(kept) = PAGES.lock().unwrap().iter().find(known) {
            return Ok(kept.page.clone());
        }
        let page = self.read()?;
        let mut pages = PAGES.lock().unwrap();
        pages.truncate(MOST_KEPT - 1);
        pages.push_front(Kept {
            key,
            until: self.until,
            read: Instant::now(),
            page: page.clone(),
        });
        Ok(page)
    }

    fn read(&self) -> Result<ChatPage> {
        let mut until = self.until;
        loop {
            let part = Part::before(&self.source, Some(until))?;
            let mut shown = Archive::blank(&self.source);
            shown.merge(part.messages);
            // A long run of steps has no words for Chat. Go on before it.
            if shown.messages.is_empty() && part.from > 0 && part.from < until {
                until = part.from;
                continue;
            }
            let mut page = crate::chat_history::recent(&shown.messages);
            page.earlier |= part.from > 0 && !page.messages.is_empty();
            return Ok(page);
        }
    }
}
