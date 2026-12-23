//! Different agents can have the same name, project and provider.
//! Retain only the layout geometry, scoped to a pairing and a session key.
use super::{
    Client, PairedSessions,
    terminal::{PaneLayout, TerminalClient, Terminals},
};
use eframe::egui;
use std::{collections::BTreeMap, path::Path, time::Instant};

type Key = (String, String, String);
pub(super) type Layouts = BTreeMap<Key, PaneLayout>;

/// Input never follows a selection. Keep its original handles until the host
/// acknowledges the last chunk, or discard them if that grant goes away.
pub(super) struct Departing {
    key: Key,
    terminals: Terminals,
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
    pub(crate) fn open_task_agent(
        &mut self,
        client: &mut Client,
        selection: super::PairedSelection,
    ) {
        let super::PairedSelection::Open(device, task) = selection else {
            return;
        };
        self.choose(
            client,
            super::PairedSelection::Open(device.clone(), task.clone()),
        );
        if !self.matches_selection(&device, &task) || !self.show_terminal {
            return;
        }
        let Some(key) = self.layout_key() else { return };
        if self.reset_terminal {
            if let Some(layout) = self.layouts.get_mut(&key) {
                layout.focus_master();
            }
        } else {
            self.terminals.focus_master();
        }
    }

    fn layout_key(&self) -> Option<Key> {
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
        if let Some(key) = self.layout_key() {
            match self.terminals.layout_view() {
                Some(view) => {
                    self.layouts.insert(key.clone(), view);
                }
                None => {
                    self.layouts.remove(&key);
                }
            }
            if self.terminals.needs_drain() && self.departing.is_none() {
                self.departing = Some(Departing {
                    key,
                    terminals: std::mem::take(&mut self.terminals),
                });
            }
        }
    }

    pub(super) fn finish_departure(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        ghostty: &Path,
    ) {
        let Some(mut old) = self.departing.take() else {
            return;
        };
        if self.catalog.generation != client.generation() {
            return;
        }
        if self.catalog.still_shared(&old.key, Instant::now()) {
            old.terminals
                .drain(ctx, client, ghostty, &old.key.0, &old.key.2);
            if old.terminals.needs_drain() {
                self.departing = Some(old);
                return;
            }
        }
        old.terminals.close(client);
        ctx.request_repaint();
    }

    pub(super) fn prune_layouts(&mut self, now: Instant) {
        self.layouts
            .retain(|key, _| self.catalog.still_shared(key, now));
    }

    pub(super) fn switch_terminal_view(&mut self, client: &mut Client) {
        if !std::mem::take(&mut self.reset_terminal) {
            return;
        }
        self.terminals.close(client);
        let layout = self.layout_key().and_then(|key| self.layouts.remove(&key));
        self.terminals.restore_layout(layout);
    }
}
