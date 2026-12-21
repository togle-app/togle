use super::ProjectPage;
use eframe::egui::{self, Color32, FontId, Rect, Stroke, TextureHandle, pos2, vec2};
use togle_native_terminal::theme::palette;

const TAB_HEIGHT: f32 = 54.0;
const ICON_EDGE: f32 = 19.0;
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

pub(super) struct Navigation {
    agents: TextureHandle,
    inbox: TextureHandle,
    meetings: TextureHandle,
    geni: TextureHandle,
}

impl Navigation {
    pub(super) fn new(ctx: &egui::Context) -> Self {
        Self {
            agents: load_icon(
                ctx,
                "phone-agents",
                include_bytes!("../../../../mobile/assets/icons/bot.png"),
            ),
            inbox: load_icon(
                ctx,
                "phone-inbox",
                include_bytes!("../../../../mobile/assets/icons/inbox.png"),
            ),
            meetings: load_icon(
                ctx,
                "phone-meetings",
                include_bytes!("../../../../mobile/assets/icons/calendar.png"),
            ),
            geni: load_icon(
                ctx,
                "phone-geni",
                include_bytes!("../../../../mobile/assets/icons/geniSpark.png"),
            ),
        }
    }

    pub(super) fn show(
        &self,
        ctx: &egui::Context,
        bottom: f32,
        selected: Tab,
        enabled: bool,
        project_allowed: [bool; 3],
        geni_available: bool,
    ) -> Option<Tab> {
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
        egui::TopBottomPanel::bottom("phone-workspace-tabs")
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
                ui.horizontal(|ui| {
                    let mut clicked = None;
                    for &(tab, label) in tabs {
                        let available = match tab {
                            Tab::Agents | Tab::Geni => true,
                            Tab::Project(page) => project_allowed[page as usize],
                        };
                        let current = tab == selected;
                        ui.add_enabled_ui(enabled && available, |ui| {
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
                            self.paint_icon(ui.painter(), tab, icon, color);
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
            .inner
    }

    fn paint_icon(&self, painter: &egui::Painter, tab: Tab, center: egui::Pos2, color: Color32) {
        let texture = match tab {
            Tab::Agents => &self.agents,
            Tab::Geni => &self.geni,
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

fn load_icon(ctx: &egui::Context, name: &str, source: &[u8]) -> TextureHandle {
    let mut png = image::load_from_memory_with_format(source, image::ImageFormat::Png)
        .expect("bundled mobile navigation icon is a PNG")
        .into_rgba8();
    let size = [png.width() as usize, png.height() as usize];
    for pixel in png.pixels_mut() {
        pixel.0[..3].fill(255);
    }
    let icon = egui::ColorImage::from_rgba_unmultiplied(size, png.as_raw());
    ctx.load_texture(name, icon, egui::TextureOptions::LINEAR)
}

#[cfg(target_os = "android")]
pub(super) fn android_bottom_inset(app: &winit::platform::android::activity::AndroidApp) -> f32 {
    fn read_inset(app: &winit::platform::android::activity::AndroidApp) -> anyhow::Result<i32> {
        // AndroidApp owns the VM and the global JNI reference to its Activity.
        let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
        let mut env = vm.attach_current_thread_permanently()?;
        let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
        let inset = env.with_local_frame(8, |env| {
            env.call_method(activity, "navigationInsetBottom", "()I", &[])?
                .i()
        });
        if env.exception_check()? {
            env.exception_clear()?;
        }
        Ok(inset?)
    }
    read_inset(app).unwrap_or_default().max(0) as f32
}
