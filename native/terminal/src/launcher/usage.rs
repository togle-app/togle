//! Read usage only while the user is looking at it. No credentials or
//! transcripts cross the wire, and remote reports are never written to disk.
use crate::devices::{PairedSessions, UsageAccess};
use eframe::egui::{self, RichText, Ui};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};
use togle_native_host::Client;
use togle_native_terminal::{
    theme::semibold,
    ui::{Density, ToolbarIcon, UsagePanel, UsageReading, UsageSource},
};
use togle_session::{Action, AgentUsage, PairedHost, Reply};

const LOCAL: &str = "local";
const POLL: Duration = Duration::from_millis(150);
const REFRESH: Duration = Duration::from_secs(8);
const EXPIRY: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(super) struct UsagePane {
    pub active: bool,
    pub(super) panel: UsagePanel,
    local: Entry,
    devices: BTreeMap<String, Entry>,
    generation: u64,
}

#[derive(Default)]
struct Entry {
    scope: String,
    name: String,
    access: UsageAccess,
    panel: UsagePanel,
    visible: bool,
    checked: Option<Instant>,
    ticket: Option<(u64, Instant)>,
    requested: Option<Instant>,
    private: bool,
    report: Option<AgentUsage>,
}

impl Entry {
    fn remote_due(&self, now: Instant, combined: bool) -> bool {
        self.due(now)
            && match self.access {
                UsageAccess::Shared => combined || self.visible && self.panel.open,
                UsageAccess::Unknown => combined,
                UsageAccess::Offline | UsageAccess::Private => false,
            }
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
            _ => self.reading(now),
        }
    }

    fn reading(&self, now: Instant) -> UsageReading<'_> {
        match self.checked {
            None => UsageReading::Loading,
            Some(at) if now.saturating_duration_since(at) >= EXPIRY => UsageReading::Unavailable,
            Some(_) if self.private => UsageReading::Private,
            _ => self
                .report
                .as_ref()
                .map_or(UsageReading::Unavailable, UsageReading::Report),
        }
    }
}

