//! The meeting that the open letter asks for: what the Calendar needs to know
//! of it, and what someone does with the times on its card.
use super::{Note, ServicePanel};
use crate::services::{LetterKey, ServiceDestination};
use std::collections::BTreeMap;
use togle_native_terminal::pages::inbox::{Times, TimesAction};
use togle_session::planner::MeetingRequest;

pub(crate) struct Asked {
    pub key: LetterKey,
    /// The subject of the letter.
    pub title: String,
    pub request: MeetingRequest,
    /// The start that someone picked.
    pub chosen: Option<i64>,
}

/// The card that the Calendar made for a letter.
pub(crate) struct Offered {
    pub times: Times,
    /// The start of each time on the card.
    pub starts: Vec<i64>,
    /// The meeting that answers the request.
    pub meeting: Option<u64>,
}

#[derive(Default)]
pub(in crate::services) struct Asking {
    offered: Option<(LetterKey, Offered)>,
    picked: BTreeMap<LetterKey, i64>,
    /// The request whose letter should open.
    wanted: Option<String>,
}

impl ServicePanel {
    /// What the open letter asks for, when it asks for a meeting.
    pub(crate) fn asked(&self) -> Option<Asked> {
        let kept = self.desk.open.as_ref()?;
        let found = self.found();
        let one = kept.find(&found)?;
        Some(Asked {
            key: one.key.clone(),
            title: one.title.to_owned(),
            request: one.meeting()?.clone(),
            chosen: self.asking.picked.get(&one.key).copied(),
        })
    }

    /// Takes the card for a letter. True when another letter has one now.
    pub(crate) fn offer(&mut self, offered: Option<(LetterKey, Offered)>) -> bool {
        let letter = |one: &Option<(LetterKey, Offered)>| one.as_ref().map(|(key, _)| key.clone());
        let changed = letter(&self.asking.offered) != letter(&offered);
        self.asking.offered = offered;
        changed
    }

    pub(super) fn times_of(&self, key: &LetterKey) -> Option<Times> {
        let offered = self.asking.offered.as_ref();
        let offered = offered.filter(|(of, _)| of == key);
        offered.map(|(_, offered)| offered.times.clone())
    }

    pub(super) fn times_action(&mut self, action: TimesAction) -> Option<ServiceDestination> {
        let (key, offered) = self.asking.offered.as_ref()?;
        // A card is never older than the letter that shows.
        if self.desk.open.as_ref().map(|kept| &kept.key) != Some(key) {
            return None;
        }
        match action {
            TimesAction::Slot(at) => {
                let start = *offered.starts.get(at)?;
                self.asking.picked.insert(key.clone(), start);
                None
            }
            // With no time to offer, all the times of the day show.
            TimesAction::Review => Some(ServiceDestination::Invite {
                more: offered.starts.is_empty(),
            }),
            TimesAction::More => Some(ServiceDestination::Invite { more: true }),
            TimesAction::Fix => Some(ServiceDestination::ConnectCalendar),
            TimesAction::Open => offered.meeting.map(ServiceDestination::Meeting),
        }
    }

    /// Opens the letter that asked for a meeting, once it is here.
    pub(crate) fn reveal_request(&mut self, request: String) {
        self.asking.wanted = Some(request);
    }

    pub(super) fn find_wanted(&mut self) {
        let Some(wanted) = &self.asking.wanted else {
            return;
        };
        let found = self.found();
        if found.is_empty() {
            return;
        }
        let asks = |request: &MeetingRequest| request.id == *wanted;
        let key = found.iter().find(|one| one.meeting().is_some_and(asks));
        let key = key.map(|one| one.key.clone());
        drop(found);
        self.asking.wanted = None;
        match key {
            Some(key) => self.reveal(&key),
            None => self.desk.note = Some(Note::new("The message is no longer in the Inbox")),
        }
    }
}
