//! What someone reads in the Inbox, for Geni beside it.
use super::{LetterKey, ServicePanel, found::Found};
use togle_session::Service;

/// A message or a ticket.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OpenLetter {
    pub key: LetterKey,
    pub title: String,
    /// The sender, when its agent names one.
    pub who: Option<String>,
    /// Unknown when another computer does not name it.
    pub service: Option<Service>,
    pub account: String,
    /// What its agent says about it.
    pub text: String,
    /// Someone has a reply that nobody sent yet.
    pub drafted: bool,
}

impl LetterKey {
    /// Its name in a saved conversation.
    pub(crate) fn id(&self) -> &str {
        &self.0
    }

    pub(crate) fn from_id(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl OpenLetter {
    fn of(row: &Found<'_>, drafted: bool) -> Self {
        Self {
            key: row.key.clone(),
            title: row.title.trim().to_owned(),
            who: row.who.map(|who| who.trim().to_owned()),
            service: row.service,
            account: row.account.clone(),
            text: row.next.trim().to_owned(),
            drafted,
        }
    }
}

impl ServicePanel {
    /// The one that is open. A narrow window can show the list instead of it.
    pub(crate) fn opened(&self, narrow: bool) -> Option<OpenLetter> {
        let found = self.found();
        let row = self.in_front(narrow, &found)?;
        Some(OpenLetter::of(row, self.drafted(&row.key)))
    }

    /// The one with this key, while an agent still reports it.
    pub(crate) fn find_letter(&self, key: &LetterKey) -> Option<OpenLetter> {
        let found = self.found();
        let row = found.iter().find(|row| row.key == *key)?;
        Some(OpenLetter::of(row, self.drafted(key)))
    }
}
