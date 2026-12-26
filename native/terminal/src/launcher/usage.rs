//! What the computers say about the usage of their agents. No credentials or
//! transcripts cross the wire, and remote reports are never written to disk.
use crate::devices::{PairedSessions, UsageAccess};
use crate::launcher::refresh;
use eframe::egui;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::UsageReading;
use togle_session::{Action, AgentUsage, PairedHost, Reply};

const LOCAL: &str = "local";
const POLL: Duration = Duration::from_millis(150);
/// How often it reads while someone looks at the page.
const REFRESH: Duration = Duration::from_secs(8);
const EXPIRY: Duration = Duration::from_secs(20);
#[derive(Default)]
pub(super) struct UsagePane {
    local: Entry,
    devices: BTreeMap<String, Entry>,
    generation: u64,
}

#[derive(Default)]
struct Entry {
    scope: String,
    name: String,
    access: UsageAccess,
    checked: Option<Instant>,
    ticket: Option<(u64, Instant)>,
    requested: Option<Instant>,
    private: bool,
    report: Option<AgentUsage>,
}

impl Entry {
    /// An older computer doesn't say whether it shares its usage, so it is
    /// asked too.
    fn remote_due(&self, now: Instant) -> bool {
        self.due(now) && matches!(self.access, UsageAccess::Shared | UsageAccess::Unknown)
    }

    fn due(&self, now: Instant) -> bool {
        let interval = if self.report.as_ref().is_some_and(|report| report.pending) {
            Duration::from_millis(600)
        } else {
            REFRESH
        };
        self.ticket.is_none()
            && self
                .requested
                .is_none_or(|start| now.saturating_duration_since(start) >= interval)
    }

    fn receive(&mut self, device: &str, answer: Option<Reply>, now: Instant) {
        if matches!(answer, Some(Reply::DeviceReadPending)) {
            return;
        }
        self.checked = Some(now);
        self.ticket = None;
        self.private = false;
        if self
            .requested
            .is_some_and(|at| now.saturating_duration_since(at) >= EXPIRY)
        {
            self.report = None;
            return;
        }
        self.report = match answer {
            Some(Reply::PairedAgentUsage {
                device: from,
                report,
            }) if from == device => {
                self.private = report.is_none();
                report.filter(AgentUsage::valid)
            }
            Some(Reply::AgentUsage(report)) if device == LOCAL && report.valid() => Some(report),
            _ => None,
        };
    }

    fn remote_reading(&self, now: Instant) -> UsageReading<'_> {
        match self.access {
            UsageAccess::Offline => UsageReading::Unavailable,
            UsageAccess::Private => UsageReading::Private,
            // Someone opened the list again. Its last reading stays until the
            // next one is here.
            _ if self.checked.is_some_and(|at| expired(at, now)) && self.waits(now) => {
                match &self.report {
                    _ if self.private => UsageReading::Private,
                    Some(report) => UsageReading::Report(report),
                    None => UsageReading::Loading,
                }
            }
            _ => self.reading(now),
        }
    }

    /// Whether an answer is on its way, or about to be asked for.
    fn waits(&self, now: Instant) -> bool {
        match self.ticket {
            Some(_) => self.requested.is_some_and(|at| !expired(at, now)),
            None => self.remote_due(now),
        }
    }

    fn reading(&self, now: Instant) -> UsageReading<'_> {
        match self.checked {
            None => UsageReading::Loading,
            Some(at) if expired(at, now) => UsageReading::Unavailable,
            Some(_) if self.private => UsageReading::Private,
            _ => self
                .report
                .as_ref()
                .map_or(UsageReading::Unavailable, UsageReading::Report),
        }
    }
}

fn expired(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) >= EXPIRY
}

impl UsagePane {
    /// Reads this computer when it is time. Says no when the host is another
    /// one than before.
    fn read(&mut self, client: &mut Client, now: Instant) -> bool {
        if self.generation != client.generation() {
            self.reset(client.generation());
        }
        // It counts through many conversations, so no frame waits for it.
        if self.local.due(now) {
            self.local.requested = Some(now);
            match refresh::ask(client, Action::AgentUsage) {
                Ok(Reply::DeviceReadTicket(ticket)) => self.local.ticket = Some((ticket, now)),
                _ => self.local.receive(LOCAL, None, now),
            }
        }
        if let Some((ticket, _)) = self.local.ticket {
            let reply = refresh::call(client, Action::DeviceRead { ticket });
            self.local.receive(LOCAL, reply.ok(), now);
        }
        let same = self.generation == client.generation();
        if !same {
            self.reset(client.generation());
        }
        same
    }

