use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Computer,
    Server,
    Phone,
}

impl DeviceKind {
    /// A host may receive authorized work. This says nothing about its right
    /// to control another member, which a server never gets.
    pub fn can_host(self) -> bool {
        matches!(self, Self::Computer | Self::Server)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneAccess {
    View,
    Control,
    Chat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ViewSessions,
    ReadChat,
    Stop,
    Send,
    ReviewApproval,
    WatchTerminal,
    TerminalInput,
    SetYolo,
}

/// A direct host grant. The roster and encrypted transport must authenticate a peer
/// before the host evaluates this grant. Inherited grants are resolved by the roster.
pub struct DeviceGrant {
    pub device: String,
    pub owner: String,
    pub joined_at: u64,
    pub revision: u64,
    pub level: PhoneAccess,
    pub terminal: bool,
    pub yolo: bool,
    pub folder_shared: bool,
}

/// Current membership and host state, read again immediately before each dispatch.
pub struct Current<'a> {
    pub peer: &'a str,
    pub owner: &'a str,
    pub role: DeviceKind,
    pub joined_at: u64,
    pub expires_at: u64,
    pub now: u64,
    pub revision: u64,
    pub connectivity_confirmed: bool,
    pub control_enabled: bool,
}

impl DeviceGrant {
    pub fn allows(&self, current: Current<'_>, action: Action) -> bool {
        if self.device != current.peer
            || self.owner != current.owner
            || self.joined_at != current.joined_at
            || self.revision != current.revision
            || current.expires_at <= current.now
            || !current.connectivity_confirmed
            || current.role == DeviceKind::Server
        {
            return false;
        }
        let can_control = current.control_enabled
            && matches!(self.level, PhoneAccess::Control | PhoneAccess::Chat);
        let can_chat = can_control && self.level == PhoneAccess::Chat;
        let desktop_terminal = current.role == DeviceKind::Computer
            && self.terminal
            && self.folder_shared
            && can_control;
        let phone_chat = current.role == DeviceKind::Phone && can_chat;
        let phone_terminal = phone_chat && self.terminal && self.folder_shared;
        match action {
            Action::ViewSessions | Action::ReadChat => true,
            Action::Stop => can_control,
            Action::Send => can_chat,
            Action::ReviewApproval | Action::WatchTerminal => phone_chat || desktop_terminal,
            Action::TerminalInput => phone_terminal || desktop_terminal,
            Action::SetYolo => self.yolo && (desktop_terminal || phone_terminal),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_chat_cannot_type_or_enable_yolo_without_its_separate_grant() {
        let mut grant = DeviceGrant {
            device: "phone".into(),
            owner: "owner".into(),
            joined_at: 10,
            revision: 1,
            level: PhoneAccess::View,
            terminal: false,
            yolo: false,
            folder_shared: true,
        };
        let current = |revision| Current {
            peer: "phone",
            owner: "owner",
            role: DeviceKind::Phone,
            joined_at: 10,
            expires_at: 100,
            now: 20,
            revision,
            connectivity_confirmed: true,
            control_enabled: true,
        };
        assert!(grant.allows(current(1), Action::ReadChat));
        assert!(!grant.allows(current(1), Action::ReviewApproval));
        assert!(!grant.allows(current(1), Action::TerminalInput));
        grant.level = PhoneAccess::Chat;
        assert!(grant.allows(current(1), Action::ReviewApproval));
        assert!(grant.allows(current(1), Action::WatchTerminal));
        assert!(!grant.allows(current(1), Action::TerminalInput));
        grant.terminal = true;
        assert!(grant.allows(current(1), Action::TerminalInput));
        assert!(!grant.allows(current(1), Action::SetYolo));
        grant.yolo = true;
        assert!(grant.allows(current(1), Action::SetYolo));
        grant.terminal = false;
        assert!(!grant.allows(current(1), Action::SetYolo));
        assert!(!grant.allows(current(2), Action::ReviewApproval));
        assert!(!grant.allows(
            Current {
                joined_at: 11,
                ..current(1)
            },
            Action::ReadChat
        ));
        assert!(!grant.allows(
            Current {
                now: 100,
                ..current(1)
            },
            Action::Send
        ));
    }
}
