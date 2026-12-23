use super::{Phone, ProjectPage};
use eframe::egui::{self, Color32, FontId, Rect, Stroke, TextureHandle, pos2, vec2};
use togle_native_terminal::theme::palette;

const TAB_HEIGHT: f32 = 54.0;
const ICON_EDGE: f32 = 19.0;
const GENI_EDGE: f32 = 21.0;
const TABS: [(Tab, &str); 5] = [
    (Tab::Project(ProjectPage::Tasks), "Tasks"),
    (Tab::Agents, "Agents"),
    (Tab::Project(ProjectPage::Inbox), "Inbox"),
    (Tab::Project(ProjectPage::Meetings), "Meetings"),
    (Tab::Geni, "Ask Geni"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Agents,
    Project(ProjectPage),
    Geni,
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
        // A request in flight belongs to this page. The tab opens after it. A
        // conversation, a terminal that opens again or a list that reads its
        // next report has nothing to wait for.
        let reads =
            self.chat_request.is_some() || self.agents.reading() || self.returns_to_terminal();
        let quiet = self.refresh_in_background && reads;
        if self.pending.is_none() || quiet {
            InputMode::Ready
        } else {
            InputMode::Deferred
        }
    }

    /// No page wanted the system's Back. Ask Geni goes back to the agents, and
    /// every other tab leaves the app.
    #[cfg(target_os = "android")]
    pub(super) fn leave_tab(&mut self, ctx: &egui::Context) {
        match &mut self.navigation {
            Some(navigation) if self.geni.open => navigation.queue(Tab::Agents),
            _ => crate::android_back::leave_app(&self.android),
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
        if tab == Tab::Project(ProjectPage::Tasks) {
            super::task_list::select_review(
                ctx,
                self.personal_tasks.as_ref(),
                self.visible_task_link(ctx),
            );
        }
        if self.contact.is_open() {
            self.leave_chat();
        }
        self.services = Default::default();
        if tab != Tab::Project(ProjectPage::Inbox) {
            self.inbox.close();
        }
        if tab != Tab::Project(ProjectPage::Meetings) {
            self.meetings = Default::default();
        }
        if self.terminal_visible {
            self.leave_terminal();
        }
        self.agents.leave();
        if tab != Tab::Geni {
            self.geni.close();
        }
        match tab {
            Tab::Agents => {
                self.project = None;
                self.new_session = false;
            }
            Tab::Project(ProjectPage::Tasks) => self.open_phone_tasks(),
            Tab::Project(page) => self.open_services(page, false),
            Tab::Geni if !self.geni.open => self.geni.open(),
            Tab::Geni => {}
        }
    }
}

impl Tab {
    fn available(self, projects: [bool; 3], geni: bool) -> bool {
        match self {
            Self::Agents => true,
            Self::Project(page) => projects[page as usize],
            Self::Geni => geni,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InputMode {
    Ready,
    Deferred,
    Disabled,
}

use togle_native_terminal::ui::{GeniMark, Icon};

pub(super) struct TabState {
    pub projects: [bool; 3],
    pub geni: bool,
    pub counts: super::badges::Counts,
}

pub(super) struct Navigation {
    agents: TextureHandle,
    inbox: TextureHandle,
    meetings: TextureHandle,
    queued: Option<Tab>,
}

impl Navigation {
    pub(super) fn new(ctx: &egui::Context) -> Self {
        Self {
            agents: Icon::Agents.texture(ctx),
            inbox: Icon::Inbox.texture(ctx),
            meetings: Icon::Calendar.texture(ctx),
            queued: None,
        }
    }

    pub(super) fn clear_pending(&mut self) {
        self.queued = None;
    }

    /// Opens a tab as if someone had tapped it.
    #[cfg(target_os = "android")]
    fn queue(&mut self, tab: Tab) {
        self.queued = Some(tab);
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        bottom: f32,
        selected: Tab,
        input: InputMode,
        state: TabState,
    ) -> Option<Tab> {
        let TabState {
            projects: project_allowed,
            geni: geni_available,
            counts,
        } = state;
        let colors = palette(&ctx.style().visuals);
        let viewport = ctx.viewport_rect();
        ctx.layer_painter(egui::LayerId::background())
            .with_clip_rect(viewport)
            .rect_filled(
                Rect::from_min_max(
                    pos2(viewport.left(), ctx.content_rect().bottom()),
                    viewport.max,
                ),
                0.0,
                colors.surface,
            );
        let height = TAB_HEIGHT + bottom;
        let clicked = egui::TopBottomPanel::bottom("phone-workspace-tabs")
            .frame(egui::Frame::NONE.fill(colors.surface))
            .show_separator_line(false)
            .exact_height(height)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_min_height(height);
                let edge = ui.available_rect_before_wrap();
                ui.painter().hline(
                    edge.x_range(),
                    edge.top() + 0.5,
                    Stroke::new(1.0_f32, colors.line),
                );
                let tabs = if geni_available {
                    &TABS[..]
                } else {
                    &TABS[..TABS.len() - 1]
                };
                let width = (edge.width() / tabs.len() as f32).max(48.0);
                // A tapped tab answers at once, also when it opens later.
                let selected = self.queued.unwrap_or(selected);
                ui.horizontal(|ui| {
                    let mut clicked = None;
                    for &(tab, label) in tabs {
                        let available = tab.available(project_allowed, geni_available);
                        let current = tab == selected;
                        ui.add_enabled_ui(input != InputMode::Disabled && available, |ui| {
                            let (rect, response) = ui
                                .allocate_exact_size(vec2(width, TAB_HEIGHT), egui::Sense::click());
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    ui.is_enabled(),
                                    current,
                                    label,
                                )
                            });
                            if response.clicked() {
                                clicked = Some(tab);
                            }
                            let icon = pos2(rect.center().x, rect.top() + 17.0);
                            if current || response.hovered() || response.has_focus() {
                                let pill = Rect::from_center_size(icon, vec2(46.0, 26.0));
                                let fill = if current {
                                    colors.accent_soft
                                } else {
                                    colors.raised
                                };
                                ui.painter().rect_filled(pill, 13.0, fill);
                            }
                            let color = if current {
                                colors.accent
                            } else if available {
                                colors.muted
                            } else {
                                colors.muted.gamma_multiply(0.55)
                            };
                            if tab == Tab::Geni {
                                GeniMark::Online { turning: current }.paint(ui, icon, GENI_EDGE);
                            } else {
                                self.paint_icon(ui.painter(), tab, icon, color);
                            }
                            if available {
                                counts.paint(ui, tab, response.id, icon);
                            }
                            ui.painter().text(
                                pos2(rect.center().x, rect.top() + 39.0),
                                egui::Align2::CENTER_CENTER,
                                label,
                                FontId::proportional(11.0),
                                color,
                            );
                        });
                    }
                    clicked
                })
                .inner
            })
            .inner;
        self.resolve_tab(input, clicked, project_allowed, geni_available)
    }

    fn resolve_tab(
        &mut self,
        input: InputMode,
        clicked: Option<Tab>,
        projects: [bool; 3],
        geni: bool,
    ) -> Option<Tab> {
        match input {
            InputMode::Ready => clicked
                .or(self.queued.take())
                .filter(|tab| tab.available(projects, geni)),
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

    fn paint_icon(&self, painter: &egui::Painter, tab: Tab, center: egui::Pos2, color: Color32) {
        let texture = match tab {
            Tab::Agents => &self.agents,
            Tab::Geni => return,
            Tab::Project(ProjectPage::Inbox) => &self.inbox,
            Tab::Project(ProjectPage::Meetings) => &self.meetings,
            Tab::Project(ProjectPage::Tasks) => {
                let stroke = Stroke::new(1.6_f32, color);
                painter.add(egui::Shape::line(
                    vec![
                        center + vec2(-9.0, -4.0),
                        center + vec2(-6.7, -1.7),
                        center + vec2(-2.7, -6.0),
                    ],
                    stroke,
                ));
                painter.circle_stroke(center + vec2(-6.0, 4.5), 2.4, stroke);
                for y in [-4.0, 4.5] {
                    painter.line_segment([center + vec2(0.0, y), center + vec2(9.0, y)], stroke);
                }
                return;
            }
        };
        painter.image(
            texture.id(),
            Rect::from_center_size(center, vec2(ICON_EDGE, ICON_EDGE)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            color,
        );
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
    use super::{InputMode, Navigation, ProjectPage, Tab};
    use eframe::egui;

    #[test]
    fn a_project_refresh_dispatches_only_the_last_tap() {
        let mut navigation = Navigation::new(&egui::Context::default());
        let projects = [true; 3];
        let inbox = Tab::Project(ProjectPage::Inbox);
        assert!(
            navigation
                .resolve_tab(InputMode::Deferred, Some(Tab::Agents), projects, true)
                .is_none()
        );
        assert!(
            navigation
                .resolve_tab(InputMode::Deferred, Some(inbox), projects, true)
                .is_none()
        );
        assert!(
            navigation
                .resolve_tab(InputMode::Deferred, None, projects, true)
                .is_none()
        );
        assert!(navigation.resolve_tab(InputMode::Ready, None, projects, true) == Some(inbox));
        assert!(
            navigation
                .resolve_tab(InputMode::Ready, None, projects, true)
                .is_none()
        );
    }

    #[test]
    fn a_deferred_tap_requires_current_access_and_an_eligible_view() {
        let mut navigation = Navigation::new(&egui::Context::default());
        let projects = [true; 3];
        let _ = navigation.resolve_tab(
            InputMode::Deferred,
            Some(Tab::Project(ProjectPage::Meetings)),
            projects,
            true,
        );
        assert!(
            navigation
                .resolve_tab(InputMode::Ready, None, [true, true, false], true)
                .is_none()
        );

        let _ = navigation.resolve_tab(InputMode::Deferred, Some(Tab::Geni), projects, true);
        assert!(
            navigation
                .resolve_tab(InputMode::Ready, None, projects, false)
                .is_none()
        );

        let _ = navigation.resolve_tab(InputMode::Deferred, Some(Tab::Agents), projects, true);
        assert!(
            navigation
                .resolve_tab(InputMode::Disabled, Some(Tab::Agents), projects, true)
                .is_none()
        );
        assert!(
            navigation
                .resolve_tab(InputMode::Ready, None, projects, true)
                .is_none()
        );
    }
}
