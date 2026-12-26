//! Long transcripts in this window. The state of a meeting brings the first
//! page of each, and another one comes when someone turns to it. So the
//! window never lays out more than a page.
use crate::launcher::refresh::Errand;
use std::collections::BTreeMap;
use togle_native_host::Client;
use togle_native_terminal::pages::calendar::Pages;
use togle_session::{Action, MeetingAudio, MeetingClip, Reply};

/// Which words show together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// One recording.
    Clip(u64),
    /// Everything after a recording.
    After(u64),
}

/// The recording that a page is from, the page of it, how many it had, and
/// whether all of it was written down then.
type Source = (u64, u32, u32, bool);

fn source(clip: &MeetingClip, page: u32) -> Source {
    (clip.id, page, clip.pages, clip.transcript.is_some())
}

/// The page that someone turned to.
struct Open {
    at: u32,
    of: Source,
    /// None for the first page of a recording.
    text: Option<String>,
}

/// Who waits for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asks {
    /// Someone at the page of the meeting.
    Page,
    /// Someone at the panel of the last meeting.
    Panel,
    /// The page is open already and has other words now.
    Nobody,
}

/// A page that is on its way.
struct Turn {
    at: u32,
    of: Source,
    asks: Asks,
    read: Errand,
}

#[derive(Default)]
pub(super) struct Reading {
    open: BTreeMap<(u64, Part), Open>,
    turns: BTreeMap<(u64, Part), Turn>,
}

/// What is written down of a recording, also when the rest still waits.
pub(super) fn written(clip: &MeetingClip) -> Option<&str> {
    clip.transcript.as_deref().or(clip.so_far.as_deref())
}

/// The recordings that have words, with the number of their pages.
fn rows(audio: &MeetingAudio, part: Part) -> impl Iterator<Item = (&MeetingClip, u32)> {
    let clips = audio.clips.iter().filter(move |clip| match part {
        Part::Clip(id) => clip.id == id,
        Part::After(id) => clip.id > id,
    });
    let spoken = |clip: &&MeetingClip| written(clip).is_some_and(|text| !text.trim().is_empty());
    clips.filter(spoken).map(|clip| (clip, clip.pages.max(1)))
}

/// The recording with this page of all of them, and its own page.
fn place(audio: &MeetingAudio, part: Part, at: u32) -> Option<(&MeetingClip, u32)> {
    let mut rest = at;
    for (clip, pages) in rows(audio, part) {
        if rest < pages {
            return Some((clip, rest));
        }
        rest -= pages;
    }
    None
}

impl Reading {
    /// The words that show now, and which page of them when there are more.
    pub fn text(&self, meeting: u64, audio: &MeetingAudio, part: Part) -> (String, Option<Pages>) {
        let of: u32 = rows(audio, part).map(|(_, pages)| pages).sum();
        // Short recordings show together.
        if rows(audio, part).all(|(_, pages)| pages == 1) {
            let words = rows(audio, part).filter_map(|(clip, _)| written(clip));
            return (words.collect::<Vec<_>>().join("\n"), None);
        }
        let open = self.open.get(&(meeting, part));
        let turns = self.turns.get(&(meeting, part));
        let turns = turns.is_some_and(|turn| turn.asks != Asks::Nobody);
        let turned = open.and_then(|open| {
            let (clip, page) = place(audio, part, open.at)?;
            let text = match page {
                0 => written(clip)?.to_owned(),
                _ => open.text.clone()?,
            };
            Some((text, open.at))
        });
        let first = || {
            let (clip, _) = place(audio, part, 0)?;
            Some((written(clip)?.to_owned(), 0))
        };
        let (text, at) = turned.or_else(first).unwrap_or_default();
        (text, Some(Pages { at, of, turns }))
    }

    /// The open pages whose recording has other words now.
    fn stale(&self, meeting: u64, audio: &MeetingAudio) -> Vec<(Part, u32)> {
        let open = self.open.iter().filter(|((of, _), _)| *of == meeting);
        let stale = open.filter(|((_, part), open)| {
            let now = place(audio, *part, open.at);
            now.is_some_and(|(clip, page)| page > 0 && open.of != source(clip, page))
        });
        stale.map(|((_, part), open)| (*part, open.at)).collect()
    }

    /// Reads the open pages again after more of a meeting was written down.
    pub fn renew(&mut self, client: &mut Client, meeting: u64, audio: &MeetingAudio) {
        for (part, at) in self.stale(meeting, audio) {
            // The page that someone turns to now is the newer wish.
            if !self.turns.contains_key(&(meeting, part)) {
                self.turn(client, meeting, audio, part, at, Asks::Nobody);
            }
        }
    }

    /// Turns to a page. The last one stays until this one is there.
    pub fn turn(
        &mut self,
        client: &mut Client,
        meeting: u64,
        audio: &MeetingAudio,
        part: Part,
        at: u32,
        asks: Asks,
    ) {
        let Some((clip, page)) = place(audio, part, at) else {
            return;
        };
        let (key, of) = ((meeting, part), source(clip, page));
        if page == 0 {
            self.turns.remove(&key);
            let text = None;
            self.open.insert(key, Open { at, of, text });
            return;
        }
        let same = |turn: &Turn| turn.asks == asks && turn.at == at && turn.of == of;
        if self.turns.get(&key).is_some_and(same) {
            return;
        }
        let (id, clip) = (meeting, clip.id);
        let read = Errand::start(client, Action::MeetingTranscriptPage { id, clip, page });
        let turn = Turn { at, of, asks, read };
        self.turns.insert(key, turn);
    }

