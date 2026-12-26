#[cfg(any(windows, target_os = "linux"))]
use anyhow::Context;
use anyhow::{Result, ensure};
use eframe::egui;
use image::RgbaImage;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tempfile::TempPath;
use togle_native_terminal::{
    theme::palette,
    view::{self, *},
};

#[derive(Default)]
pub struct Screenshot {
    pending: Option<Receiver<Result<RgbaImage>>>,
    preview: Option<Preview>,
}

struct Preview {
    image: RgbaImage,
    texture: egui::TextureHandle,
    start: Option<egui::Pos2>,
    crop: Option<egui::Rect>,
}

enum Press {
    Reset,
    Cancel,
    Attach,
}

impl Preview {
    /// The picture, and the region that someone drags over it.
    fn choose(&mut self, ui: &mut egui::Ui) {
        let id = ui.id().with("region");
        let view = ui.interact(ui.max_rect(), id, egui::Sense::click_and_drag());
        let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        let painter = ui.painter();
        painter.image(self.texture.id(), view.rect, whole, egui::Color32::WHITE);
        let relative = |point| {
            let pos = view.rect.clamp(point);
            let uv = (pos - view.rect.min) / view.rect.size();
            egui::pos2(uv.x, uv.y)
        };
        if view.drag_started() {
            self.start = ui.input(|input| input.pointer.press_origin()).map(relative);
        }
        if let Some(start) = self.start
            && let Some(point) = view.interact_pointer_pos()
        {
            self.crop = Some(egui::Rect::from_two_pos(start, relative(point)));
        }
        if view.drag_stopped() {
            self.start = None;
        }
        if let Some(crop) = self.crop {
            let place = |pos: egui::Pos2| view.rect.min + pos.to_vec2() * view.rect.size();
            let crop = egui::Rect::from_two_pos(place(crop.min), place(crop.max));
            let edge = egui::Stroke::new(2_f32, palette(ui.visuals()).accent);
            let inside = egui::StrokeKind::Inside;
            ui.painter().rect_stroke(crop, 0., edge, inside);
        }
    }
}

impl Screenshot {
    pub fn has_unfinished_input(&self) -> bool {
        self.pending.is_some() || self.preview.is_some()
    }

    pub fn start(&mut self) -> Result<()> {
        if self.pending.is_some() || self.preview.is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-screenshot".into())
            .spawn(move || {
                let _ = tx.send(capture());
            })?;
        self.pending = Some(rx);
        Ok(())
    }

    pub fn preview(&mut self, ctx: &egui::Context) -> Result<Option<TempPath>> {
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(capture) => {
                    self.pending = None;
                    let image = capture?;
                    let max = ctx.input(|input| input.max_texture_side).min(2048) as u32;
                    let sample = if image.width().max(image.height()) > max {
                        image::DynamicImage::ImageRgba8(image.clone())
                            .thumbnail(max, max)
                            .into_rgba8()
                    } else {
                        image.clone()
                    };
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(
                        [sample.width() as usize, sample.height() as usize],
                        sample.as_raw(),
                    );
                    let texture =
                        ctx.load_texture("Screen capture", pixels, egui::TextureOptions::LINEAR);
                    self.preview = Some(Preview {
                        image,
                        texture,
                        start: None,
                        crop: None,
                    });
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(150))
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    anyhow::bail!("The screenshot did not finish");
                }
            }
        }
        let Some(preview) = &mut self.preview else {
            return Ok(None);
        };
        let screen = ctx.content_rect().size();
        let shape = preview.texture.size_vec2();
        let room = egui::vec2(screen.x * 0.8, screen.y * 0.8 - 130.);
        let scale = (room.x / shape.x).min(room.y / shape.y).min(1.);
        let size = shape * scale.max(0.01);
        let p = palette(&ctx.style().visuals);
        let cropped = preview.crop.is_some();
        let picture = &mut *preview;
        let body = block().kids([
            small(p, "Drag to choose a region."),
            widget(move |ui| picture.choose(ui))
                .w(size.x)
                .h(size.y)
                .mt(12.)
                .centered(),
        ]);
        let mut footer = Vec::new();
        if cropped {
            footer.push(btn(p, Look::Text, "Reset region").on(Press::Reset));
            footer.push(space());
        }
        footer.push(btn(p, Look::Plain, "Cancel").on(Press::Cancel));
        footer.push(btn(p, Look::Primary, "Attach screenshot").on(Press::Attach));
        let dialog = Dialog {
            title: "Review screenshot".to_owned(),
            width: (size.x + 50.).max(478.),
            body,
            footer,
            close: Press::Cancel,
        };
        let id = egui::Id::new("screenshot");
        let seen = view::dialog(ctx, id, view::narrow(ctx), dialog);
        let attach = match seen.actions.first() {
            Some(Press::Reset) => {
                preview.crop = None;
                ctx.request_repaint();
                false
            }
            Some(Press::Cancel) => {
                self.preview = None;
                false
            }
            Some(Press::Attach) => true,
            None => false,
        };
        if !attach {
            return Ok(None);
        }
        let preview = self.preview.take().expect("preview is present");
        let file = tempfile::Builder::new()
            .prefix("Screen capture ")
            .suffix(".png")
            .tempfile()?;
        let image = match preview.crop {
            Some(crop) => {
                let (width, height) = preview.image.dimensions();
                let x = (crop.min.x * width as f32).floor() as u32;
                let y = (crop.min.y * height as f32).floor() as u32;
                let right = ((crop.max.x * width as f32).ceil() as u32).min(width);
                let bottom = ((crop.max.y * height as f32).ceil() as u32).min(height);
                ensure!(right > x && bottom > y, "Select a region of the screenshot");
                image::imageops::crop_imm(&preview.image, x, y, right - x, bottom - y).to_image()
            }
            None => preview.image,
        };
        image.save(file.path())?;
        Ok(Some(file.into_temp_path()))
    }
}

