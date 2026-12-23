//! Shared Inbox summaries and explicitly authorized private discussions.
use super::{InboxList, service_named};
use crate::ui::{
    Density, InboxAction, InboxEditor, InboxHeader, InboxOptions, InboxOverview, InboxTopic,
};
use chrono_tz::Tz;
use egui::Ui;
use std::time::{Duration, Instant};
use togle_session::{
    DeviceInboxRequest, DeviceInboxResult, InboxAccess, InboxCommand, InboxDiscussion,
};

/// How a conversation sits on this screen.
#[derive(Clone, Copy)]
pub struct InboxPane {
    pub density: Density,
    /// The phone and a narrow window show the list and a conversation in turn.
    pub back: bool,
    /// The phone uses its own clock.
    pub zone: Option<Tz>,
}

#[derive(Default)]
pub struct PairedInbox {
    selected: Option<(String, InboxAccess)>,
    view: Option<(InboxDiscussion, Instant)>,
    editor: InboxEditor,
    deferred: Option<Tap>,
}

// The phone serializes network requests. A tap that lands during a read
// may wait for that read only. The host still verifies the complete target.
struct Tap {
    at: Instant,
    channel: String,
    command: InboxCommand,
}
impl Tap {
    fn current(&self, view: &InboxDiscussion) -> bool {
        let revision = match &self.command {
            InboxCommand::SetHandled { revision, .. } => revision,
            InboxCommand::Ask { revision, .. } if view.can_ask => revision,
            _ => return false,
        };
        self.at.elapsed() < Duration::from_secs(8)
            && !view.waiting
            && self.channel == view.channel
            && *revision == view.revision
    }
}

impl PairedInbox {
    pub fn close(&mut self) {
        self.cancel_pending();
        self.selected = None;
        self.view = None;
    }

    pub fn cancel_pending(&mut self) {
        self.deferred = None;
    }

    pub fn has_input(&self) -> bool {
        self.deferred.is_some() || self.editor.has_input()
    }

    pub fn selected(&self) -> Option<(&str, &InboxAccess)> {
        self.selected
            .as_ref()
            .map(|(host, access)| (host.as_str(), access))
    }

    pub fn has_response(&self) -> bool {
        self.view.is_some()
    }

    pub fn select(&mut self, host: &str, access: &InboxAccess) {
        self.cancel_pending();
        self.selected = Some((host.into(), access.clone()));
        self.view = None;
    }

    pub fn receive(
        &mut self,
        host: &str,
        request: DeviceInboxRequest,
        result: DeviceInboxResult,
    ) -> Result<bool, &'static str> {
        if !self
            .selected
            .as_ref()
            .is_some_and(|(device, access)| device == host && access == &request.access)
        {
            return Ok(false);
        }
        match result {
            DeviceInboxResult::Discussion(view) => {
                if matches!(request.command, InboxCommand::SetHandled { .. }) {
                    self.close();
                    return Ok(true);
                }
                let scope = format!("{host}/{}", request.access.grant);
                self.editor
                    .accepted(&scope, &view.channel, &request.command);
                self.view = Some((view, Instant::now()));
                Ok(false)
            }
            DeviceInboxResult::Denied => {
                self.close();
                Err("Inbox access or this update changed. Open the latest report.")
            }
            DeviceInboxResult::Unavailable => {
                self.close();
                Err(
                    "Could not confirm this Inbox request. Review the conversation before trying again.",
                )
            }
        }
    }

    /// Fills the remaining space. Read `selected` afterwards for the current
    /// state, because the header can return to the list.
    pub fn show_detail(
        &mut self,
        ui: &mut Ui,
        report: &InboxList<'_>,
        ready: bool,
        pane: InboxPane,
    ) -> Option<(String, DeviceInboxRequest)> {
        let InboxPane {
            density,
            back,
            zone,
        } = pane;
        let (host, access) = self.selected.clone()?;
        let item = report
            .items
            .iter()
            .find(|row| row.host.id == host && row.data.access.as_ref() == Some(&access));
        let agent = report
            .agents
            .iter()
            .find(|row| row.host.id == host && row.data.access == access);
        let origin = item
            .map(|row| (row.host.name, row.data.source.as_str()))
            .or_else(|| agent.map(|row| (row.host.name, row.data.source.as_str())));
        let Some((device, source)) = origin else {
            self.close();
            return None;
        };
        let service = service_named(source);
        let label = format!("{source} · {device}");
        let runs = format!("Runs on {device}");
        let header = match (density, item) {
            (Density::Touch, Some(item)) => (label.as_str(), item.data.title.as_str()),
            (Density::Touch, None) => (label.as_str(), runs.as_str()),
            (Density::Desktop, _) => (source, runs.as_str()),
        };
        let header = InboxHeader {
            service,
            title: header.0,
            status: header.1,
            private: true,
            paused: None,
            back,
        };
        if header.show(ui, density).is_some() {
            self.close();
            return None;
        }
        if self
            .view
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(12))
        {
            self.view = None;
            self.cancel_pending();
        }
        let Some((view, at)) = &self.view else {
            ui.centered_and_justified(Ui::spinner);
            let request = DeviceInboxRequest {
                access,
                command: InboxCommand::Read,
            };
            return ready.then_some((host, request));
        };
        let mut request = None;
        if let Some(queued) = self.deferred.take() {
            if !queued.current(view) {
                ui.weak("The conversation changed. Review it before trying again.");
            } else if ready {
                request = Some(queued.command);
            } else {
                self.deferred = Some(queued);
            }
        }
        let scope = format!("{host}/{}", access.grant);
        let topic = item.map(|row| InboxTopic {
            title: &row.data.title,
            sender: None,
            due: None,
            handled: row.data.handled,
        });
        let options = InboxOptions {
            scope: &scope,
            label: &label,
            service,
            topic,
            allow_task: false,
            zone,
        };
        let open: Vec<_> = agent
            .map(|agent| report.open_for(agent).collect())
            .unwrap_or_default();
        let titles: Vec<_> = open.iter().map(|row| row.data.title.as_str()).collect();
        let overview = InboxOverview {
            service,
            updates: &titles,
            reviewed: true,
            checking: false,
            problem: None,
        };
        // The phone disables its parent for all writes. Only a background
        // refresh should leave this form usable.
        let interactive =
            (ready || density == Density::Touch) && self.deferred.is_none() && request.is_none();
        let mut chosen = None;
        let action = ui
            .add_enabled_ui(interactive, |ui| {
                self.editor.show(ui, density, view, options, |ui| {
                    chosen = overview.show(ui, density, |_| {});
                })
            })
            .inner;
        if let Some(InboxAction::Change(command)) = action {
            if ready {
                request = Some(command);
            } else {
                self.deferred = Some(Tap {
                    at: Instant::now(),
                    channel: view.channel.clone(),
                    command,
                });
            }
        }
        let refresh = Duration::from_millis(if view.waiting { 800 } else { 4000 });
        ui.ctx().request_repaint_after(
            refresh
                .saturating_sub(at.elapsed())
                .max(Duration::from_millis(250)),
        );
        if at.elapsed() >= refresh && request.is_none() {
            request = Some(InboxCommand::Read);
        }
        if let Some(access) = chosen
            .and_then(|index| open.get(index))
            .and_then(|row| row.data.access.as_ref())
        {
            self.select(&host, access);
            ui.ctx().request_repaint();
            return None;
        }
        request
            .filter(|_| ready)
            .map(|command| (host, DeviceInboxRequest { access, command }))
    }
}
