//! Read one host at a time on the existing authenticated connection.
//! Never queue a question, confirmation or editor change during discovery.
use super::{Availability, Command, Panel, Reply, Vault};

impl Panel {
    pub(super) fn reset_discovery(&mut self) {
        self.switching = None;
        self.status.clear();
        self.last_check = None;
    }

    pub(super) fn discover(&self) -> Option<Command> {
        if self.switching.is_some() {
            return None;
        }
        self.hosts
            .iter()
            .find(|(id, _)| !self.status.contains_key(id))
            .map(|(id, _)| Command::Discover(id.clone()))
    }

    fn record_host(&mut self, host: String, reply: Reply) -> Option<String> {
        // The user might have closed Geni, used Back, or chosen an already
        // checked peer while a slower status request was still running.
        if !self.open
            || !self.hosts.iter().any(|(id, _)| *id == host)
            || !self.picking
                && self
                    .chosen
                    .as_ref()
                    .is_some_and(|chosen| self.hosts.iter().any(|(id, _)| id == chosen))
        {
            return None;
        }
        self.status.insert(host, Availability::from_reply(reply));
        if self
            .hosts
            .iter()
            .any(|(id, _)| !self.status.contains_key(id))
        {
            return None;
        }
        self.last_check = Some(std::time::Instant::now());
        if self.chosen.is_some()
            || self.picking
            || self.switching.is_some()
            || !self.draft.is_empty()
        {
            return None;
        }
        let mut allowed = self.status.iter().filter(|(_, access)| access.allowed());
        let (only, _) = allowed.next()?;
        allowed.next().is_none().then(|| only.clone())
    }

    pub(in crate::phone) fn discovered(&mut self, vault: &Vault, host: String, reply: Reply) {
        if let Some(id) = self.record_host(host, reply) {
            self.select(vault, id)
        }
    }

    pub(super) fn needs_discard(&self, host: &str) -> bool {
        !self.draft.is_empty() && self.chosen.as_deref() != Some(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::geni::Request;

    fn panel() -> Panel {
        Panel {
            open: true,
            hosts: vec![("pc".into(), "PC".into()), ("vps".into(), "Cloud".into())],
            ..Default::default()
        }
    }
    #[test]
    fn published_status_is_selectable_before_the_last_host_and_never_overrides_a_choice() {
        let mut p = panel();
        assert!(matches!(p.next(),Some(Command::Discover(id)) if id=="pc"));
        assert!(p.record_host("pc".into(), Reply::NoConnection).is_none());
        assert!(p.status["pc"].allowed());
        assert!(matches!(p.next(),Some(Command::Discover(id)) if id=="vps"));
        p.chosen = Some("pc".into());
        p.draft.text = "private".into();
        assert!(p.record_host("vps".into(), Reply::NoConnection).is_none());
        assert!(!p.status.contains_key("vps"));
        assert_eq!(p.draft.text, "private");
        assert!(matches!(p.next(),Some(Command::Request(id,Request::Status)) if id=="pc"));
    }
    #[test]
    fn a_fresh_phone_waits_for_all_peers_before_selecting_the_only_authorized_host() {
        let mut p = panel();
        assert!(p.record_host("other".into(), Reply::NoConnection).is_none());
        assert!(p.record_host("pc".into(), Reply::Unavailable).is_none());
        assert_eq!(
            p.record_host("vps".into(), Reply::NoConnection).as_deref(),
            Some("vps")
        );
        p.reset_discovery();
        p.picking = true;
        assert!(p.record_host("pc".into(), Reply::Denied).is_none());
        assert!(p.record_host("vps".into(), Reply::NoConnection).is_none());
        assert!(p.next().is_none());
        p.reset_discovery();
        p.picking = false;
        assert!(p.record_host("pc".into(), Reply::NoConnection).is_none());
        assert!(p.record_host("vps".into(), Reply::NoConnection).is_none());
    }
    #[test]
    fn only_an_explicit_choice_can_discard_a_hidden_draft() {
        let mut p = panel();
        p.chosen = Some("pc".into());
        p.picking = true;
        p.draft.text = "private".into();
        p.draft.connection_changed();
        assert!(!p.needs_discard("pc"));
        assert!(p.needs_discard("vps"));
        p.switching = Some("vps".into());
        assert!(p.next().is_none());
        p.reset_discovery();
        assert!(p.switching.is_none() && p.draft.needs_review());
        assert_eq!(p.chosen.as_deref(), Some("pc"));
    }
}