    /// Looks again soon while the host still counts.
    fn repaint(&self, ctx: &egui::Context) {
        if self.local.ticket.is_some() || self.local.report.as_ref().is_some_and(|r| r.pending) {
            ctx.request_repaint_after(POLL);
        }
    }

    fn reset(&mut self, generation: u64) {
        self.local = Entry::default();
        self.devices.clear();
        self.generation = generation;
    }

    fn replace_devices<'a>(&mut self, hosts: impl Iterator<Item = (&'a PairedHost, UsageAccess)>) {
        let mut existing = std::mem::take(&mut self.devices);
        for (host, access) in hosts {
            let Some(scope) = &host.project_task_scope else {
                continue;
            };
            // Retire both a cached reading and an outstanding request on
            // any grant, scope or connectivity transition.
            let mut entry = existing
                .remove(&host.device)
                .filter(|entry| entry.scope == *scope && entry.access == access)
                .unwrap_or_default();
            entry.scope.clone_from(scope);
            entry.name.clone_from(&host.name);
            entry.access = access;
            self.devices.insert(host.device.clone(), entry);
        }
    }

    /// What every computer says, this one first. It asks all of them while
    /// someone looks at the page that shows them together.
    pub fn everywhere(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        paired: &PairedSessions,
    ) -> Vec<(Option<&str>, &str, UsageReading<'_>)> {
        self.update(ctx, client, paired);
        let now = Instant::now();
        let supported = client.supports_agent_usage() && self.read(client, now);
        self.repaint(ctx);
        ctx.request_repaint_after(REFRESH);
        let here = if supported {
            self.local.reading(now)
        } else {
            UsageReading::Loading
        };
        let there = self.devices.iter().map(|(id, source)| {
            let reading = match source.access {
                UsageAccess::Offline => UsageReading::Offline,
                _ => source.remote_reading(now),
            };
            (Some(id.as_str()), source.name.as_str(), reading)
        });
        let here = std::iter::once((None, "This computer", here));
        here.chain(there).collect()
    }

    /// Reads one computer again. The key of this one is empty.
    pub fn ask_again(&mut self, device: &str) {
        if device.is_empty() {
            self.local = Entry::default();
        } else if let Some(device) = self.devices.get_mut(device) {
            device.requested = None;
            device.checked = None;
        }
    }

    /// Reads the paired computers when it is time.
    fn update(&mut self, ctx: &egui::Context, client: &mut Client, paired: &PairedSessions) {
        let now = Instant::now();
        if self.generation != client.generation() || !client.supports_agent_usage() {
            self.reset(client.generation());
            if !client.supports_agent_usage() {
                return;
            }
        }
        self.replace_devices(paired.usage_hosts(now));
        for (id, source) in &mut self.devices {
            if let Some((ticket, last)) = source.ticket
                && now.saturating_duration_since(last) >= POLL
            {
                source.ticket = Some((ticket, now));
                let reply = refresh::call(client, Action::DeviceRead { ticket });
                source.receive(id, reply.ok(), now);
            }
        }
        // Leave room for chat, terminal and foreground actions in the relay queue.
        let pending = self
            .devices
            .values()
            .filter(|entry| entry.ticket.is_some())
            .count();
        for _ in pending..2 {
            let Some((id, source)) = self
                .devices
                .iter_mut()
                .filter(|(_, entry)| entry.remote_due(now))
                .min_by_key(|(_, entry)| entry.requested)
            else {
                break;
            };
            source.requested = Some(now);
            let device = id.clone();
            match refresh::call(client, Action::StartPairedAgentUsage { device }) {
                Ok(Reply::DeviceReadTicket(ticket)) => source.ticket = Some((ticket, now)),
                _ => source.receive(id, None, now),
            }
        }
        if self.generation != client.generation() {
            self.reset(client.generation());
        } else if self.devices.values().any(|entry| entry.ticket.is_some()) {
            ctx.request_repaint_after(POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(device: &str, scope: &str, grant_out: bool) -> PairedHost {
        serde_json::from_value(serde_json::json!({"device":device, "name":"One computer",
               "project_task_scope":scope, "agent_usage":grant_out}))
        .unwrap()
    }

    #[test]
    fn only_a_host_with_an_incoming_grant_is_read() {
        let now = Instant::now();
        let one = host("one", "original", false);
        let two = host("two", "separate", true);
        let mut pane = UsagePane::default();
        let both = [(&one, UsageAccess::Shared), (&two, UsageAccess::Private)];
        pane.replace_devices(both.into_iter());
        let due = |pane: &UsagePane, id: &str, at| pane.devices[id].remote_due(at);
        assert!(due(&pane, "one", now) && !due(&pane, "two", now));
        let private = pane.devices["two"].remote_reading(now);
        assert!(matches!(private, UsageReading::Private));
        pane.devices.get_mut("one").unwrap().requested = Some(now);
        assert!(!due(&pane, "one", now + REFRESH / 2));
        assert!(due(&pane, "one", now + REFRESH));
        // An older computer doesn't say whether it shares its usage.
        pane.replace_devices([(&one, UsageAccess::Unknown)].into_iter());
        assert!(!pane.devices.contains_key("two"));
        assert!(due(&pane, "one", now));
    }

    #[test]
    fn device_scope_and_grant_changes_drop_both_reading_and_pending_ticket() {
        let now = Instant::now();
        let one = host("one", "initial", false);
        let replacement = host("one", "later", true);
        for (next, access) in [
            (&one, UsageAccess::Offline),
            (&one, UsageAccess::Private),
            (&replacement, UsageAccess::Shared),
        ] {
            let mut pane = UsagePane::default();
            pane.replace_devices([(&one, UsageAccess::Shared)].into_iter());
            let entry = pane.devices.get_mut("one").unwrap();
            entry.receive(
                "one",
                Some(Reply::PairedAgentUsage {
                    device: "one".into(),
                    report: Some(AgentUsage::default()),
                }),
                now,
            );
            entry.requested = Some(now);
            entry.ticket = Some((72, now));
            let reading = entry.remote_reading(now);
            assert!(matches!(reading, UsageReading::Report(_)));
            pane.replace_devices([(next, access)].into_iter());
            let entry = &pane.devices["one"];
            assert!(entry.ticket.is_none() && entry.report.is_none());
            assert!(entry.requested.is_none());
        }
    }

    #[test]
    fn revocation_and_late_or_mismatched_results_never_show_old_totals() {
        let mut entry = Entry::default();
        let now = Instant::now();
        let reply = |id: &str, shared: bool| {
            Some(Reply::PairedAgentUsage {
                device: id.into(),
                report: shared.then(AgentUsage::default),
            })
        };
        entry.receive("A", reply("A", true), now);
        assert!(matches!(entry.reading(now), UsageReading::Report(_)));
        assert!(matches!(
            entry.reading(now + EXPIRY),
            UsageReading::Unavailable
        ));
        entry.receive("A", reply("A", false), now);
        assert!(entry.report.is_none());
        assert!(matches!(entry.reading(now), UsageReading::Private));
        entry.receive("A", reply("B", true), now);
        assert!(matches!(entry.reading(now), UsageReading::Unavailable));
    }

    #[test]
    fn a_list_that_opens_again_keeps_its_last_reading_until_the_next_one() {
        let now = Instant::now();
        let one = host("one", "initial", false);
        let mut pane = UsagePane::default();
        pane.replace_devices([(&one, UsageAccess::Shared)].into_iter());
        let entry = pane.devices.get_mut("one").unwrap();
        let report = |shared: bool| {
            Some(Reply::PairedAgentUsage {
                device: "one".into(),
                report: shared.then(AgentUsage::default),
            })
        };
        let first = entry.remote_reading(now);
        assert!(matches!(first, UsageReading::Loading));
        entry.requested = Some(now);
        entry.receive("one", report(true), now);

        // Someone looks again much later. The old reading stays while the
        // request waits its turn and while it runs.
        let later = now + EXPIRY * 10;
        let shown = |entry: &Entry, at| match entry.remote_reading(at) {
            UsageReading::Report(_) => "report",
            UsageReading::Loading => "loading",
            UsageReading::Private => "private",
            _ => "unavailable",
        };
        assert_eq!(shown(entry, later), "report");
        (entry.requested, entry.ticket) = (Some(later), Some((7, later)));
        assert_eq!(shown(entry, later), "report");
        // It never outlasts a request without an answer.
        assert_eq!(shown(entry, later + EXPIRY), "unavailable");
        entry.receive("one", None, later);
        assert_eq!(shown(entry, later), "unavailable");
        entry.receive("one", report(false), later);
        assert_eq!(shown(entry, later + EXPIRY), "private");
        // Nothing old stands for a computer that nobody may ask.
        entry.receive("one", report(true), later);
        entry.access = UsageAccess::Private;
        assert_eq!(shown(entry, later + EXPIRY), "private");
    }
}
