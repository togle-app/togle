//! The strip at the bottom of the phone and the ways from page to page.
use super::{Phone, ProjectPage};
use eframe::egui::{self, Rect, vec2};
use togle_native_terminal::{
    pages::frame::{self, FrameAction, Person, Side, strip, strip_height},
    theme::palette,
    view::{self, face_of, initials},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Agents,
    Project(ProjectPage),
    Geni,
}

impl ProjectPage {
    /// Its place in the strip.
    fn place(self) -> Option<frame::Tab> {
        Some(match self {
            Self::Today => frame::Tab::Today,
            Self::Tasks => frame::Tab::Tasks,
            Self::Inbox => frame::Tab::Inbox,
            Self::Meetings => frame::Tab::Calendar,
            Self::Devices => return None,
        })
    }

    fn at(place: frame::Tab) -> Option<Self> {
        let pages = [Self::Today, Self::Tasks, Self::Inbox, Self::Meetings];
        pages.into_iter().find(|page| page.place() == Some(place))
    }
}

impl Phone {
    pub(super) fn tab_input(&self, ctx: &egui::Context) -> InputMode {
        let opens = self.open_after_chat.is_some() && !self.terminal_visible;
        if opens || self.picture_upload.is_some() || self.picker.is_some() {
            return InputMode::Disabled;
        }
        // The tab strip is drawn before the terminal and composer. Let a
        // simultaneous keystroke reach the original session before leaving.
        let typing = (self.terminal_visible || self.chat.is_some())
            && ctx.input(|input| {
                input.raw.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::Paste(_)
                            | egui::Event::Text(_)
                            | egui::Event::Ime(egui::ImeEvent::Commit(_))
                    )
                })
            });
        if typing
            || (self.terminal_visible && self.terminal.as_ref().is_some_and(|t| !t.can_leave()))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return InputMode::Deferred;
        }
        // What someone pressed on this page still runs, and the next page
        // waits for it. A report that the phone reads by itself belongs to no
        // page, so nothing waits for that.
        if self.pending.is_none() || self.refresh_in_background {
            InputMode::Ready
        } else {
            InputMode::Deferred
        }
    }

    /// Shows the strip above `inset`, the phone's own bar, and says where
    /// someone wants to go.
    pub(super) fn show_strip(&mut self, ctx: &egui::Context, inset: f32) -> Option<Tab> {
        let p = palette(&ctx.style().visuals);
        let window = ctx.content_rect().size();
        let queued = self.navigation.queued;
        let here = match self.project {
            Some(ProjectPage::Tasks) if !self.terminal_visible => Some(ProjectPage::Tasks),
            page if !self.shows_session(ctx) => page,
            _ => None,
        };
        // A tapped place answers at once, also when its page opens later.
        let chosen = match queued {
            Some(Tab::Project(page)) => page.place(),
            Some(Tab::Agents | Tab::Geni) => None,
            None => here
                .filter(|_| !self.geni.open)
                .and_then(ProjectPage::place),
        };
        let name = self.account.as_deref().unwrap_or_default();
        let side = Side {
            chosen,
            today: self.today.count(),
            inbox: 0,
            calendar: None,
            recording: false,
            person: Person {
                name: name.to_owned(),
                letters: initials(name),
                tone: face_of(name),
            },
        };
        let height = strip_height(window.y);
        // The strip has 8 px of its own below its places.
        let below = (inset - 8.).max(0.);
        let under = Rect::from_min_max(
            egui::pos2(ctx.viewport_rect().left(), ctx.content_rect().bottom()),
            ctx.viewport_rect().max,
        );
        ctx.layer_painter(egui::LayerId::background())
            .with_clip_rect(ctx.viewport_rect())
            .rect_filled(under, 0., p.rail);
        let seen = egui::TopBottomPanel::bottom("phone-strip")
            .frame(egui::Frame::NONE.fill(p.rail))
            .show_separator_line(false)
            .exact_height(height + below)
            .show(ctx, |ui| {
                let room =
                    Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), height));
                view::show(ui, room, strip(p, &side, window))
            })
            .inner;
        let mut places = seen.actions.into_iter().filter_map(|action| match action {
            FrameAction::Go(place) => ProjectPage::at(place),
            _ => None,
        });
        places.next_back().map(Tab::Project)
    }

    /// No page wanted the system's Back. Ask Geni goes back to what it covers,
    /// every page goes back to Today, and Today leaves the app.
    #[cfg(target_os = "android")]
    pub(super) fn leave_tab(&mut self, ctx: &egui::Context) {
        let below = self.project.map_or(Tab::Agents, Tab::Project);
        if self.geni.open && self.accounts.back() {
        } else if self.geni.open {
            self.navigation.queue(below);
        } else if self.project == Some(ProjectPage::Today) || self.active.is_none() {
            crate::android_back::leave_app(&self.android);
        } else {
            self.navigation.queue(Tab::Project(ProjectPage::Today));
        }
        ctx.request_repaint();
    }

    /// Tab presses and explicit Ask Geni shortcuts share the same transitions.
    pub(super) fn select_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        // Whoever closes Geni finds the page below as it was.
        let below = self.geni.open && self.project.map(Tab::Project) == Some(tab);
        if tab == Tab::Project(ProjectPage::Tasks) && !below {
            super::task_list::select_review(
                ctx,
                self.personal_tasks.as_ref(),
                self.visible_task_link(ctx),
            );
        }
        // Ask Geni only covers the page, and whoever closes it is there again.
        let covered = self.geni.open && self.project.map_or(Tab::Agents, Tab::Project) == tab;
        if tab != Tab::Geni && !covered {
            self.team.leave_task();
        }
        if self.contact.is_open() {
            self.leave_chat();
        }
        if !matches!(tab, Tab::Geni | Tab::Project(ProjectPage::Inbox)) {
            self.inbox.close();
        }
        if !matches!(tab, Tab::Geni | Tab::Project(ProjectPage::Meetings)) {
            self.meetings.leave();
        }
        if self.terminal_visible {
            self.leave_terminal();
        }
        self.agents.leave();
        if tab != Tab::Geni {
            self.geni.close();
            self.team.close_library();
        }
        match tab {
            Tab::Agents => {
                self.project = None;
                self.new_session = None;
            }
            Tab::Project(page) => self.open_page(page),
            Tab::Geni if !self.geni.open => self.geni.open(),
            Tab::Geni => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InputMode {
    Ready,
    Deferred,
    Disabled,
}

/// The place that someone tapped while the page could not leave yet.
#[derive(Default)]
pub(super) struct Navigation {
    queued: Option<Tab>,
}

impl Navigation {
    pub(super) fn clear_pending(&mut self) {
        self.queued = None;
    }

    /// Opens a place as if someone had tapped it.
    #[cfg(target_os = "android")]
    fn queue(&mut self, tab: Tab) {
        self.queued = Some(tab);
    }

    /// Where to go now. Only the last tap counts.
    pub(super) fn resolve(&mut self, input: InputMode, clicked: Option<Tab>) -> Option<Tab> {
        match input {
            InputMode::Ready => clicked.or(self.queued.take()),
            InputMode::Deferred => {
                self.queued = clicked.or(self.queued);
                None
            }
            InputMode::Disabled => {
                self.clear_pending();
                None
            }
        }
    }
}

#[cfg(target_os = "android")]
pub(super) fn android_bottom_inset(app: &winit::platform::android::activity::AndroidApp) -> f32 {
    let inset = crate::activity::call(app, |env, activity| {
        env.call_method(activity, "navigationInsetBottom", "()I", &[])?
            .i()
    });
    inset.unwrap_or_default().max(0) as f32
}

#[cfg(target_os = "android")]
pub(super) fn android_keyboard_open(app: &winit::platform::android::activity::AndroidApp) -> bool {
    let open = crate::activity::call(app, |env, activity| {
        env.call_method(activity, "keyboardOpen", "()Z", &[])?.z()
    });
    open.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INBOX: Tab = Tab::Project(ProjectPage::Inbox);

    #[test]
    fn a_request_that_someone_made_dispatches_only_the_last_tap() {
        let mut navigation = Navigation::default();
        for tap in [Some(Tab::Agents), Some(INBOX), None] {
            assert!(navigation.resolve(InputMode::Deferred, tap).is_none());
        }
        assert_eq!(navigation.resolve(InputMode::Ready, None), Some(INBOX));
        assert!(navigation.resolve(InputMode::Ready, None).is_none());
    }

    #[test]
    fn a_page_that_cannot_leave_forgets_the_taps() {
        let mut navigation = Navigation::default();
        let _ = navigation.resolve(InputMode::Deferred, Some(INBOX));
        assert!(
            navigation
                .resolve(InputMode::Disabled, Some(Tab::Agents))
                .is_none()
        );
        assert!(navigation.resolve(InputMode::Ready, None).is_none());
    }

    #[test]
    fn every_place_in_the_strip_opens_its_page() {
        for place in frame::Tab::listed(true) {
            let page = ProjectPage::at(place).unwrap();
            assert!(page.place() == Some(place), "{page:?}");
        }
        assert!(ProjectPage::Devices.place().is_none());
        assert!(ProjectPage::at(frame::Tab::Sessions).is_none());
    }
}
