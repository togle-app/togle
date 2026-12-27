//! The terminals of the paired agents that are not in front. Each keeps its
//! last screen, so that going back to one shows it at once. Different agents
//! can have the same name, project and provider. A pairing and a session key
//! tell them apart.
use super::{
    PairedSessions,
    terminal::{TerminalClient, Terminals},
};
use eframe::egui;
use std::{collections::BTreeSet, path::Path, time::Instant};

type Key = (String, String, String);

/// How many stay.
const BEHIND: usize = 5;

/// The last one was in front last.
#[derive(Default)]
pub(super) struct Kept(Vec<(Key, Terminals)>);

/// Input never follows a selection. Keep its original handles until the host
/// acknowledges the last chunk, or discard them if that grant goes away.
pub(super) struct Departing {
    key: Key,
    terminals: Terminals,
}

impl Kept {
    fn put(&mut self, key: Key, terminals: Terminals) {
        self.0.retain(|(kept, _)| *kept != key);
        self.0.push((key, terminals));
    }

    fn take(&mut self, key: &Key) -> Option<Terminals> {
        let place = self.0.iter().position(|(kept, _)| kept == key)?;
        Some(self.0.remove(place).1)
    }

    /// Gives back what the ones that just left still hold.
    fn rest(&mut self, client: &mut impl TerminalClient) {
        for (_, terminals) in &mut self.0 {
            terminals.rest(client);
        }
        // One that waits for files gets them, however many came after it.
        let mut surplus = self.0.len().saturating_sub(BEHIND);
        self.0.retain(|(_, terminals)| {
            let goes = surplus > 0 && !terminals.chooses();
            surplus -= usize::from(goes);
            !goes
        });
    }

    /// Nothing of a device that is no longer paired may stay.
    pub fn forget(&mut self, devices: &BTreeSet<String>) {
        self.0.retain(|((device, ..), _)| !devices.contains(device));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn focus_master(&mut self, device: &str, task: &str) {
        for ((kept, _, key), terminals) in &mut self.0 {
            if kept == device && key == task {
                terminals.focus_master();
            }
        }
    }

    #[cfg(test)]
    pub fn keys(&self) -> Vec<&Key> {
        self.0.iter().map(|(key, _)| key).collect()
    }
}

impl super::catalog::Catalog {
    fn still_shared(&self, (device, scope, key): &Key, now: Instant) -> bool {
        self.entries.get(device).is_some_and(|host| {
            host.host.project_task_scope.as_ref() == Some(scope)
                && host.current(now).is_some_and(|report| {
                    report
                        .rows
                        .iter()
                        .any(|row| row.key == *key && row.terminal)
                })
        })
    }
}

impl PairedSessions {
    fn terminal_key(&self) -> Option<Key> {
        let device = self.device.as_ref()?;
        let (key, _) = self.selected.as_ref()?;
        let host = self.catalog.entries.get(device)?;
        let scope = host.host.project_task_scope.as_ref()?;
        let key = (device.clone(), scope.clone(), key.clone());
        self.catalog
            .still_shared(&key, Instant::now())
            .then_some(key)
    }

    pub(super) fn leave_terminal_view(&mut self) {
        if self.reset_terminal {
            return;
        }
        if let Some(key) = self.terminal_key() {
            let terminals = std::mem::take(&mut self.terminals);
            if terminals.needs_drain() {
                self.departing.push(Departing { key, terminals });
            } else {
                self.kept.put(key, terminals);
            }
        }
    }

    pub(super) fn finish_departure(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        ghostty: &Path,
    ) {
        for mut old in std::mem::take(&mut self.departing) {
            if self.catalog.generation != client.generation() {
                continue;
            }
            if self.catalog.still_shared(&old.key, Instant::now()) {
                old.terminals
                    .drain(ctx, client, ghostty, &old.key.0, &old.key.2);
                if old.terminals.needs_drain() {
                    self.departing.push(old);
                    continue;
                }
                old.terminals.rest(client);
                self.kept.put(old.key, old.terminals);
            } else {
                old.terminals.close(client);
            }
            ctx.request_repaint();
        }
    }

    /// Only a device that shares a terminal now can have its screen here.
    pub(super) fn prune_terminals(&mut self, now: Instant) {
        let catalog = &self.catalog;
        self.kept.0.retain(|(key, terminals)| {
            // The host still has to hear that this window let go of it.
            terminals.connected() || catalog.still_shared(key, now)
        });
    }

    pub(super) fn switch_terminal_view(&mut self, client: &mut impl TerminalClient) {
        if !std::mem::take(&mut self.reset_terminal) {
            return;
        }
        self.terminals.close(client);
        self.kept.rest(client);
        let Some(key) = self.terminal_key() else {
            return;
        };
        // Keys can still be on their way there from a moment ago.
        let leaving = self.departing.iter().position(|old| old.key == key);
        let terminals = match leaving {
            Some(place) => Some(self.departing.remove(place).terminals),
            None => self.kept.take(&key),
        };
        self.terminals = terminals.unwrap_or_default();
    }
}
