//! Shared and local updates belong in a single feed, with the same local
//! row style, sorting and filters. Only a local row has a local job ID.
use super::{InboxItem, InboxNavigation, InboxUpdate, InboxView, ScheduledJob, group::Group};
use chrono_tz::Tz;
use eframe::egui;
use std::{cmp::Reverse, time::Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::inbox_rows::{
    Sections, UpdateRow, access_id, inbox_rule, section_label, source_row,
};
use togle_native_terminal::{
    theme,
    ui::{
        Density, InboxHeader,
        group::{InboxList, InboxPane, Row},
        inbox_page, inbox_summary,
    },
};
use togle_session::{
    InboxRole, InboxTurn,
    group_reports::{ProjectInboxItem, Request},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Summary {
    device: String,
    checked: Option<i64>,
    title: String,
    source: String,
    next: String,
    handled: bool,
    urgent: bool,
}

impl Summary {
    fn from(row: &Row<'_, ProjectInboxItem>) -> Self {
        let item = row.data;
        Self {
            device: row.host.id.into(),
            checked: item.checked_at,
            title: item.title.clone(),
            source: item.source.clone(),
            next: item.next.clone(),
            handled: item.handled,
            urgent: item.urgent,
        }
    }
    fn resolve<'a, 'b>(&self, report: &'a InboxList<'b>) -> Option<&'a Row<'b, ProjectInboxItem>> {
        let mut found = report.items.iter().filter(|row| {
            row.data.access.is_none() && self.device == row.host.id && &Self::from(row) == self
        });
        let row = found.next()?;
        found.next().is_none().then_some(row)
    }
}
pub(super) enum Item<'a> {
    Local(&'a ScheduledJob, InboxUpdate, &'a InboxItem),
    Shared(&'a Row<'a, ProjectInboxItem>),
}
impl<'a> Item<'a> {
    fn key(&self) -> (bool, bool, Reverse<Option<i64>>) {
        match self {
            Self::Local(_, update, item) => (
                item.handled,
                item.handled || !item.urgent,
                Reverse(Some(update.checked_at)),
            ),
            Self::Shared(row) => row.sort_key(),
        }
    }
    fn nav(&self) -> InboxNavigation {
        match self {
            Self::Local(_, update, _) => InboxNavigation::Update(*update),
            Self::Shared(row) => match &row.data.access {
                None => InboxNavigation::Summary(Summary::from(row)),
                Some(access) => InboxNavigation::Chat(row.host.id.into(), access.clone()),
            },
        }
    }
    fn source(&self) -> String {
        match self {
            Self::Local(job, ..) => job.schedule.title.clone(),
            Self::Shared(row) => format!("{} · {}", row.data.source, row.host.name),
        }
    }
    fn title(&self) -> &str {
        match self {
            Self::Local(_, _, item) => &item.title,
            Self::Shared(row) => &row.data.title,
        }
    }
}

impl InboxView {
    fn merged<'a>(&'a self, jobs: &'a [&ScheduledJob], shared: &'a InboxList<'a>) -> Vec<Item<'a>> {
        let mut items = self
            .updates(jobs)
            .into_iter()
            .map(|(job, update, item)| Item::Local(job, update, item))
            .chain(shared.items.iter().map(Item::Shared))
            .collect::<Vec<_>>();
        items.sort_by_key(Item::key);
        items
    }
    pub(super) fn selected_shared(&self, group: &Group) -> bool {
        self.summary.is_some() || group.chat.selected().is_some()
    }
    pub(super) fn first(&self, jobs: &[&ScheduledJob], group: &Group) -> Option<InboxNavigation> {
        let report = group.feed.inbox(Instant::now());
        self.merged(jobs, &report)
            .first()
            .map(Item::nav)
            .or_else(|| jobs.first().map(|job| InboxNavigation::Source(job.id)))
            .or_else(|| {
                report.agents.first().map(|agent| {
                    InboxNavigation::Chat(agent.host.id.into(), agent.data.access.clone())
                })
            })
    }
    /// Returns true when the person goes back to the list.
    pub(super) fn shared_review(
        &mut self,
        ui: &mut egui::Ui,
        group: &mut Group,
        client: &mut Client,
        zone: Tz,
        back: bool,
    ) -> bool {
        let data = group.feed.inbox(Instant::now());
        if let Some(summary) = &self.summary {
            let Some(row) = summary.resolve(&data) else {
                self.summary = None;
                ui.ctx().request_repaint();
                return true;
            };
            let header = InboxHeader {
                service: row.service(),
                title: &row.data.source,
                status: &format!("Summary shared by {}", row.host.name),
                private: false,
                paused: None,
                back,
            };
            let back = header.show(ui, Density::Desktop).is_some();
            inbox_page(ui, Density::Desktop, |ui| {
                let turn = InboxTurn {
                    role: InboxRole::Update,
                    text: format!("{}\n{}", row.data.title, row.data.next),
                    at: row.timestamp().unwrap_or(-1),
                    run: None,
                };
                inbox_summary(ui, Density::Desktop, row.service(), turn, Some(zone));
                ui.add_space(16.0);
                ui.weak(format!("Private Inbox chat is off on {}.", row.host.name));
            });
            return back;
        }
        let ready = group.ready();
        let pane = InboxPane {
            density: Density::Desktop,
            back,
            zone: Some(zone),
        };
        if let Some((host, request)) = group.chat.show_detail(ui, &data, ready, pane) {
            group.submit(client, &host, Request::Inbox(request));
            ui.ctx().request_repaint();
        }
        let closed = group.chat.selected().is_none();
        if closed {
            ui.ctx().request_repaint();
        }
        closed
    }
    pub(super) fn feed(
        &self,
        ui: &mut egui::Ui,
        jobs: &[&ScheduledJob],
        source: Option<u64>,
        zone: Tz,
        loading: bool,
        group: &Group,
    ) -> Option<InboxNavigation> {
        let mut navigation = None;
        let now = Instant::now();
        let mut shared = group.feed.inbox(now);
        for job in jobs {
            shared
                .checks
                .local(job, self.report(job.id).map(|(report, _)| report));
        }
        let empty = jobs.is_empty()
            && shared.agents.is_empty()
            && shared.items.is_empty()
            && shared.checks.is_empty();
        let remote = self.selected_shared(group);
        let chat = group.chat.selected();
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Inbox").font(theme::display(17.0)));
            if !empty {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = ui.add(egui::Button::new("+").frame(false));
                    button.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Add connection")
                    });
                    if button.on_hover_text("Add connection").clicked() {
                        navigation = Some(InboxNavigation::AddConnection);
                    }
                });
            }
        });
        if let Some(prompt) = shared.checks.show(ui, Density::Desktop, true) {
            navigation = Some(InboxNavigation::AskGeni(prompt));
        }
        if !shared.checks.is_empty()
            && jobs.is_empty()
            && shared.agents.is_empty()
            && shared.items.is_empty()
        {
            ui.weak("No shared Inbox items.");
        }
        ui.add_space(if shared.checks.is_empty() { 15.0 } else { 6.0 });
        egui::ScrollArea::vertical()
            .id_salt("inbox-feed")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(host) = group.feed.unavailable(now).next() {
                    ui.weak(format!("Couldn’t refresh {host}. Checking again…"));
                }
                if empty {
                    if loading || group.feed.checking() {
                        ui.weak("Checking agents…");
                    } else {
                        ui.weak(
                            "Set up an email, Slack, Jira or GitHub agent to see updates here.",
                        );
                        if togle_native_terminal::ui::assistant::setup::suggest(
                            ui,
                            Density::Desktop,
                            togle_session::group_reports::Page::Inbox,
                        ) {
                            navigation = Some(InboxNavigation::AskGeni(
                                togle_session::group_reports::Page::Inbox.into(),
                            ));
                        }
                        if ui.link("Add connection").clicked() {
                            navigation = Some(InboxNavigation::AddConnection);
                        }
                    }
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                if !jobs.is_empty() || !shared.agents.is_empty() {
                    section_label(ui, Density::Desktop, "Background agents");
                    for job in jobs {
                        let selected =
                            !remote && source == Some(job.id) && self.selected_update.is_none();
                        let count = self.report(job.id).map_or(0, |(_, items)| {
                            items.iter().filter(|item| !item.handled).count()
                        });
                        if ui
                            .push_id(job.id, |ui| {
                                source_row(
                                    ui,
                                    Density::Desktop,
                                    &job.schedule.title,
                                    job.schedule.service,
                                    count,
                                    selected,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            navigation = Some(InboxNavigation::Source(job.id));
                        }
                    }
                    for agent in &shared.agents {
                        let data = agent.data;
                        let device = agent.host.id;
                        let label = format!("{} · {}", data.source, agent.host.name);
                        let count = shared.pending_for(agent);
                        let id = access_id(device, &data.access);
                        if ui
                            .push_id(id, |ui| {
                                source_row(
                                    ui,
                                    Density::Desktop,
                                    &label,
                                    agent.service(),
                                    count,
                                    chat == Some((device, &data.access)),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            navigation = Some(InboxNavigation::Chat(
                                device.to_string(),
                                data.access.clone(),
                            ));
                        }
                    }
                }
                let items = self.merged(jobs, &shared);
                if !items.is_empty() {
                    ui.add_space(13.0);
                    inbox_rule(ui);
                    ui.add_space(10.0);
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut sections = Sections::default();
                for (index, row) in items.into_iter().enumerate() {
                    let (handled, regular, Reverse(timestamp)) = row.key();
                    let time = sections.show(ui, handled, !regular, timestamp, Some(zone));
                    let nav = row.nav();
                    let (selected, id) = match &nav {
                        InboxNavigation::Update(update) => (
                            !remote && self.selected_update == Some(*update),
                            egui::Id::new(update),
                        ),
                        InboxNavigation::Chat(device, access) => (
                            chat == Some((device.as_str(), access)),
                            access_id(device, access),
                        ),
                        InboxNavigation::Summary(summary) => (
                            self.summary.as_ref() == Some(summary),
                            egui::Id::new((index, summary)),
                        ),
                        _ => unreachable!(),
                    };
                    if ui
                        .push_id(id, |ui| {
                            UpdateRow {
                                source: &row.source(),
                                title: row.title(),
                                handled,
                                urgent: !regular,
                                time: time.as_deref(),
                            }
                            .desktop(ui, selected)
                        })
                        .inner
                        .clicked()
                    {
                        navigation = Some(nav);
                    }
                }
            });
        navigation
    }
}
