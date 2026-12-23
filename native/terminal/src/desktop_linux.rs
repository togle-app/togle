use anyhow::{Result, ensure};
use ashpd::desktop::{
    global_shortcuts::{GlobalShortcuts, NewShortcut},
    notification::{Notification, NotificationProxy},
};
use async_channel::{Receiver, Sender};
use eframe::egui;
use futures_lite::{StreamExt, future};

const ALERT: &str = "togle-geni-attention";
const REVIEW: &str = "review";
const QUICK: &str = "togle-quick-task";

#[derive(Clone, Copy)]
enum Action {
    Review,
    Quick(u64),
    ShortcutReady(u64),
    ShortcutUnavailable(u64),
}

pub struct DesktopAlerts {
    notify: Sender<usize>,
    events: Receiver<Action>,
    actions: Sender<Action>,
    last_unread: usize,
    shortcut: Option<Sender<()>>,
    shortcut_generation: u64,
    shortcut_ready: bool,
    shortcut_error: bool,
}

impl DesktopAlerts {
    pub fn new(ctx: egui::Context) -> Self {
        let (notify, counts) = async_channel::bounded(1);
        let (actions, events) = async_channel::bounded(8);
        let report = actions.clone();
        let _ = std::thread::Builder::new()
            .name("togle-linux-notifications".into())
            .spawn(move || {
                let _ = pollster::block_on(future::zip(
                    notifications(counts, report.clone(), ctx.clone()),
                    future::race(report.closed(), async {
                        let _ = watch_motion(&ctx).await;
                    }),
                ));
            });
        Self {
            notify,
            events,
            actions,
            last_unread: 0,
            shortcut: None,
            shortcut_generation: 0,
            shortcut_ready: false,
            shortcut_error: false,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, unread: usize) -> (bool, bool) {
        if unread != self.last_unread && self.notify.try_send(unread).is_ok() {
            self.last_unread = unread;
        }
        let mut review = false;
        let mut quick = false;
        while let Ok(action) = self.events.try_recv() {
            match action {
                Action::Review => review = true,
                Action::Quick(id) if id == self.shortcut_generation => quick |= self.shortcut_ready,
                Action::ShortcutReady(id) if id == self.shortcut_generation => {
                    self.shortcut_ready = self.shortcut.is_some();
                }
                Action::ShortcutUnavailable(id)
                    if id == self.shortcut_generation && self.shortcut.is_some() =>
                {
                    self.shortcut = None;
                    self.shortcut_ready = false;
                    self.shortcut_error = true;
                }
                _ => {}
            }
        }
        if review || quick {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        (review, quick)
    }

    pub fn quick_task_settings(&mut self, ui: &mut egui::Ui) {
        if self.shortcut.is_some() {
            let label = if self.shortcut_ready {
                "Disable system quick-task shortcut"
            } else {
                "Cancel shortcut setup"
            };
            if ui.button(label).clicked() {
                self.shortcut = None;
                self.shortcut_ready = false;
            }
        } else if ui.button("Enable system quick-task shortcut").clicked() {
            self.shortcut_generation += 1;
            let id = self.shortcut_generation;
            let (stop, stopped) = async_channel::bounded(1);
            let ctx = ui.ctx().clone();
            let report = self.actions.clone();
            let worker = std::thread::Builder::new()
                .name("togle-linux-shortcuts".into())
                .spawn(move || {
                    pollster::block_on(async {
                        let result = keyboard_shortcut(&report, &ctx, id, &stopped).await;
                        if result.is_err() && !stopped.is_closed() {
                            emit(&report, &ctx, Action::ShortcutUnavailable(id));
                        }
                    });
                });
            self.shortcut_error = worker.is_err();
            if worker.is_ok() {
                self.shortcut = Some(stop);
            }
        }
        if self.shortcut_error {
            ui.weak("The desktop shortcut is unavailable. Ctrl+Shift+F10 works inside Togle.");
        }
    }
}

fn emit(actions: &Sender<Action>, ctx: &egui::Context, action: Action) {
    if actions.try_send(action).is_ok() {
        ctx.request_repaint();
    }
}

// The settings portal is optional on minimal desktops. A missing
// notification service must not cancel motion updates, or vice versa.
async fn watch_motion(ctx: &egui::Context) -> Result<()> {
    use ashpd::desktop::settings::{ReducedMotion, Settings};
    let settings = Settings::new().await?;
    let apply = |motion| {
        togle_native_terminal::theme::set_reduced_motion(
            ctx,
            motion == ReducedMotion::ReducedMotion,
        )
    };
    let changes = settings.receive_reduced_motion_changed().await;
    if let Ok(initial) = settings.reduced_motion().await {
        apply(initial);
    }
    let mut changes = changes?;
    while let Some(motion) = changes.next().await {
        apply(motion);
    }
    Ok(())
}

async fn notifications(
    counts: Receiver<usize>,
    report: Sender<Action>,
    ctx: egui::Context,
) -> Result<()> {
    let proxy = NotificationProxy::new().await?;
    let mut clicks = proxy.receive_action_invoked().await?;
    let display = async {
        let mut last = 0;
        while let Ok(unread) = counts.recv().await {
            if unread > last {
                let body = if unread == 1 {
                    "An agent needs your attention."
                } else {
                    "Agents need your attention."
                };
                proxy
                    .add_notification(
                        ALERT,
                        Notification::new("Ask Geni")
                            .body(body)
                            .default_action(REVIEW),
                    )
                    .await?;
            } else if unread == 0 {
                proxy.remove_notification(ALERT).await?;
            }
            last = unread;
        }
        if last != 0 {
            let _ = proxy.remove_notification(ALERT).await;
        }
        Ok(())
    };
    let receive = async {
        while let Some(action) = clicks.next().await {
            if action.id() == ALERT && action.name() == REVIEW {
                emit(&report, &ctx, Action::Review);
            }
        }
        Ok(())
    };
    future::race(display, receive).await
}

async fn keyboard_shortcut(
    report: &Sender<Action>,
    ctx: &egui::Context,
    id: u64,
    stopped: &Receiver<()>,
) -> Result<()> {
    let shortcuts = GlobalShortcuts::new().await?;
    let session = shortcuts.create_session(Default::default()).await?;
    let path = serde_json::to_value(&session)?;
    let run = async {
        let mut activated = shortcuts.receive_activated().await?;
        let key =
            NewShortcut::new(QUICK, "Open Quick Task in Togle").preferred_trigger("CTRL+SHIFT+F10");
        let bound = shortcuts
            .bind_shortcuts(&session, &[key], None, Default::default())
            .await?;
        ensure!(
            bound
                .response()?
                .shortcuts()
                .iter()
                .any(|row| row.id() == QUICK),
            "Shortcut unavailable"
        );
        emit(report, ctx, Action::ShortcutReady(id));
        while let Some(event) = activated.next().await {
            if event.shortcut_id() == QUICK
                && path.as_str() == Some(event.session_handle().as_str())
            {
                emit(report, ctx, Action::Quick(id));
            }
        }
        anyhow::bail!("Desktop shortcut session closed")
    };
    let result = future::race(run, async {
        let _ = stopped.recv().await;
        Ok(())
    })
    .await;
    let _ = session.close().await;
    result
}