#[cfg(not(windows))]
fn read_png(path: &std::path::Path) -> Result<RgbaImage> {
    let mut reader = image::ImageReader::with_format(
        std::io::BufReader::new(std::fs::File::open(path)?),
        image::ImageFormat::Png,
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10_240);
    limits.max_image_height = Some(10_240);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.into_rgba8())
}

#[cfg(target_os = "macos")]
fn capture() -> Result<RgbaImage> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("capture.png");
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(&path)
        .status()?;
    ensure!(status.success() && path.is_file(), "No screenshot selected");
    read_png(&path)
}

#[cfg(target_os = "linux")]
fn capture() -> Result<RgbaImage> {
    let screenshot = pollster::block_on(async {
        ashpd::desktop::screenshot::Screenshot::request()
            .interactive(true)
            .modal(true)
            .send()
            .await?
            .response()
    })?;
    let uri = url::Url::parse(screenshot.uri().as_str())?;
    let path = uri
        .to_file_path()
        .ok()
        .context("The screenshot portal did not return a local image")?;
    read_png(&path)
}

#[cfg(windows)]
fn capture() -> Result<RgbaImage> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::POINT, Graphics::Gdi::*, UI::WindowsAndMessaging::GetCursorPos,
    };
    struct Desktop(HDC);
    impl Drop for Desktop {
        fn drop(&mut self) {
            unsafe {
                ReleaseDC(null_mut(), self.0);
            }
        }
    }
    struct Memory(HDC);
    impl Drop for Memory {
        fn drop(&mut self) {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
    // The DIB lives until all pixels have been copied. Restore the selected
    // object before returning so neither device context retains the bitmap.
    unsafe {
        let mut pointer = POINT::default();
        ensure!(
            GetCursorPos(&mut pointer) != 0,
            "Could not find the current monitor"
        );
        let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        ensure!(
            GetMonitorInfoW(monitor, &mut info) != 0,
            "Could not read the current monitor"
        );
        let bounds = info.rcMonitor;
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let count = i64::from(width) * i64::from(height);
        ensure!(
            width > 0 && height > 0 && count <= 40_000_000,
            "Unsupported monitor size"
        );
        let desktop = Desktop(GetDC(null_mut()));
        ensure!(!desktop.0.is_null(), "Could not access the desktop");
        let memory = Memory(CreateCompatibleDC(desktop.0));
        ensure!(
            !memory.0.is_null(),
            "Could not take the screenshot. Try again."
        );
        let format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = null_mut();
        let bitmap = Bitmap(CreateDIBSection(
            desktop.0,
            &format,
            DIB_RGB_COLORS,
            &mut pixels,
            null_mut(),
            0,
        ));
        ensure!(
            !bitmap.0.is_null() && !pixels.is_null(),
            "Could not take the screenshot. Try again."
        );
        let previous = SelectObject(memory.0, bitmap.0);
        ensure!(
            !previous.is_null() && previous as isize != -1,
            "Could not take the screenshot. Try again."
        );
        let copied = BitBlt(
            memory.0,
            0,
            0,
            width,
            height,
            desktop.0,
            bounds.left,
            bounds.top,
            SRCCOPY | CAPTUREBLT,
        );
        let flushed = GdiFlush();
        SelectObject(memory.0, previous);
        ensure!(
            copied != 0 && flushed != 0,
            "The system could not capture the screen"
        );
        let bytes = std::slice::from_raw_parts(pixels.cast::<u8>(), count as usize * 4);
        let mut rgba = Vec::with_capacity(bytes.len());
        for px in bytes.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
        RgbaImage::from_raw(width as u32, height as u32, rgba)
            .context("The screenshot dimensions changed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{
        Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect,
        accesskit::{Node, NodeId},
        pos2, vec2,
    };

    struct Desk {
        ctx: Context,
        shot: Screenshot,
        nodes: Vec<(NodeId, Node)>,
        sent: Option<TempPath>,
    }

    impl Desk {
        /// A picture of 400 by 200 points waits for someone's review.
        fn new() -> Self {
            let (tx, rx) = mpsc::sync_channel(1);
            tx.send(Ok(RgbaImage::new(400, 200))).unwrap();
            let ctx = Context::default();
            togle_native_terminal::theme::apply(&ctx);
            ctx.enable_accesskit();
            let mut desk = Self {
                ctx,
                shot: Screenshot {
                    pending: Some(rx),
                    preview: None,
                },
                nodes: Vec::new(),
                sent: None,
            };
            for _ in 0..4 {
                desk.frame(Vec::new());
            }
            desk
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                events,
                ..Default::default()
            };
            let (shot, sent) = (&mut self.shot, &mut self.sent);
            let output = self.ctx.run(input, |ctx| {
                if let Some(file) = shot.preview(ctx).unwrap() {
                    *sent = Some(file);
                }
            });
            let update = output.platform_output.accesskit_update;
            self.nodes = update.expect("the names of the controls").nodes;
        }

        fn has(&self, name: &str) -> bool {
            self.nodes
                .iter()
                .any(|(_, node)| node.label() == Some(name))
        }

        fn middle(&self, name: &str) -> Pos2 {
            let mut nodes = self.nodes.iter();
            // A text says its words as its value, a control as its label.
            let node = nodes.find(|(_, node)| node.label().or(node.value()) == Some(name));
            let place = node.and_then(|(_, node)| node.bounds()).expect("a place");
            pos2(
                ((place.x0 + place.x1) / 2.) as f32,
                ((place.y0 + place.y1) / 2.) as f32,
            )
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)]);
            self.frame(Vec::new());
        }

        fn click(&mut self, name: &str) {
            let at = self.middle(name);
            self.drag(at, at);
        }
    }

    #[test]
    fn a_picture_goes_out_only_after_a_review() {
        let mut desk = Desk::new();
        assert!(desk.has("Review screenshot") && !desk.has("Reset region"));
        assert!(desk.sent.is_none() && desk.shot.has_unfinished_input());
        desk.click("Attach screenshot");
        let file = desk.sent.take().expect("the picture");
        assert_eq!(image::image_dimensions(&file).unwrap(), (400, 200));
        assert!(!desk.shot.has_unfinished_input());

        let mut desk = Desk::new();
        desk.click("Cancel");
        assert!(desk.sent.is_none() && !desk.shot.has_unfinished_input());
    }

    #[test]
    fn a_dragged_region_is_all_that_goes_out() {
        let mut desk = Desk::new();
        // The picture is in the middle of the dialog, below its hint.
        let hint = desk.middle("Drag to choose a region.");
        let start = pos2(600. - 100., hint.y + 60.);
        desk.drag(start, start + vec2(120., 80.));
        assert!(desk.has("Reset region"), "a region is chosen");
        desk.click("Attach screenshot");
        let file = desk.sent.take().expect("the region");
        let (width, height) = image::image_dimensions(&file).unwrap();
        assert!(width.abs_diff(120) <= 2 && height.abs_diff(80) <= 2);

        let mut desk = Desk::new();
        desk.drag(start, start + vec2(120., 80.));
        desk.click("Reset region");
        assert!(!desk.has("Reset region"));
        desk.click("Attach screenshot");
        let file = desk.sent.take().expect("the whole picture");
        assert_eq!(image::image_dimensions(&file).unwrap(), (400, 200));
    }
}
