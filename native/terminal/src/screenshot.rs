#[cfg(any(windows, target_os = "linux"))]
use anyhow::Context;
use anyhow::{Result, ensure};
use eframe::egui;
use image::RgbaImage;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use tempfile::TempPath;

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
        let response = egui::Modal::new(egui::Id::new("screenshot")).show(ctx, |ui| {
            ui.heading("Review screenshot");
            ui.small("Drag to choose a region.");
            let available = ctx.viewport_rect().size() * 0.8;
            let shape = preview.texture.size_vec2();
            let scale = (available.x / shape.x).min(available.y / shape.y).min(1.0);
            let view = ui.add(
                egui::Image::new((preview.texture.id(), shape * scale))
                    .sense(egui::Sense::click_and_drag()),
            );
            let relative = |point| {
                let pos = view.rect.clamp(point);
                let uv = (pos - view.rect.min) / view.rect.size();
                egui::pos2(uv.x, uv.y)
            };
            if view.drag_started() {
                preview.start = ui.input(|input| input.pointer.press_origin()).map(relative);
            }
            if let Some(start) = preview.start
                && let Some(point) = view.interact_pointer_pos()
            {
                preview.crop = Some(egui::Rect::from_two_pos(start, relative(point)));
            }
            if view.drag_stopped() {
                preview.start = None;
            }
            if let Some(crop) = preview.crop {
                let place = |pos: egui::Pos2| view.rect.min + pos.to_vec2() * view.rect.size();
                let crop = egui::Rect::from_two_pos(place(crop.min), place(crop.max));
                ui.painter().rect_stroke(
                    crop,
                    0.0,
                    egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(55, 93, 236)),
                    egui::StrokeKind::Inside,
                );
            }
            ui.horizontal(|ui| {
                if preview.crop.is_some() && ui.button("Reset crop").clicked() {
                    preview.crop = None;
                }
                let attach = ui.button("Attach screenshot").clicked();
                let cancel = ui.button("Cancel").clicked();
                (attach, cancel)
            })
            .inner
        });
        let (attach, cancel) = response.inner;
        if cancel || response.should_close() {
            self.preview = None;
            return Ok(None);
        }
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
            "Could not create the screenshot surface"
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
            "Could not allocate the screenshot surface"
        );
        let previous = SelectObject(memory.0, bitmap.0);
        ensure!(
            !previous.is_null() && previous as isize != -1,
            "Could not select the screenshot surface"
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