    /// Takes the pages that are there. Returns what went wrong, with the
    /// meeting and who asked.
    pub fn settle(&mut self, client: &Client) -> Vec<(u64, Asks, String)> {
        let mut problems = Vec::new();
        let Self { open, turns } = self;
        turns.retain(|key, turn| {
            let reply = match turn.asks {
                Asks::Nobody => turn.read.ready(client),
                Asks::Page | Asks::Panel => turn.read.take(client),
            };
            let Some(reply) = reply else { return true };
            let problem = match reply {
                Ok(Reply::MeetingTranscriptPage(one)) => {
                    let (at, of, text) = (turn.at, turn.of, Some(one.text));
                    open.insert(*key, Open { at, of, text });
                    return false;
                }
                Ok(Reply::Error(error)) => error,
                _ => "Could not read this part of the transcript.".into(),
            };
            problems.push((key.0, turn.asks, problem));
            false
        });
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: u64, text: &str, pages: u32) -> MeetingClip {
        MeetingClip {
            id,
            seconds: 30,
            transcript: Some(text.into()),
            pages,
            ..Default::default()
        }
    }

    #[test]
    fn a_page_stays_until_the_next_one_is_there() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("The recording is gone.".into())));
        let (mut client, _window) = host.client();
        let audio = MeetingAudio {
            clips: vec![clip(4, "Good morning.", 3)],
            ..Default::default()
        };
        let (mut reading, part) = (Reading::default(), Part::Clip(4));
        reading.turn(&mut client, 7, &audio, part, 1, Asks::Page);
        reading.turn(&mut client, 7, &audio, part, 1, Asks::Page);
        let pages = |turns| {
            Some(Pages {
                at: 0,
                of: 3,
                turns,
            })
        };
        for _ in 0..20 {
            assert!(reading.settle(&client).is_empty());
            let shown = reading.text(7, &audio, part);
            assert_eq!(shown, ("Good morning.".into(), pages(true)));
        }
        host.hold(false);
        let problems = Held::until(|| {
            let problems = reading.settle(&client);
            (!problems.is_empty()).then_some(problems)
        });
        let why = "The recording is gone.".to_owned();
        assert_eq!(problems, [(7, Asks::Page, why)]);
        assert_eq!(reading.text(7, &audio, part).1, pages(false));
        assert_eq!(host.asked(), ["MeetingTranscriptPage"]);
    }

    #[test]
    fn short_recordings_show_together_and_long_ones_page_by_page() {
        let mut reading = Reading::default();
        let mut audio = MeetingAudio {
            clips: vec![clip(1, "One.", 0), clip(2, " ", 0), clip(3, "Three.", 1)],
            ..Default::default()
        };
        let all = Part::After(0);
        assert_eq!(reading.text(7, &audio, all), ("One.\nThree.".into(), None));
        assert_eq!(reading.text(7, &audio, Part::After(1)).0, "Three.");
        assert_eq!(
            reading.text(7, &audio, Part::After(3)),
            (String::new(), None)
        );

        audio.clips.push(clip(1_000, "A long one", 5));
        let turns = false;
        let page = |at| Some(Pages { at, of: 7, turns });
        assert_eq!(reading.text(7, &audio, all), ("One.".into(), page(0)));
        let long = Part::Clip(1_000);
        let first = Some(Pages {
            at: 0,
            of: 5,
            turns,
        });
        assert_eq!(reading.text(7, &audio, long), ("A long one".into(), first));
        let place = |at| place(&audio, all, at).map(|(clip, page)| (clip.id, page));
        assert_eq!([place(1), place(2)], [Some((3, 0)), Some((1_000, 0))]);
        assert_eq!([place(6), place(7)], [Some((1_000, 4)), None]);

        let text = Some("The end".to_owned());
        let of = (1_000, 4, 5, true);
        reading.open.insert((7, all), Open { at: 6, of, text });
        assert_eq!(reading.text(7, &audio, all), ("The end".into(), page(6)));
        // It is read again only when its recording has other words.
        assert!(reading.stale(7, &audio).is_empty() && reading.stale(8, &audio).is_empty());
        audio.clips[3].pages = 6;
        assert_eq!(reading.stale(7, &audio), [(all, 6)]);
        audio.clips[3].pages = 5;
        // Another meeting begins at its start, and so does a list that
        // became shorter.
        assert_eq!(reading.text(8, &audio, all).1, page(0));
        audio.clips.remove(0);
        assert_eq!(reading.text(7, &audio, all).0, "Three.");
        // The rest of this one still waits.
        audio.clips[2].so_far = audio.clips[2].transcript.take();
        assert_eq!(reading.text(7, &audio, long), ("A long one".into(), first));
    }
}
