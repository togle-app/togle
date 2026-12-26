//! Shared Inbox summaries and explicitly authorized private discussions.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_session::{
    DeviceInboxRequest, DeviceInboxResult, InboxAccess, InboxCommand, InboxDiscussion, InboxTurn,
};

#[derive(Default)]
pub struct PairedInbox {
    selected: Option<(String, InboxAccess)>,
    view: Option<(InboxDiscussion, Instant)>,
    paged: Option<Paged>,
    drafts: Drafts,
    deferred: Option<Tap>,
}

/// Unsent input stays on this device. The scope separates computers and
/// grants even if both hosts contain a copy of the same workspace.
#[derive(Default)]
struct Drafts(BTreeMap<(String, String), String>);

impl Drafts {
    fn has_input(&self) -> bool {
        self.0.values().any(|text| !text.is_empty())
    }

    fn accepted(&mut self, scope: &str, channel: &str, command: &InboxCommand) {
        let key = (scope.into(), channel.into());
        if let InboxCommand::Ask {
            text, draft: false, ..
        } = command
            && self
                .0
                .get(&key)
                .is_some_and(|draft| draft.trim() == text.trim())
        {
            self.0.remove(&key);
        }
    }

    /// What someone writes in this conversation.
    fn draft(&mut self, scope: &str, channel: &str) -> &mut String {
        self.0.retain(|_, text| !text.is_empty());
        self.0.entry((scope.into(), channel.into())).or_default()
    }
}

/// The conversation of which someone reads earlier turns, with the later ones.
struct Paged {
    channel: String,
    turns: Vec<InboxTurn>,
    earlier: Option<String>,
}

impl Paged {
    /// Puts a part before the turns of the view.
    fn receive(view: &InboxDiscussion, part: InboxDiscussion) -> Self {
        let mut turns = part.turns;
        turns.retain(|turn| !view.turns.contains(turn));
        turns.extend(view.turns.iter().cloned());
        Self {
            channel: part.channel,
            turns,
            earlier: part.earlier,
        }
    }

    /// Goes on with a new view. False says that turns are missing in between.
    fn follow(&mut self, view: &mut InboxDiscussion) -> bool {
        let first = view.turns.first();
        let mut turns = self.turns.iter();
        let Some(at) = first.and_then(|first| turns.position(|turn| turn == first)) else {
            return false;
        };
        if self.channel != view.channel {
            return false;
        }
        self.turns.truncate(at);
        self.turns.append(&mut view.turns);
        view.turns.clone_from(&self.turns);
        view.earlier.clone_from(&self.earlier);
        true
    }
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
        let fresh = self.at.elapsed() < Duration::from_secs(8) && self.channel == view.channel;
        let revision = match &self.command {
            InboxCommand::SetHandled { revision, .. } | InboxCommand::Snooze { revision, .. } => {
                revision
            }
            InboxCommand::Ask { revision, .. } if view.can_ask => revision,
            InboxCommand::Earlier { .. } => return fresh,
            InboxCommand::Stop => return fresh && view.waiting,
            _ => return false,
        };
        fresh && !view.waiting && *revision == view.revision
    }
}

impl PairedInbox {
    pub fn close(&mut self) {
        self.cancel_pending();
        self.selected = None;
        self.view = None;
        self.paged = None;
    }

    pub fn cancel_pending(&mut self) {
        self.deferred = None;
    }

    /// Something else goes out before what someone did, so its time starts
    /// again.
    pub fn hold(&mut self) {
        if let Some(tap) = &mut self.deferred {
            tap.at = Instant::now();
        }
    }

    /// Forgets the computers that are not in the group any more.
    pub fn keep(&mut self, listed: impl Fn(&str) -> bool) {
        if self.selected().is_some_and(|(host, _)| !listed(host)) {
            self.close();
        }
        self.drafts.0.retain(|(scope, _), _| {
            let host = scope.rsplit_once('/').map(|(host, _)| host);
            host.is_some_and(&listed)
        });
    }

    pub fn has_input(&self) -> bool {
        self.deferred.is_some() || self.drafts.has_input()
    }

    pub fn selected(&self) -> Option<(&str, &InboxAccess)> {
        self.selected
            .as_ref()
            .map(|(host, access)| (host.as_str(), access))
    }

