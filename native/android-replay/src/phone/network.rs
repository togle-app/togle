//! Whether the phone itself has a network. Android says so after the start
//! and after each change.
use super::{Phone, ProjectPage};
use eframe::egui::{Context, Ui};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::welcome::{Choice, Welcome, welcome},
    ui::Symbol,
    view,
};

/// A change from one network to another takes a moment.
const PATIENCE: Duration = Duration::from_secs(2);

static LOST: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_networkChanged(
    _: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    online: jni::sys::jboolean,
) {
    set(online != 0);
}

pub(super) fn set(online: bool) {
    if LOST.swap(!online, Ordering::AcqRel) == online {
        crate::android_appearance::wake();
    }
}

#[derive(Default)]
pub(super) struct Network {
    lost: Option<Instant>,
    /// Someone opened the tasks that only this phone has. They need no
    /// network.
    own_tasks: bool,
}

enum State {
    Online,
    /// It was offline until now.
    Back,
    /// For so long that the page says it.
    Offline,
}

impl Network {
    fn state(&mut self, lost: bool, now: Instant) -> (State, Option<Duration>) {
        if !lost {
            let before = self.lost.take();
            self.own_tasks = false;
            let back = before.is_some_and(|since| now.duration_since(since) >= PATIENCE);
            return (if back { State::Back } else { State::Online }, None);
        }
        let since = *self.lost.get_or_insert(now);
        let left = PATIENCE.saturating_sub(now.duration_since(since));
        if left.is_zero() {
            (State::Offline, None)
        } else {
            (State::Online, Some(left))
        }
    }
}

#[derive(Clone, Copy)]
enum Press {
    Reconnect,
    Tasks,
}

impl Phone {
    /// Whether the page for a phone without a network covers the others.
    pub(super) fn is_offline(&mut self, ctx: &Context) -> bool {
        let (state, again) = self
            .network
            .state(LOST.load(Ordering::Acquire), Instant::now());
        if let Some(again) = again {
            ctx.request_repaint_after(again);
        }
        match state {
            State::Online => false,
            State::Back => {
                // Everything asks its computer again, as after a return to
                // the app.
                self.foreground_generation = self.foreground_generation.wrapping_sub(2);
                self.error = None;
                ctx.request_repaint();
                false
            }
            State::Offline => {
                let tasks = self.project == Some(ProjectPage::Tasks)
                    && !self.geni.open
                    && !self.terminal_visible;
                self.network.own_tasks &= tasks;
                !self.network.own_tasks && self.account.is_some()
            }
        }
    }

    pub(super) fn show_offline(&mut self, ui: &mut Ui) {
        let p = view::colors(ui);
        let room = ui.available_rect_before_wrap();
        let mut links = Vec::new();
        if self.personal_tasks.is_some() {
            links.push(Choice::new("Tasks on this phone", Press::Tasks));
        }
        let page = Welcome {
            mark: Symbol::Offline,
            title: "Phone offline".into(),
            words: "Reconnect to see updates or control a session. Your computers keep running."
                .into(),
            problem: None,
            fields: Vec::new(),
            buttons: vec![Choice::new("Reconnect phone", Press::Reconnect)],
            links,
            note: None,
        };
        let seen = view::show(ui, room, welcome(p, page, room.size()));
        for press in seen.actions {
            match press {
                Press::Reconnect => {
                    if let Err(error) = open_settings(&self.android) {
                        log::warn!("The network settings did not open: {error:#}");
                    }
                }
                Press::Tasks => {
                    if self.terminal_visible {
                        self.leave_terminal();
                    }
                    self.geni.close();
                    self.open_page(ProjectPage::Tasks);
                    self.network.own_tasks = true;
                }
            }
            ui.ctx().request_repaint();
        }
    }
}

/// Android lets nobody but the person turn a network on.
fn open_settings(app: &winit::platform::android::activity::AndroidApp) -> anyhow::Result<()> {
    crate::activity::call(app, |env, activity| {
        env.call_method(activity, "openNetwork", "()V", &[])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_without_a_network_changes_nothing() {
        let mut network = Network::default();
        let start = Instant::now();
        assert!(matches!(
            network.state(true, start),
            (State::Online, Some(_))
        ));
        let soon = start + PATIENCE / 2;
        assert!(matches!(network.state(false, soon), (State::Online, None)));
        // The next loss starts its own wait.
        assert!(matches!(network.state(true, soon), (State::Online, _)));
        let later = soon + PATIENCE;
        assert!(matches!(network.state(true, later), (State::Offline, _)));
        network.own_tasks = true;
        assert!(matches!(network.state(false, later), (State::Back, None)));
        assert!(!network.own_tasks);
        assert!(matches!(network.state(false, later), (State::Online, None)));
    }
}
