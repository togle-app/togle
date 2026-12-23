//! The page with every agent under the device that runs it. The shared roster
//! draws it, and this file says what the phone knows about each device.
use super::{
    super::{DeviceTask, OutgoingReply, chat::queued_card, device_channel, now as wall_clock},
    Agents, Device, Instant, Open, Selection,
};
use eframe::egui::Ui;
use std::collections::BTreeMap;
use togle_native_terminal::ui::{
    self, Density, Icon, SessionStatus, SheetAction, ToolbarIcon, UsageReading,
    page::{ButtonStyle, Words, button},
    phone_page::{PageWidth, list_page, page_title, title_action},
    queued_replies,
    roster::{DeviceLink, RosterDevice, RosterPress, RosterRow, roster_summary},
    sheet_choice, touch_sheet,
};

const TOUCH: Density = Density::Touch;

/// What stands on the page besides the devices.
#[derive(Default)]
pub(in crate::phone) struct Page<'a> {
    pub active: Option<&'a str>,
    /// This phone can add another device now.
    pub adds: bool,
    pub problem: Option<&'a str>,
    /// The replies that wait on this phone for any device, and which of them
    /// is on its way.
    pub queued: &'a [(&'a OutgoingReply, bool)],
    pub queue_problem: Option<&'a str>,
}

/// What someone pressed that is not about one of the devices.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::phone) enum PageAction {
    AddDevice,
    /// Pair this phone with the computer that manages the group now.
    Replace,
    /// Take back the reply with this ID.
    Unqueue(String),
}

pub(in crate::phone) fn agent_item(row: &DeviceTask) -> bool {
    ui::is_agent_report(&row.agent, row.can_read)
}

pub(in crate::phone) fn program(row: &DeviceTask) -> &str {
    if let Some(provider) = ui::provider_for(&row.agent) {
        return provider.label();
    }
    match row.agent.to_ascii_lowercase().as_str() {
        "archive" | "acp" => "Saved conversation",
        "terminal" => "Terminal",
        _ if row.agent.is_empty() => "Agent",
        _ => &row.agent,
    }
}

/// `opening` is the session that someone chose, while its device still gets
/// the question whether it may open.
fn device<'a>(
    id: &'a str,
    host: &'a Device,
    now: Instant,
    opening: Option<(&str, &str)>,
) -> RosterDevice<'a> {
    let link = host.link(now);
    let rows = host.report.iter().flat_map(|report| &report.tasks);
    let rows = rows.filter(|row| agent_item(row)).map(|task| {
        let provider = ui::provider_for(&task.agent);
        let title = host.title(task);
        let standing = task.standing();
        // Its last conversation stays on this phone, and its terminal does not.
        let terminal = task.remote_terminal && !(host.is_silent() && task.can_read);
        RosterRow {
            key: &task.key,
            title: ui::title_without_provider(title, provider),
            account: ui::account_badge(task.profile_label.as_deref(), title, provider),
            provider,
            program: program(task),
            folder: &task.folder,
            elsewhere: task.elsewhere,
            updated: task.updated_at,
            status: SessionStatus::from_report(standing.state, false),
            says: standing.says,
            chat: task.can_read,
            terminal,
            opening: opening == Some((id, task.key.as_str())),
        }
    });
    RosterDevice {
        id,
        name: &host.name,
        server: host.server,
        link,
        rows: rows.collect(),
        starts: host.fresh(now).is_some_and(|report| report.agent_setup),
        history: host.history(now),
        usage: match (link, &host.report) {
            (DeviceLink::Offline, _) => UsageReading::Offline,
            (DeviceLink::Update, _) => UsageReading::Unavailable,
            (_, None) => UsageReading::Loading,
            (_, Some(report)) => {
                let usage = report.agent_usage.as_ref();
                usage.map_or(UsageReading::Private, UsageReading::Report)
            }
        },
    }
}

/// What someone chose in the sheet for all devices.
enum Command {
    Refresh,
    Replace,
    Open(Selection),
    Close,
}

