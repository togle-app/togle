//! How the phone stands with a device, and what brings back one that runs
//! another version.

/// How this phone stands with a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceLink {
    Online,
    /// It did not answer the last time.
    Offline,
    /// This phone asks it now, so nobody knows how its sessions stand.
    Connecting,
    /// It runs another version of Togle.
    Update,
}

/// What brings back a device that runs another version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateHelp {
    pub computer: &'static str,
    pub server: &'static str,
    /// Where someone finds the version for a server.
    pub label: &'static str,
    pub link: &'static str,
}

impl UpdateHelp {
    pub fn of(channel: &str) -> Self {
        match channel {
            "dev" => Self {
                computer: "Run the same Togle Dev build on both devices to reconnect.",
                server: "Sync Togle Dev to this server from your build checkout to reconnect.",
                label: "Dev sync guide",
                link: "https://github.com/togle-app/togle/blob/build/docs/development.md#daily-controls",
            },
            "beta" => Self {
                computer: "Update Togle Beta on this device to reconnect.",
                server: "Install the latest Togle Beta on this server to reconnect.",
                label: "Linux beta releases",
                link: "https://github.com/togle-app/togle/releases",
            },
            _ => Self {
                computer: "Update Togle on this device to reconnect.",
                server: "Install the latest Togle on this server to reconnect.",
                label: "Latest Linux release",
                link: "https://github.com/togle-app/togle/releases/latest",
            },
        }
    }

    pub fn text(&self, server: bool) -> &'static str {
        if server { self.server } else { self.computer }
    }
}