impl UsagePane {
    pub fn show(&mut self, ui: &mut Ui, client: &mut Client) -> bool {
        if !self.active {
            return false;
        }
        ui.horizontal(|ui| {
            if ToolbarIcon::Back
                .show(ui, Density::Desktop, false, "Back to agents")
                .clicked()
            {
                self.active = false;
            }
            ui.label(RichText::new("Agent usage").font(semibold(14.)));
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("usage-across-devices")
            .show(ui, |ui| {
                self.contents(ui, client);
            });
        true
    }

    pub fn local(&mut self, ui: &mut Ui, client: &mut Client) {
        if client.supports_agent_usage() {
            self.panel.heading(ui, Density::Desktop);
            if self.panel.open {
                self.contents(ui, client);
                ui.add_space(6.);
            }
        }
    }

    pub fn paired(&mut self, ui: &mut Ui, device: &str, wall: u64) {
        let Some(entry) = self.devices.get_mut(device) else {
            return;
        };
        if entry.access != UsageAccess::Shared || !entry.visible || entry.private {
            return;
        }
        let was = entry.panel.open;
        entry.panel.heading(ui, Density::Desktop);
        if was != entry.panel.open {
            ui.ctx().request_repaint();
        }
        if entry.panel.open {
            let mut panel = entry.panel;
            let source = UsageSource {
                device,
                name: "",
                reading: entry.remote_reading(Instant::now()),
            };
            if panel
                .show(ui, Density::Desktop, &[source], wall / 1000)
                .is_some()
            {
                entry.requested = None;
                entry.checked = None;
                ui.ctx().request_repaint();
            }
            entry.panel = panel;
            ui.add_space(6.);
        }
    }

    fn contents(&mut self, ui: &mut Ui, client: &mut Client) {
        if !client.supports_agent_usage() {
            ui.weak("Waiting for the updated host.");
            return;
        }
        let now = Instant::now();
        if self.generation != client.generation() {
            self.reset(client.generation());
        }
        if self.local.due(now) {
            self.local.requested = Some(now);
            self.local
                .receive(LOCAL, client.call(Action::AgentUsage).ok(), now);
        }
        if self.generation != client.generation() {
            self.reset(client.generation());
            return;
        }
        let mut sources = vec![UsageSource {
            device: LOCAL,
            name: if self.active { "This computer" } else { "" },
            reading: self.local.reading(now),
        }];
        if self.active {
            for (id, source) in &self.devices {
                sources.push(UsageSource {
                    device: id,
                    name: &source.name,
                    reading: source.remote_reading(now),
                });
            }
        }
        let seconds = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if let Some(retry) = self.panel.show(ui, Density::Desktop, &sources, seconds) {
            if retry == LOCAL {
                self.local = Entry::default();
            } else if let Some(device) = self.devices.get_mut(&retry) {
                device.requested = None;
                device.checked = None;
            }
            ui.ctx().request_repaint();
        }
        if self.local.report.as_ref().is_some_and(|r| r.pending)
            || self.active && self.devices.values().any(|d| d.ticket.is_some())
        {
            ui.ctx().request_repaint_after(POLL);
        }
    }

    fn reset(&mut self, generation: u64) {
        self.local = Entry::default();
        self.devices.clear();
        self.generation = generation;
    }

    fn replace_devices<'a>(
        &mut self,
        hosts: impl Iterator<Item = (&'a PairedHost, UsageAccess, bool)>,
        filtering: bool,
    ) {
        let mut existing = std::mem::take(&mut self.devices);
        for (host, access, folded) in hosts {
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
            entry.visible = !filtering && !folded;
            self.devices.insert(host.device.clone(), entry);
        }
    }

    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        paired: &PairedSessions,
        filtering: bool,
    ) {
        let now = Instant::now();
        if self.generation != client.generation() || !client.supports_agent_usage() {
            self.reset(client.generation());
            if !client.supports_agent_usage() {
                return;
            }
        }
        self.replace_devices(paired.usage_hosts(now), filtering);
        for (id, source) in &mut self.devices {
            if let Some((ticket, last)) = source.ticket
                && now.saturating_duration_since(last) >= POLL
            {
                source.ticket = Some((ticket, now));
                source.receive(id, client.call(Action::DeviceRead { ticket }).ok(), now);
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
                .filter(|(_, entry)| entry.remote_due(now, self.active))
                .min_by_key(|(_, entry)| entry.requested)
            else {
                break;
            };
            source.requested = Some(now);
            match client.call(Action::StartPairedAgentUsage { device: id.clone() }) {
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
    fn inline_usage_only_reads_an_open_visible_host_with_an_incoming_grant() {
        let now = Instant::now();
        let one = host("one", "original", false);
        let two = host("two", "separate", true);
        let mut pane = UsagePane::default();
        let both = [
            (&one, UsageAccess::Shared, false),
            (&two, UsageAccess::Private, false),
        ];
        pane.replace_devices(both.into_iter(), false);
        assert!(!pane.devices["one"].remote_due(now, false));
        assert!(pane.devices["one"].remote_due(now, true));
        pane.devices.get_mut("one").unwrap().panel.open = true;
        assert!(pane.devices["one"].remote_due(now, false));
        pane.devices.get_mut("two").unwrap().panel.open = true;
        assert!(!pane.devices["two"].remote_due(now, true));
        assert!(!pane.devices["two"].remote_due(now, false));
        assert!(matches!(
            pane.devices["two"].remote_reading(now),
            UsageReading::Private
        ));
        pane.replace_devices(both.into_iter(), true);
        assert!(!pane.devices["one"].remote_due(now, false));
        pane.replace_devices([(&one, UsageAccess::Shared, true)].into_iter(), false);
        assert!(!pane.devices.contains_key("two"));
        assert!(!pane.devices["one"].remote_due(now, false));
        assert!(pane.devices["one"].remote_due(now, true));
        pane.replace_devices([(&one, UsageAccess::Unknown, false)].into_iter(), false);
        assert!(!pane.devices["one"].remote_due(now, false));
        assert!(pane.devices["one"].remote_due(now, true));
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
            pane.replace_devices([(&one, UsageAccess::Shared, false)].into_iter(), false);
            let entry = pane.devices.get_mut("one").unwrap();
            entry.receive(
                "one",
                Some(Reply::PairedAgentUsage {
                    device: "one".into(),
                    report: Some(AgentUsage::default()),
                }),
                now,
            );
            entry.panel.open = true;
            entry.ticket = Some((72, now));
            assert!(matches!(entry.remote_reading(now), UsageReading::Report(_)));
            pane.replace_devices([(next, access, false)].into_iter(), false);
            let entry = &pane.devices["one"];
            assert!(entry.ticket.is_none() && entry.report.is_none() && !entry.panel.open);
            assert!(!entry.remote_due(now, false));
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
}
