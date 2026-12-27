//! The relays of the three Togle channels. No relay knows the devices of
//! another one, so an app must never reach the wrong one.

use crate::RelayEndpoint;
use anyhow::{Result, ensure};

/// Which Togle a build belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Dev,
    Beta,
    Production,
}

/// The only list of these names in Rust. The scripts that build a release or
/// Dev check them too: `android-replay/build.ps1`, `android-replay/ios-release.py`
/// and `scripts/dev-config.mjs`.
const RELAYS: [(&str, Channel); 4] = [
    ("dev-relay.togle.app", Channel::Dev),
    ("togle-courier.togle.app", Channel::Beta),
    // Another name of the same relay.
    ("togle-courier.togle.workers.dev", Channel::Beta),
    ("prod-relay.togle.app", Channel::Production),
];

impl Channel {
    /// The channel that a build calls `dev`, `beta` or `production`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "dev" => Some(Self::Dev),
            "beta" => Some(Self::Beta),
            "production" => Some(Self::Production),
            _ => None,
        }
    }

    /// Whether an app of this channel may use the relay with this name. A
    /// developer can run one, on this computer or under a name of its own.
    fn takes(self, host: Option<&str>) -> bool {
        let owner = RELAYS
            .iter()
            .find(|(name, _)| host == Some(*name))
            .map(|(_, channel)| *channel);
        owner == Some(self) || owner.is_none() && self == Self::Dev
    }
}

impl RelayEndpoint {
    /// Accepts what `parse` accepts, but only for its own channel.
    pub fn of_channel(url: &str, channel: Channel) -> Result<Self> {
        let relay = Self::parse(url)?;
        ensure!(
            channel.takes(relay.origin().strip_prefix("https://")),
            "This relay belongs to another Togle channel"
        );
        Ok(relay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNELS: [(&str, Channel); 3] = [
        ("wss://dev-relay.togle.app/v1", Channel::Dev),
        ("wss://togle-courier.togle.app/v1", Channel::Beta),
        ("wss://prod-relay.togle.app/v1", Channel::Production),
    ];

    #[test]
    fn each_channel_reaches_only_its_own_relay() {
        for (url, owner) in CHANNELS {
            for (_, channel) in CHANNELS {
                let opened = RelayEndpoint::of_channel(url, channel);
                assert_eq!(opened.is_ok(), channel == owner, "{url} for {channel:?}");
            }
        }
        for (name, channel) in [
            ("dev", Some(Channel::Dev)),
            ("beta", Some(Channel::Beta)),
            ("production", Some(Channel::Production)),
            ("stable", None),
            ("", None),
        ] {
            assert_eq!(Channel::named(name), channel);
        }
    }

    #[test]
    fn only_dev_takes_a_relay_that_a_developer_runs() {
        let own = "wss://team.togle.app/v1";
        assert!(RelayEndpoint::of_channel(own, Channel::Dev).is_ok());
        assert!(RelayEndpoint::of_channel(own, Channel::Beta).is_err());
        assert!(RelayEndpoint::of_channel(own, Channel::Production).is_err());
        let local = "ws://127.0.0.1:18787/v1";
        let builds = cfg!(feature = "local-dev");
        assert_eq!(
            RelayEndpoint::of_channel(local, Channel::Dev).is_ok(),
            builds
        );
        assert!(RelayEndpoint::of_channel(local, Channel::Beta).is_err());
        assert!(RelayEndpoint::of_channel(local, Channel::Production).is_err());
    }

    #[test]
    fn a_channel_accepts_no_other_form_of_its_address() {
        for (url, channel) in CHANNELS {
            let host = url
                .strip_prefix("wss://")
                .and_then(|rest| rest.strip_suffix("/v1"))
                .unwrap();
            for wrong in [
                format!("ws://{host}/v1"),
                format!("https://{host}/v1"),
                format!("wss://{host}"),
                format!("wss://{host}/"),
                format!("wss://{host}/v2"),
                format!("wss://{host}/v1/"),
                format!("wss://{host}/v1?handshake=early"),
                format!("wss://{host}:443/v1"),
                format!("wss://{host}:18787/v1"),
                format!("wss://{host}./v1"),
                format!("wss://person@{host}/v1"),
                format!("wss://{host}.example.com/v1"),
                format!("wss://{host}@elsewhere.example/v1"),
                "wss://relay.example.com/v1".into(),
                "wss://togle.app.example.com/v1".into(),
                "wss://nottogle.app/v1".into(),
                String::new(),
            ] {
                let opened = RelayEndpoint::of_channel(&wrong, channel);
                assert!(opened.is_err(), "{wrong} for {channel:?}");
            }
        }
    }
}