fn commands(
    ui: &mut Ui,
    hosts: &BTreeMap<String, Device>,
    active: Option<&str>,
    now: Instant,
) -> Option<Command> {
    let mut chosen = None;
    let mut open = |device: &str, open| {
        let device = device.to_owned();
        chosen = Some(Command::Open(Selection { device, open }));
    };
    Words::Heading.show(ui, TOUCH, "Paired devices");
    for (id, host) in hosts {
        let answers = host.fresh(now).is_some();
        let current = active == Some(id.as_str());
        let row = ui.add_enabled_ui(answers, |ui| sheet_choice(ui, id, &host.name, current));
        if row.inner.clicked() {
            open(id, Open::Select);
        }
    }
    let shells = hosts.iter().flat_map(|(id, host)| {
        let rows = host.fresh(now).into_iter().flat_map(|list| &list.tasks);
        let shells = rows.filter(|row| !agent_item(row) && row.remote_terminal);
        shells.map(move |row| (id, host, row))
    });
    for (index, (id, host, row)) in shells.enumerate() {
        if index == 0 {
            Words::Title.show(ui, TOUCH, "Standalone terminals");
        }
        let place = format!("{} · {}", host.name, row.folder);
        let label = format!("{} on {place}", row.title);
        let action = SheetAction {
            detail: Some(&place),
            label: &label,
            ..SheetAction::new(Icon::Computer, &row.title)
        };
        if action.show(ui, true).clicked() {
            open(id, Open::Terminal(row.key.clone()));
        }
    }
    let commands = [
        (Icon::Refresh, "Refresh agents", Command::Refresh),
        (Icon::Computer, "Pair with replacement", Command::Replace),
    ];
    for (icon, label, command) in commands {
        if SheetAction::new(icon, label).show(ui, true).clicked() {
            chosen = Some(command);
        }
    }
    if button(ui, TOUCH, "Close", ButtonStyle::Link, true).clicked() {
        chosen = Some(Command::Close);
    }
    chosen
}

impl Agents {
    pub(in crate::phone) fn show(&mut self, ui: &mut Ui, page: Page<'_>) -> Option<PageAction> {
        let now = Instant::now();
        let wall = wall_clock().unwrap_or_default();
        let mut action = None;
        let mut chosen = None;
        let mut again = None;
        let mut history = None;
        let opening = self.queued.as_ref();
        let opening = opening.and_then(|open| Some((open.device.as_str(), open.session()?)));
        let hosts = self.hosts.iter();
        let devices: Vec<_> = hosts
            .map(|(id, host)| device(id, host, now, opening))
            .collect();
        list_page(ui, "device-agents", PageWidth::Cards, |ui| {
            page_title(ui, "Agents", &roster_summary(&devices), |ui| {
                if title_action(ui, Icon::Plus, "Add device", page.adds).clicked() {
                    action = Some(PageAction::AddDevice);
                }
                let more = ToolbarIcon::More.show(ui, TOUCH, self.choosing, "Devices");
                self.choosing |= more.clicked();
            });
            for problem in [page.problem, self.error.as_deref()].into_iter().flatten() {
                Words::Problem.show(ui, TOUCH, problem);
            }
            let cards = page.queued.iter().map(|(reply, sends)| {
                let host = self.hosts.get(&reply.host);
                queued_card(reply, host.map_or("the device", |host| &host.name), *sends)
            });
            let cards: Vec<_> = cards.collect();
            let removed = queued_replies(ui, &cards, page.queue_problem);
            if let Some((reply, _)) = removed.and_then(|index| page.queued.get(index)) {
                action = Some(PageAction::Unqueue(reply.id.clone()));
            }
            match self.roster.show(ui, &devices, device_channel(), wall) {
                Some(RosterPress::Open { device, key, chat }) => {
                    let key = key.to_owned();
                    chosen = Some(Selection {
                        device: device.to_owned(),
                        open: if chat {
                            Open::Chat(key)
                        } else {
                            Open::Terminal(key)
                        },
                    });
                }
                Some(RosterPress::Start(device)) => {
                    chosen = Some(Selection {
                        device: device.to_owned(),
                        open: Open::New,
                    });
                }
                Some(RosterPress::Usage(device)) => again = Some(device.to_owned()),
                Some(RosterPress::History(device, page)) => {
                    history = Some((device.to_owned(), page))
                }
                None => {}
            }
        });
        if self.choosing {
            let id = eframe::egui::Id::new("paired-devices");
            let sheet = touch_sheet(ui.ctx(), id, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                commands(ui, &self.hosts, page.active, now)
            });
            self.choosing = sheet.inner.is_none() && !sheet.should_close();
            match sheet.inner {
                Some(Command::Refresh) => self.ask_again(),
                Some(Command::Replace) => {
                    self.leave();
                    return Some(PageAction::Replace);
                }
                Some(Command::Open(selection)) => chosen = Some(selection),
                Some(Command::Close) | None => {}
            }
        }
        if let Some((id, page)) = history
            && let Some(host) = self.hosts.get_mut(&id)
            && host.show_page(now, page)
        {
            self.queued = None;
            self.last = None;
            ui.ctx().request_repaint();
        }
        if let Some(host) = again.and_then(|id| self.hosts.get_mut(&id)) {
            host.ask_again();
            self.last = None;
        }
        if chosen.is_some() {
            self.error = None;
            self.queued = chosen;
        }
        action
    }
}
