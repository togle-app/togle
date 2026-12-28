//! Who asks about Geni sessions. The window of this computer may do everything.
//! A paired device sees what this computer shares with it and does what its
//! owner allowed.
#[cfg(feature = "reach-setup")]
use crate::reach_setup::SharedFolder;
#[cfg(not(feature = "reach-setup"))]
type SharedFolder = std::path::PathBuf;
use togle_session::{FromDevice, team::Request};

/// The window of this computer, as one device.
const WINDOW: &str = "window";

pub(super) const NO_INPUT: &str = "Allow terminal input for this device to change sessions here.";
pub(super) const NO_START: &str = "Allow this device to start agents here first.";
const WORKERS: &str = "Change worker access on the computer that keeps the session.";
const PAIRED_ONLY: &str = "Use New session on this computer.";
const WINDOW_ONLY: &str = "Ask the computer that shall start this session.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::server) struct Asker {
    /// Reviews that wait and notices that someone read belong to it.
    pub id: String,
    pub device: Option<Paired>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::server) struct Paired {
    pub id: String,
    pub phone: bool,
    /// The folder that this computer shares with it.
    pub folder: SharedFolder,
    /// It may type into the sessions here.
    pub writes: bool,
    /// It may start new agents here.
    pub starts: bool,
    /// The device, and the phone that it asks for. What waits for an agent
    /// needs their right until it goes in.
    pub devices: Vec<FromDevice>,
}

impl Asker {
    pub fn window() -> Self {
        Self {
            id: WINDOW.into(),
            device: None,
        }
    }

    pub fn paired(device: Paired) -> Self {
        let kind = if device.phone { "phone" } else { "computer" };
        Self {
            id: format!("{kind}:{}", device.id),
            device: Some(device),
        }
    }

    pub fn writes(&self) -> bool {
        self.device.as_ref().is_none_or(|device| device.writes)
    }

    pub fn starts(&self) -> bool {
        self.device.as_ref().is_none_or(|device| device.starts)
    }

    pub fn devices(&self) -> Vec<FromDevice> {
        let device = self.device.as_ref();
        device.map_or_else(Vec::new, |device| device.devices.clone())
    }

    /// The phone that asks. What a paired computer shows it depends on it.
    pub fn phone(&self) -> Option<&str> {
        let device = self.device.as_ref().filter(|device| device.phone)?;
        Some(&device.id)
    }

    /// Why this device may not ask this, if it may not.
    pub fn refuses(&self, request: &Request) -> Option<&'static str> {
        let paired = self.device.is_some();
        let starts = !self.starts();
        let writes = !self.writes();
        match request {
            Request::List
            | Request::Open { .. }
            | Request::Earlier { .. }
            | Request::Workers { read_only: None } => None,
            Request::Workers { .. } => paired.then_some(WORKERS),
            Request::Places | Request::Hire { .. } | Request::Release { .. } => match paired {
                false => Some(if matches!(request, Request::Places) {
                    PAIRED_ONLY
                } else {
                    WINDOW_ONLY
                }),
                true => starts.then_some(NO_START),
            },
            Request::Create { .. } => starts.then_some(NO_START),
            Request::Save { children, .. } if !children.is_empty() => {
                if writes {
                    Some(NO_INPUT)
                } else {
                    starts.then_some(NO_START)
                }
            }
            Request::Save { .. }
            | Request::Finish { .. }
            | Request::Choices { .. }
            | Request::Pause { .. }
            | Request::Return { .. }
            | Request::Ask { .. }
            | Request::Prepare { .. }
            | Request::Check { .. }
            | Request::Send { .. }
            | Request::Discard { .. }
            | Request::Dismiss { .. } => writes.then_some(NO_INPUT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{
        Provider,
        team::{Account, Child, Settings},
    };

    fn device(writes: bool, starts: bool) -> Asker {
        Asker::paired(Paired {
            id: "phone-1".into(),
            phone: true,
            #[cfg(feature = "reach-setup")]
            folder: SharedFolder::test(std::path::Path::new("shared")),
            #[cfg(not(feature = "reach-setup"))]
            folder: "shared".into(),
            writes,
            starts,
            devices: Vec::new(),
        })
    }

    fn requests() -> Vec<Request> {
        let settings = Settings {
            name: "Release".into(),
            purpose: String::new(),
            links: Vec::new(),
        };
        let account = Account {
            provider: Provider::Claude,
            id: "one".into(),
        };
        let child = Child {
            account: account.clone(),
            folder: String::new(),
            title: "Notes".into(),
            read_only: false,
            host: None,
        };
        vec![
            Request::Pause {
                lead: 1,
                revision: 1,
                paused: true,
            },
            Request::Save {
                lead: 1,
                revision: 1,
                settings: settings.clone(),
                children: Vec::new(),
            },
            Request::Save {
                lead: 1,
                revision: 1,
                settings: settings.clone(),
                children: vec![child],
            },
            Request::Create {
                account: account.clone(),
                folder: String::new(),
                settings,
                children: Vec::new(),
            },
            Request::Send {
                ticket: "t".into(),
                messages: Vec::new(),
            },
            Request::Hire {
                account,
                folder: String::new(),
                title: "Notes".into(),
                mark: "a1".into(),
            },
            Request::Places,
        ]
    }

    #[test]
    fn a_device_does_only_what_its_owner_allowed() {
        let refused = |asker: &Asker| -> Vec<bool> {
            let all = requests();
            all.iter().map(|one| asker.refuses(one).is_some()).collect()
        };
        // It may only look.
        assert_eq!(
            refused(&device(false, false)),
            [true, true, true, true, true, true, true]
        );
        // It may type, but start nothing.
        assert_eq!(
            refused(&device(true, false)),
            [false, false, true, true, false, true, true]
        );
        assert_eq!(refused(&device(true, true)), [false; 7]);
        // The window starts sessions with its own form.
        assert_eq!(
            refused(&Asker::window()),
            [false, false, false, false, false, true, true]
        );
        for asker in [device(false, false), Asker::window()] {
            assert_eq!(asker.refuses(&Request::List), None);
            assert_eq!(asker.refuses(&Request::Open { lead: 1 }), None);
        }
        let workers = Request::Workers {
            read_only: Some(true),
        };
        assert!(device(true, true).refuses(&workers).is_some());
        assert_eq!(Asker::window().refuses(&workers), None);
    }

    #[test]
    fn each_device_has_its_own_reviews() {
        assert_ne!(device(true, true).id, Asker::window().id);
        assert_eq!(device(true, true).phone(), Some("phone-1"));
        assert_eq!(Asker::window().phone(), None);
    }
}
