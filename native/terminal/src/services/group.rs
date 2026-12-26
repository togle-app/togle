//! Desktop group service reads. Members come from the authenticated Sessions
//! directory. A ticket can update only its original member, scope and page.
use crate::devices::{PairedSessions, UsageAccess};
use crate::launcher::refresh;
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::group::Feed;
use togle_session::{
    Action, DeviceInboxRequest, DeviceInboxResult, DeviceMeetingResult, InboxCommand, Reply,
    group_reports::{CheckStatus, Page, Request, Response},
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

/// What another computer said about a private conversation. Without a result,
/// nobody knows whether the request arrived.
pub(super) struct Answer {
    pub device: String,
    pub request: DeviceInboxRequest,
    pub result: Option<DeviceInboxResult>,
}

/// The agents of a computer that answered since this window opened.
pub(super) struct Known {
    pub name: String,
    pub checks: Vec<CheckStatus>,
    /// Nobody can reach the computer now.
    pub away: bool,
    pub scope: String,
}

#[derive(Default)]
pub(super) struct Group {
    generation: u64,
    members: BTreeMap<String, Member>,
    pub known: BTreeMap<String, Known>,
    pending: BTreeMap<String, Ticket>,
    action: Option<Ticket>,
    pub feed: Feed,
    pub answers: Vec<Answer>,
    pub error: Option<String>,
}

impl Group {
    pub fn has_input(&self) -> bool {
        self.action
            .as_ref()
            .is_some_and(|ticket| match &ticket.request {
                Request::Inbox(message) => !matches!(message.command, InboxCommand::Read),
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

    /// Gives up on a request about a conversation, and says so to whoever
    /// follows it. Returns whether it was one.
    fn lost(&mut self, ticket: Ticket) -> bool {
        let Request::Inbox(request) = ticket.request else {
            return false;
        };
        self.answers.push(Answer {
            device: ticket.device,
            request,
            result: None,
        });
        true
    }

    /// The host answers only the connection that asked. A new connection starts with nothing, and a request that
    /// still waited is reported on its page.
    pub fn settle(&mut self, connection: u64, unavailable: bool) {
        if self.generation == connection && !unavailable {
            return;
        }
        let conversation = self.action.take().map(|ticket| self.lost(ticket));
        let error = match conversation {
            Some(false) => Some(UNCONFIRMED.into()),
            _ => self.error.take(),
        };
        *self = Self {
            generation: connection,
            answers: std::mem::take(&mut self.answers),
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
        let paired = directory.usage_hosts(now).filter_map(|(host, access)| {
            let scope = host.project_task_scope.as_deref()?;
            Some((
                host.device.as_str(),
                (scope, access == UsageAccess::Offline),
            ))
        });
        self.keep_known(&paired.collect());
        let waiting = self.pending.len();
        self.pending.retain(|_, ticket| {
            let reply = refresh::call(client, Action::DeviceRead { ticket: ticket.id }).ok();
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                return true;
            }
            Self::read_result(&mut self.feed, ticket, reply, now);
            false
        });
        if self.pending.len() != waiting {
            self.remember(now);
        }
        if let Some(ticket) = self.action.take() {
            let reply = refresh::call(client, Action::DeviceRead { ticket: ticket.id }).ok();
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

    /// A computer that goes offline keeps its agents here. One that is no
    /// longer paired in the same way, or shares nothing now, leaves nothing.
    fn keep_known(&mut self, paired: &BTreeMap<&str, (&str, bool)>) {
        self.known.retain(|device, known| {
            let Some((scope, away)) = paired.get(device.as_str()) else {
                return false;
            };
            known.away = *away;
            *scope == known.scope && (*away || self.members.contains_key(device))
        });
    }

    fn remember(&mut self, now: Instant) {
        for (host, checks) in self.feed.checks(now) {
            let Some(member) = self.members.get(host.id) else {
                continue;
            };
            let known = Known {
                name: host.name.into(),
                checks: checks.to_vec(),
                away: false,
                scope: member.scope.clone(),
            };
            self.known.insert(host.id.into(), known);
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
        let changed = self.action.take_if(|ticket| !same(&ticket.device));
        self.pending.retain(|id, _| same(id));
        if let Some(ticket) = changed
            && !self.lost(ticket)
        {
            self.error =
                Some("Device access changed before confirmation. Review the latest report.".into());
        }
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
        let action = Action::StartPairedService {
            device: device.into(),
            scope: scope.clone(),
            request: request.clone(),
        };
        let Reply::DeviceReadTicket(id) = refresh::call(client, action).ok()? else {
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
    /// Sends a request about a private conversation. What its computer says
    /// comes to `answers`.
    pub fn ask(&mut self, client: &mut Client, device: &str, request: DeviceInboxRequest) -> bool {
        if self.ready() {
            self.action = self.start(client, device, Request::Inbox(request));
            return self.action.is_some();
        }
        false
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
    }
    fn finish(&mut self, ticket: Ticket, reply: Option<Reply>) {
        if let Request::Inbox(request) = ticket.request {
            let result = match reply {
                Some(Reply::PairedService {
                    device,
                    scope,
                    response: Response::Inbox(result),
                }) if device == ticket.device && scope == ticket.scope => Some(result),
                _ => None,
            };
            self.answers.push(Answer {
                device: ticket.device,
                request,
                result,
            });
            return;
        }
        if let Some(Reply::PairedService {
            device,
            scope,
            response,
        }) = reply
            && device == ticket.device
            && scope == ticket.scope
            && let (Request::Prepare(_), Response::Prepare(result)) = (ticket.request, response)
        {
            self.error = match result {
                DeviceMeetingResult::Preparing => None,
                DeviceMeetingResult::Error(message) => Some(message),
                DeviceMeetingResult::Unavailable => {
                    Some("Preparation access or sources changed. Reopen this meeting.".into())
                }
            };
            self.feed.refresh(Some(&device));
            return;
        }
        self.changed(&ticket.device);
    }
}

#[cfg(test)]
impl Group {
    /// One paired computer that answered at this moment.
    pub(super) fn sample(
        page: Page,
        device: &str,
        name: &str,
        report: togle_session::group_reports::Report,
        at: Instant,
    ) -> Self {
        let mut group = Self::default();
        let member = Member {
            label: name.into(),
            scope: format!("scope-{device}"),
        };
        group.reconcile(page, [(device.to_owned(), member)].into());
        assert!(group.feed.received(device, Some(report), true, at));
        group.remember(at);
        group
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
    fn whoever_follows_a_conversation_hears_that_its_request_got_lost() {
        let target = togle_session::InboxTarget {
            job: 8,
            version: 1,
            update: None,
        };
        let request = DeviceInboxRequest {
            access: togle_session::InboxAccess {
                grant: "grant".into(),
                target,
            },
            command: InboxCommand::Read,
        };
        let waiting = || {
            let mut g = group();
            g.action = Some(Ticket {
                request: Request::Inbox(request.clone()),
                ..ticket("a")
            });
            g
        };
        let lost = |mut g: Group| {
            assert!(g.ready() && g.error.is_none());
            let answer = g.answers.pop().unwrap();
            assert!(g.answers.is_empty() && answer.result.is_none());
            answer.device
        };
        let mut closed = waiting();
        closed.settle(1, false);
        assert_eq!(lost(closed), "a");
        let mut rejoined = waiting();
        rejoined.reconcile(Page::Meetings, BTreeMap::new());
        assert_eq!(lost(rejoined), "a");
        // Only the computer that was asked can answer.
        let result = |device: &str| {
            let mut g = waiting();
            let ticket = g.action.take().unwrap();
            let reply = Reply::PairedService {
                device: device.into(),
                scope: format!("scope-{device}"),
                response: Response::Inbox(DeviceInboxResult::Denied),
            };
            g.finish(ticket, Some(reply));
            g.answers.pop().unwrap().result.is_some()
        };
        assert_eq!((result("a"), result("b")), (true, false));
    }

    #[test]
    fn the_agents_of_a_computer_stay_known_until_its_access_changes() {
        let known = |paired: &[(&str, (&str, bool))]| {
            let mut g = group();
            let now = Instant::now();
            for id in ["a", "b"] {
                Group::read_result(&mut g.feed, &ticket(id), response(id), now);
            }
            g.remember(now);
            assert_eq!(g.known.len(), 2);
            // Nothing of an offline computer is in the feed anymore.
            let mut members = g.members.clone();
            members.remove("a");
            g.reconcile(Page::Meetings, members);
            g.keep_known(&paired.iter().copied().collect());
            let known = g.known.iter();
            known
                .map(|(id, known)| (id.clone(), known.away))
                .collect::<Vec<_>>()
        };
        let b = ("b", ("scope-b", false));
        let all = [("a".to_owned(), true), ("b".to_owned(), false)];
        assert_eq!(known(&[("a", ("scope-a", true)), b]), all);
        let rest = [("b".to_owned(), false)];
        // It is there and shares nothing, it has a new pairing, or it is gone.
        assert_eq!(known(&[("a", ("scope-a", false)), b]), rest);
        assert_eq!(known(&[("a", ("rejoined", true)), b]), rest);
        assert_eq!(known(&[b]), rest);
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
