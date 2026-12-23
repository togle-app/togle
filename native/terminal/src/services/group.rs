//! Desktop group service reads. Members come from the authenticated Agents
//! directory. A ticket can update only its original member, scope and page.
use crate::devices::PairedSessions;
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::group::{Feed, PairedInbox};
use togle_session::{
    Action, DeviceMeetingResult, Reply,
    group_reports::{Page, Request, Response},
};

const MAX_PENDING: usize = 3;
const UNCONFIRMED: &str =
    "Couldn’t confirm that action. Check the latest report before trying again.";
#[derive(Clone, Debug, PartialEq, Eq)]
struct Member {
    label: String,
    scope: String,
}
struct Ticket {
    id: u64,
    device: String,
    scope: String,
    request: Request,
}

#[derive(Default)]
pub(super) struct Group {
    generation: u64,
    members: BTreeMap<String, Member>,
    pending: BTreeMap<String, Ticket>,
    action: Option<Ticket>,
    pub feed: Feed,
    pub chat: PairedInbox,
    pub error: Option<String>,
}

impl Group {
    pub fn has_input(&self) -> bool {
        self.chat.has_input()
            || self
                .action
                .as_ref()
                .is_some_and(|ticket| match &ticket.request {
                    Request::Inbox(message) => {
                        !matches!(message.command, togle_session::InboxCommand::Read)
                    }
                    Request::Prepare(_) => true,
                    _ => false,
                })
    }
    pub(super) fn scope(&self, device: &str) -> Option<&str> {
        self.members.get(device).map(|m| m.scope.as_str())
    }
    pub fn ready(&self) -> bool {
        self.action.is_none()
    }