    pub fn select(&mut self, host: &str, access: &InboxAccess) {
        self.cancel_pending();
        self.selected = Some((host.into(), access.clone()));
        self.view = None;
        self.paged = None;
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
            // Someone went on after they marked it. The list still changes.
            let marked = matches!(
                request.command,
                InboxCommand::SetHandled { .. } | InboxCommand::Snooze { .. }
            );
            return Ok(marked && matches!(result, DeviceInboxResult::Discussion(_)));
        }
        match result {
            DeviceInboxResult::Discussion(mut view) => {
                if matches!(
                    request.command,
                    InboxCommand::SetHandled { .. } | InboxCommand::Snooze { .. }
                ) {
                    self.close();
                    return Ok(true);
                }
                let scope = format!("{host}/{}", request.access.grant);
                self.drafts
                    .accepted(&scope, &view.channel, &request.command);
                if matches!(request.command, InboxCommand::Earlier { .. }) {
                    // The rest of the page stays as the last reading left it.
                    if let Some((shown, _)) = &mut self.view
                        && shown.channel == view.channel
                    {
                        let paged = Paged::receive(shown, view);
                        shown.turns.clone_from(&paged.turns);
                        shown.earlier.clone_from(&paged.earlier);
                        self.paged = Some(paged);
                    }
                    return Ok(false);
                }
                self.paged.take_if(|paged| !paged.follow(&mut view));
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

    /// The conversation that is open, once its computer sent it.
    pub fn view(&self) -> Option<&InboxDiscussion> {
        let (view, _) = self.view.as_ref()?;
        Some(view)
    }

    /// The same with what someone writes in it.
    pub fn talk(&mut self) -> Option<(&InboxDiscussion, &mut String)> {
        let (host, access) = self.selected.as_ref()?;
        let (view, _) = self.view.as_ref()?;
        let scope = format!("{host}/{}", access.grant);
        Some((view, self.drafts.draft(&scope, &view.channel)))
    }

    /// Something that someone did has not gone out yet.
    pub fn waits(&self) -> bool {
        self.deferred.is_some()
    }

    /// The same for a question.
    pub fn asks(&self) -> bool {
        let waits = self.deferred.as_ref();
        waits.is_some_and(|tap| matches!(tap.command, InboxCommand::Ask { .. }))
    }

    /// Keeps what someone did until [`poll`](Self::poll) can ask for it.
    pub fn tell(&mut self, command: InboxCommand) {
        if let Some((view, _)) = &self.view {
            self.deferred = Some(Tap {
                at: Instant::now(),
                channel: view.channel.clone(),
                command,
            });
        }
    }

    /// The next request for a page that draws the conversation by itself.
    /// `ready` is false while another request runs. An error says why what
    /// someone did can't happen anymore.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        ready: bool,
    ) -> Result<Option<(String, DeviceInboxRequest)>, &'static str> {
        let Some((host, access)) = self.selected.clone() else {
            return Ok(None);
        };
        let request = |command| Some((host, DeviceInboxRequest { access, command }));
        let old = |at: &Instant| at.elapsed() > Duration::from_secs(12);
        if self.view.as_ref().is_some_and(|(_, at)| old(at)) {
            self.view = None;
            self.cancel_pending();
        }
        let Some((view, at)) = &self.view else {
            return Ok(ready.then(|| request(InboxCommand::Read)).flatten());
        };
        if let Some(tap) = self.deferred.take() {
            if !tap.current(view) {
                return Err("The conversation changed. Review it before trying again.");
            }
            if ready {
                return Ok(request(tap.command));
            }
            self.deferred = Some(tap);
            return Ok(None);
        }
        let refresh = Duration::from_millis(if view.waiting { 800 } else { 4000 });
        let left = refresh.saturating_sub(at.elapsed());
        ctx.request_repaint_after(left.max(Duration::from_millis(250)));
        Ok((left.is_zero() && ready)
            .then(|| request(InboxCommand::Read))
            .flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{InboxRole, InboxTarget};

    #[test]
    fn only_the_accepted_input_is_cleared() {
        let mut input = Drafts::default();
        for scope in ["local", "other"] {
            input.0.insert((scope.into(), "a".into()), "Unsent".into());
        }
        let command = |text: &str, draft| InboxCommand::Ask {
            revision: "test".into(),
            text: text.into(),
            draft,
        };
        input.accepted("local", "a", &command("Unsent", true));
        input.accepted("local", "a", &command("Earlier text", false));
        assert_eq!(input.0.len(), 2);
        input.accepted("local", "a", &command("Unsent", false));
        assert_eq!(input.0.len(), 1);
        assert_eq!(input.0[&("other".into(), "a".into())], "Unsent");
        assert!(input.has_input());
        input.draft("other", "a").clear();
        assert!(!input.has_input());
    }

    /// The conversation about a letter, once its computer sent it.
    fn opened(host: &str) -> PairedInbox {
        let access = InboxAccess {
            grant: "a".repeat(32),
            target: InboxTarget {
                job: 4,
                version: 1,
                update: None,
            },
        };
        let mut talk = PairedInbox::default();
        talk.select(host, &access);
        let read = DeviceInboxRequest {
            access,
            command: InboxCommand::Read,
        };
        let view = InboxDiscussion {
            channel: "mail".into(),
            revision: "latest".into(),
            ..InboxDiscussion::default()
        };
        let view = DeviceInboxResult::Discussion(view);
        assert_eq!(talk.receive(host, read, view), Ok(false));
        talk
    }

    #[test]
    fn a_mark_that_waits_for_a_reply_does_not_run_out_of_time() {
        let ctx = egui::Context::default();
        for held in [true, false] {
            let mut talk = opened("desktop");
            talk.tell(InboxCommand::SetHandled {
                revision: "latest".into(),
                handled: true,
            });
            let long_ago = Instant::now().checked_sub(Duration::from_secs(10));
            talk.deferred.as_mut().unwrap().at = long_ago.unwrap();
            if held {
                talk.hold();
            }
            let next = talk.poll(&ctx, true);
            let marks = |request: &DeviceInboxRequest| {
                matches!(request.command, InboxCommand::SetHandled { .. })
            };
            match next {
                Ok(Some((_, request))) => assert!(held && marks(&request)),
                Ok(None) => panic!("nothing became of the mark"),
                Err(_) => assert!(!held),
            }
        }
    }

    #[test]
    fn only_the_computer_that_leaves_takes_its_conversation_along() {
        for left in ["desktop", "server"] {
            let mut talk = opened("desktop");
            *talk.talk().unwrap().1 = "Which day?".into();
            talk.keep(|host| host != left);
            let stays = left == "server";
            assert_eq!(talk.selected().is_some(), stays);
            assert_eq!(talk.has_input(), stays);
        }
    }

    #[test]
    fn earlier_turns_stay_before_the_ones_that_every_reading_brings() {
        let access = InboxAccess {
            grant: "a".repeat(32),
            target: InboxTarget {
                job: 4,
                version: 1,
                update: None,
            },
        };
        let view = |turns: std::ops::Range<i64>, earlier: Option<&str>| InboxDiscussion {
            channel: "mail".into(),
            turns: turns
                .map(|at| InboxTurn {
                    role: InboxRole::Question,
                    text: format!("Question {at}"),
                    at,
                    run: None,
                })
                .collect(),
            earlier: earlier.map(str::to_owned),
            can_ask: true,
            ..InboxDiscussion::default()
        };
        let mut talk = PairedInbox::default();
        talk.select("desktop", &access);
        let get = |talk: &mut PairedInbox, command, view| {
            let request = DeviceInboxRequest {
                access: access.clone(),
                command,
            };
            let result = DeviceInboxResult::Discussion(view);
            talk.receive("desktop", request, result).unwrap();
        };
        let earlier = |before: &str| InboxCommand::Earlier {
            before: before.into(),
        };
        let shown = |talk: &PairedInbox| {
            let view = talk.view().unwrap();
            let turns: Vec<_> = view.turns.iter().map(|turn| turn.at).collect();
            (turns, view.earlier.clone())
        };
        get(&mut talk, InboxCommand::Read, view(6..9, Some("held 3")));
        assert_eq!(shown(&talk), ((6..9).collect(), Some("held 3".into())));
        // A question came meanwhile, so the part ends with a turn from here.
        get(&mut talk, earlier("held 3"), view(3..7, Some("")));
        assert_eq!(shown(&talk), ((3..9).collect(), Some(String::new())));
        get(&mut talk, InboxCommand::Read, view(7..10, Some("held 3")));
        assert_eq!(shown(&talk), ((3..10).collect(), Some(String::new())));
        get(&mut talk, earlier(""), view(0..3, None));
        assert_eq!(shown(&talk), ((0..10).collect(), None));
        // Too much is new, or another conversation: only the new part shows.
        get(&mut talk, InboxCommand::Read, view(20..23, Some("held 3")));
        assert_eq!(shown(&talk), ((20..23).collect(), Some("held 3".into())));
        get(&mut talk, earlier("held 3"), view(17..20, None));
        talk.select("desktop", &access);
        get(&mut talk, InboxCommand::Read, view(20..23, None));
        assert_eq!(shown(&talk), ((20..23).collect(), None));
    }
}
