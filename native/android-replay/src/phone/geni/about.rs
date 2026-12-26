//! What the settings show about the computer that answers for Ask Geni.
use super::{Availability, Panel};

pub(in crate::phone) enum Access {
    Ready,
    /// The computer has no AI account for Geni.
    NoAccount,
    Off,
    /// This phone did not ask since Ask Geni opened last.
    Unknown,
}

pub(in crate::phone) struct Answering<'a> {
    pub device: &'a str,
    pub access: Access,
    /// "Geni", or the name that someone gave it.
    pub name: &'a str,
    pub model: Option<&'a str>,
    /// Such as "/brief". None before the computer sent its list.
    pub skills: Option<String>,
}

impl Panel {
    pub(in crate::phone) fn answering(&self) -> Option<Answering<'_>> {
        let device = match (self.computer(), self.hosts.as_slice()) {
            (Some(id), _) => id,
            (None, [one]) => &one.0,
            _ => return None,
        };
        let access = match self.status.get(device) {
            Some(Availability::Ready) => Access::Ready,
            Some(Availability::NoConnection) => Access::NoAccount,
            Some(Availability::Denied) => Access::Off,
            Some(Availability::Offline) | None => Access::Unknown,
        };
        Some(Answering {
            device,
            access,
            name: self.assistant.name(),
            model: self.model.as_deref(),
            skills: self.skills.in_words(),
        })
    }
}
