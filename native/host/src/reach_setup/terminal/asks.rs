//! What the host needs from a renderer before a device hears of a terminal. It
//! only asks while it holds its table and waits beside it. Then it goes on, if
//! everything is as it was.
use super::{Room, SessionState, Terminals};
use crate::process::picture::Coming;
use std::{collections::BTreeMap, time::Instant};

impl Terminals {
    /// Asks for the pictures of the followed terminals that are due, as far as
    /// there is room. One that is still on its way holds nobody up. The others
    /// have their turn meanwhile.
    pub(crate) fn asks(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        now: Instant,
        room: Room,
    ) -> BTreeMap<String, Coming> {
        self.notice(sessions, now);
        let (rest, tell) = (self.rest, self.tell.clone());
        let asked = self.speak(now, room, |terminals, _, id| {
            let lease = terminals.leases.get_mut(id)?;
            let live = lease.live.as_mut()?;
            let process = &sessions.get(&lease.session)?.process;
            let earlier = lease.coming.take().filter(|coming| coming.shows(process));
            let new = earlier.is_none();
            if new && !live.wants(now) {
                return None;
            }
            let mut coming = earlier.or_else(|| {
                // What it draws after this is for the next picture.
                process.watch(&tell);
                process.pictures().ask(live.after(), 0).ok()
            });
            if coming
                .as_mut()
                .is_some_and(|coming| new || coming.here(now))
            {
                return Some((id.to_owned(), coming?));
            }
            live.later(now);
            lease.coming = coming;
            None
        });
        // Nobody heard anything yet.
        self.rest = rest;
        asked.into_iter().map(|(_, asked)| asked).collect()
    }

    /// Before a request that waited goes through the table again.
    pub(crate) fn ready(&mut self, ready: Option<Coming>) {
        self.ready = ready;
    }

    /// What the last request needs first. Nothing of it happened then.
    pub(crate) fn needs(&mut self) -> Option<Coming> {
        self.ready = None;
        self.needs.take()
    }
}
