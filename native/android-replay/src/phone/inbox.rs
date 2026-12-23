//! Touch layout for the group Inbox. Desktop and phone share the private conversation.
use eframe::egui;
pub(super) use togle_native_terminal::ui::group::PairedInbox as Inbox;
use togle_native_terminal::{
    theme,
    ui::{
        Density,
        assistant::setup,
        group::{InboxList, InboxPane},
        inbox_rows::{Sections, UpdateRow, access_id, inbox_rule, section_label, source_row},
    },
};
use togle_session::DeviceInboxRequest;

pub(super) enum Effect {
    Setup(setup::Suggestion),
    Message(String, DeviceInboxRequest),
}

pub(super) fn show(
    inbox: &mut Inbox,
    ui: &mut egui::Ui,
    report: &InboxList,
    ready: bool,
    offer_setup: bool,
) -> Option<Effect> {
    if inbox.selected().is_some() {
        let pane = InboxPane {
            density: Density::Touch,
            back: true,
            zone: None,
        };
        return inbox
            .show_detail(ui, report, ready, pane)
            .map(|(host, request)| Effect::Message(host, request));
    }
    let mut effect = None;
    ui.label(egui::RichText::new("Inbox").font(theme::display(32.0)));
    if let Some(prompt) = report.checks.show(ui, Density::Touch, offer_setup) {
        effect = Some(Effect::Setup(prompt));
    }
    egui::ScrollArea::vertical()
        .id_salt("group-inbox")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if !report.agents.is_empty() {
                ui.add_space(6.);
                section_label(ui, Density::Touch, "Background agents");
                for agent in &report.agents {
                    let label = format!("{} · {}", agent.data.source, agent.host.name);
                    let id = access_id(agent.host.id, &agent.data.access);
                    if ui
                        .push_id(id, |ui| {
                            source_row(
                                ui,
                                Density::Touch,
                                &label,
                                agent.service(),
                                report.pending_for(agent),
                                false,
                            )
                        })
                        .inner
                        .clicked()
                    {
                        inbox.select(agent.host.id, &agent.data.access);
                    }
                }
                ui.add_space(12.);
                inbox_rule(ui);
                ui.add_space(6.);
            }
            if report.items.is_empty() {
                ui.add_space(10.);
                ui.weak("No shared Inbox items.");
                if report.agents.is_empty() && report.checks.is_empty() && offer_setup {
                    ui.add_space(12.);
                    if setup::suggest(
                        ui,
                        Density::Touch,
                        togle_session::group_reports::Page::Inbox,
                    ) {
                        effect = Some(Effect::Setup(
                            togle_session::group_reports::Page::Inbox.into(),
                        ));
                    }
                }
            }
            ui.spacing_mut().item_spacing.y = 2.;
            let mut sections = Sections::default();
            for (index, row) in report.items.iter().enumerate() {
                let item = row.data;
                let time = sections.show(ui, item.handled, item.urgent, row.timestamp(), None);
                let id = match &item.access {
                    Some(access) => access_id(row.host.id, access),
                    None => egui::Id::new((
                        row.host.id,
                        index,
                        &item.title,
                        &item.source,
                        row.timestamp(),
                    )),
                };
                let update = UpdateRow {
                    source: &format!("{} · {}", item.source, row.host.name),
                    title: &item.title,
                    urgent: item.urgent,
                    handled: item.handled,
                    time: time.as_deref(),
                };
                let response = ui
                    .push_id(id, |ui| update.touch(ui, &item.next, item.access.is_some()))
                    .inner;
                if response.clicked()
                    && let Some(access) = &item.access
                {
                    inbox.select(row.host.id, access);
                }
            }
        });
    effect
}

#[cfg(test)]
#[path = "inbox/tests.rs"]
mod tests;