    /// The host answers only the connection that asked. A new connection starts with nothing, and a request that
    /// still waited is reported on its page.
    pub fn settle(&mut self, connection: u64, unavailable: bool) {
        if self.generation == connection && !unavailable {
            return;
        }
        let error = match self.action {
            Some(_) => Some(UNCONFIRMED.into()),
            None => self.error.take(),
        };
        *self = Self {
            generation: connection,
            error,
            ..Default::default()
        };
    }

    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &PairedSessions,
        page: Page,
        active: bool,
    ) {
        self.settle(client.generation(), !client.supports_paired_services());
        if !client.supports_paired_services() {
            return;
        }
        let now = Instant::now();
        let members = directory
            .shared_services(now)
            .filter(|(_, status, _)| status.allows(page))
            .filter_map(|(host, _, _)| {
                Some((
                    host.device.clone(),
                    Member {
                        label: host.name.clone(),
                        scope: host.project_task_scope.clone()?,
                    },
                ))
            })
            .collect();
        self.reconcile(page, members);
        self.pending.retain(|_, ticket| {
            let reply = client.call(Action::DeviceRead { ticket: ticket.id }).ok();
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                return true;
            }
            Self::read_result(&mut self.feed, ticket, reply, now);
            false
        });
        if let Some(ticket) = self.action.take() {
            let reply = client.call(Action::DeviceRead { ticket: ticket.id }).ok();
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                self.action = Some(ticket);
            } else {
                self.finish(ticket, reply);
            }
        }
        if active {
            for _ in self.pending.len()..MAX_PENDING {
                let Some(device) = self
                    .feed
                    .next_available(now, None, |id| {
                        !self.pending.contains_key(id)
                            && self
                                .action
                                .as_ref()
                                .is_none_or(|ticket| ticket.device != id)
                    })
                    .map(str::to_owned)
                else {
                    break;
                };
                if let Some(ticket) = self.start(client, &device, Request::List(page)) {
                    self.pending.insert(device, ticket);
                } else {
                    self.feed.failed(&device, now);
                }
            }
        }
        if self.generation != client.generation() || !client.supports_paired_services() {
            self.settle(client.generation(), true);
            return;
        }
        if !self.pending.is_empty() || !self.ready() {
            ctx.request_repaint_after(Duration::from_millis(225))
        } else if active && !self.members.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(700))
        }
    }

    fn reconcile(&mut self, page: Page, members: BTreeMap<String, Member>) {
        if self.feed.page() == Some(page) && self.members == members {
            return;
        }
        let same = |id: &str| {
            self.feed.page() == Some(page)
                && members.get(id).is_some_and(|new| {
                    self.members
                        .get(id)
                        .is_some_and(|old| old.scope == new.scope)
                })
        };
        if self.chat.selected().is_some_and(|(id, _)| !same(id)) {
            self.chat.close();
        }
        if self
            .action
            .as_ref()
            .is_some_and(|ticket| !same(&ticket.device))
        {
            self.action = None;
            self.error =
                Some("Device access changed before confirmation. Review the latest report.".into());
        }
        self.pending.retain(|id, _| same(id));
        let devices = members
            .iter()
            .map(|(device, m)| (device.clone(), m.label.clone()))
            .collect::<Vec<_>>();
        self.feed.reconcile(page, &devices, |id| {
            members.get(id).is_some_and(|new| {
                self.members
                    .get(id)
                    .is_some_and(|old| old.scope == new.scope)
            })
        });
        self.members = members;
    }
    fn start(&self, client: &mut Client, device: &str, request: Request) -> Option<Ticket> {
        if !request.valid()
            || request.page().is_none()
            || self.feed.page() != request.page()
            || self.generation != client.generation()
        {
            return None;
        }
        let scope = self.members.get(device)?.scope.clone();
        let Reply::DeviceReadTicket(id) = client
            .call(Action::StartPairedService {
                device: device.into(),
                scope: scope.clone(),
                request: request.clone(),
            })
            .ok()?
        else {
            return None;
        };
        Some(Ticket {
            id,
            device: device.into(),
            scope,
            request,
        })
    }

    pub fn submit(&mut self, client: &mut Client, device: &str, request: Request) {
        if !self.ready() || matches!(request, Request::List(_)) {
            return;
        }
        self.error = None;
        if let Some(ticket) = self.start(client, device, request) {
            self.action = Some(ticket);
        } else {
            self.changed(device);
        }
    }
    fn read_result(feed: &mut Feed, ticket: &Ticket, reply: Option<Reply>, now: Instant) {
        if let Some(Reply::PairedService {
            device,
            scope,
            response:
                Response::List {
                    report,
                    preparation,
                },
        }) = reply
            && device == ticket.device
            && scope == ticket.scope
            && feed.page() == ticket.request.page()
        {
            feed.received(&device, report, preparation, now);
        } else {
            feed.failed(&ticket.device, now);
        }
    }
    fn changed(&mut self, device: &str) {
        self.feed.failed(device, Instant::now());
        self.feed.refresh(Some(device));
        self.error = Some(UNCONFIRMED.into());
        if self.chat.selected().is_some_and(|(id, _)| id == device) {
            self.chat.close()
        }
    }
    fn finish(&mut self, ticket: Ticket, reply: Option<Reply>) {
        if let Some(Reply::PairedService {
            device,
            scope,
            response,
        }) = reply
            && device == ticket.device
            && scope == ticket.scope
        {
            match (ticket.request, response) {
                (Request::Inbox(command), Response::Inbox(result)) => {
                    match self.chat.receive(&device, command, result) {
                        Ok(refresh) => {
                            if refresh {
                                self.feed.refresh(Some(&device))
                            }
                        }
                        Err(message) => {
                            self.changed(&device);
                            self.error = Some(message.into());
                        }
                    }
                    return;
                }
                (Request::Prepare(_), Response::Prepare(result)) => {
                    self.error = match result {
                        DeviceMeetingResult::Preparing => None,
                        DeviceMeetingResult::Error(message) => Some(message),
                        DeviceMeetingResult::Unavailable => Some(
                            "Preparation access or sources changed. Reopen this meeting.".into(),
                        ),
                    };
                    self.feed.refresh(Some(&device));
                    return;
                }
                _ => {}
            }
        }
        self.changed(&ticket.device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::group_reports::{ProjectCalendar, Report};
    fn group() -> Group {
        let mut g = Group::default();
        g.reconcile(
            Page::Meetings,
            ["a", "b"]
                .into_iter()
                .map(|device| {
                    (
                        device.to_string(),
                        Member {
                            label: "Home".into(),
                            scope: format!("scope-{device}"),
                        },
                    )
                })
                .collect(),
        );
        g
    }
    fn ticket(id: &str) -> Ticket {
        Ticket {
            id: 1,
            device: id.into(),
            scope: format!("scope-{id}"),
            request: Request::List(Page::Meetings),
        }
    }
    fn response(device: &str) -> Option<Reply> {
        Some(Reply::PairedService {
            device: device.into(),
            scope: format!("scope-{device}"),
            response: Response::List {
                report: Some(Report::Meetings(ProjectCalendar::default())),
                preparation: false,
            },
        })
    }
    #[test]
    fn a_request_whose_connection_closed_frees_the_window_with_a_message() {
        let waiting = || {
            let mut g = group();
            g.action = Some(Ticket {
                request: Request::Prepare(togle_session::group_reports::Preparation {
                    meeting: 7,
                    version: 1,
                    grant: "a".repeat(32),
                }),
                ..ticket("a")
            });
            g
        };
        let mut g = waiting();
        g.settle(0, false);
        assert!(g.has_input() && g.error.is_none());
        g.settle(1, false);
        assert!(!g.has_input() && g.ready());
        assert_eq!(g.error.as_deref(), Some(UNCONFIRMED));
        // The message stays while the new connection starts.
        g.settle(1, true);
        g.settle(1, false);
        assert_eq!(g.error.as_deref(), Some(UNCONFIRMED));
        let mut outdated = waiting();
        outdated.settle(0, true);
        assert!(!outdated.has_input() && outdated.error.is_some());
    }

    #[test]
    fn only_the_matching_device_and_pairing_can_publish_a_result() {
        let mut g = group();
        let now = Instant::now();
        Group::read_result(&mut g.feed, &ticket("a"), response("b"), now);
        assert!(!g.feed.available(now));
        let old = Ticket {
            scope: "old".into(),
            ..ticket("a")
        };
        Group::read_result(&mut g.feed, &old, response("a"), now);
        assert!(!g.feed.available(now));
        for id in ["a", "b"] {
            Group::read_result(&mut g.feed, &ticket(id), response(id), now)
        }
        assert_eq!(g.feed.calendars(now).count(), 2);
        g.pending.insert("a".into(), ticket("a"));
        g.action = Some(ticket("a"));
        let mut next = g.members.clone();
        next.get_mut("a").unwrap().scope = "rejoined".into();
        g.reconcile(Page::Meetings, next);
        assert!(g.pending.is_empty() && g.action.is_none());
        assert_eq!(
            g.feed
                .calendars(now)
                .map(|(host, _)| host.id)
                .collect::<Vec<_>>(),
            ["b"]
        );
    }
}
