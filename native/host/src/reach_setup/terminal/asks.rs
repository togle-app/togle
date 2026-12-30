//! What the host needs from a renderer before a device hears of a terminal, or
//! before its keys go in. It only asks while it holds its table and waits
//! beside it. Then it goes on, if everything is as it was.
use super::{Burst, Room, SessionState, Terminals, View};
use crate::{process::picture::Coming, renderer::Want};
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
        let tell = self.tell.clone();
        let asked = self.asking(now, room, |terminals, _, id| {
            let lease = terminals.leases.get_mut(id)?;
            let live = lease.live.as_mut()?;
            let process = &sessions.get(&lease.session)?.process;
            let earlier = lease.coming.take().filter(|coming| coming.shows(process));
            let new = earlier.is_none();
            let keys = lease.held.as_mut().map(|(_, burst)| burst);
            let mut keys = keys.filter(|burst| burst.looks && burst.retry <= now);
            if new && keys.is_none() && !live.wants(now) {
                return None;
            }
            let mut coming = earlier.unwrap_or_else(|| {
                if let Some(burst) = &mut keys {
                    return process.pictures().ask_for_keys(burst.look.take());
                }
                // What it draws after this is for the next picture.
                process.watch(&tell);
                process.pictures().ask_for(Want {
                    seen: live.after(),
                    size: lease.size,
                    ..Want::default()
                })
            });
            if new || coming.here(now) {
                return Some((id.to_owned(), coming));
            }
            live.later(now);
            if let Some(burst) = keys {
                burst.retry = now + Burst::RETRY;
            }
            lease.coming = Some(coming);
            None
        });
        asked.into_iter().map(|(_, asked)| asked).collect()
    }

    /// `speak` for whoever only asks. Nobody hears anything yet, so this uses
    /// up no turn.
    pub(super) fn asking<T>(
        &mut self,
        now: Instant,
        room: Room,
        ask: impl FnMut(&mut Self, &View, &str) -> Option<T>,
    ) -> Vec<(View, T)> {
        let turns = (self.rest, self.echo.clone());
        let asked = self.speak(now, room, ask);
        (self.rest, self.echo) = turns;
        asked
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
