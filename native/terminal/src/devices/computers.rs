//! The paired computers as pages outside of Sessions show them.
use super::{PairedHost, PairedSessions, SharedSession};
use std::time::Instant;
use togle_session::{PairedPhone, group_reports::Status};

/// What this window knows about a paired computer now.
pub(crate) struct Computer<'a> {
    pub host: &'a PairedHost,
    /// Its last report. Without one it does not answer.
    pub report: Option<Report<'a>>,
    /// Its sessions when it answered last.
    pub last: &'a [SharedSession],
}

pub(crate) struct Report<'a> {
    pub sessions: &'a [SharedSession],
    /// What its agents read from accounts.
    pub services: Status,
    /// It has Geni sessions that this computer may ask about.
    pub geni_sessions: bool,
}

impl PairedSessions {
    /// The phones that belong to this account.
    pub(crate) fn phones(&self) -> &[PairedPhone] {
        &self.phones
    }

    /// In the order of their names, which stays while they come and go.
    pub(crate) fn computers(&self) -> Vec<Computer<'_>> {
        let now = Instant::now();
        let mut rows: Vec<_> = self
            .catalog
            .entries
            .values()
            .map(|entry| Computer {
                host: &entry.host,
                last: entry.last(),
                report: entry.current(now).map(|report| Report {
                    sessions: &report.rows,
                    services: report.services.unwrap_or_default(),
                    geni_sessions: report.geni_sessions,
                }),
            })
            .collect();
        rows.sort_by_cached_key(|row| (row.host.name.to_lowercase(), row.host.device.clone()));
        rows
    }
}
