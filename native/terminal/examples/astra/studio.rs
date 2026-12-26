//! Renders with the same painter as the app, but into a picture.
use eframe::egui::{self, Color32, Context, Theme, pos2, vec2};
use eframe::egui_wgpu;
use std::future::Future;
use std::path::Path;
use std::task::{Context as Task, Poll, Waker};
use togle_native_terminal::{theme, view};

fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut task = Task::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut task) {
            return value;
        }
        std::thread::yield_now();
    }
}

#[allow(dead_code)]
pub struct Shot {
    pub name: &'static str,
    pub size: [f32; 2],
    pub scale: f32,
    pub phone: bool,
}

pub struct Studio {
    device: wgpu::Device,
    queue: wgpu::Queue,
    folder: std::path::PathBuf,
    only: Vec<String>,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Studio {
    /// Reads the folder for the pictures and the names of the wanted ones.
    #[allow(dead_code)]
    pub fn from_args() -> Self {
        let mut args = std::env::args().skip(1);
        let folder = args.next().expect("pass an output folder");
        Self::new(Path::new(&folder), args.collect())
    }

    pub fn new(folder: &Path, only: Vec<String>) -> Self {
        let instance = wgpu::Instance::new(&Default::default());
        let adapter = instance.request_adapter(&Default::default());
        let adapter = wait(adapter).expect("a graphics adapter");
        let (device, queue) = wait(adapter.request_device(&Default::default())).expect("a device");
        Self {
            device,
            queue,
            folder: folder.to_owned(),
            only,
        }
    }

    #[allow(dead_code)]
    pub fn renderer(&self) -> egui_wgpu::Renderer {
        egui_wgpu::Renderer::new(&self.device, FORMAT, Default::default())
    }

    /// Hands the new textures of a frame to the graphics card.
    #[allow(dead_code)]
    pub fn take(&self, renderer: &mut egui_wgpu::Renderer, output: &egui::FullOutput) {
        for (id, delta) in &output.textures_delta.set {
            renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
    }

    /// Saves this frame of a window that keeps running.
    #[allow(dead_code)]
    pub fn keep(
        &self,
        renderer: &mut egui_wgpu::Renderer,
        ctx: &Context,
        output: egui::FullOutput,
        (name, size): (&str, [f32; 2]),
    ) {
        let scale = output.pixels_per_point;
        let jobs = ctx.tessellate(output.shapes, scale);
        let size = size.map(|side| (side * scale).round() as u32);
        let fill = theme::palette(&ctx.style().visuals).surface;
        let image = self.read(renderer, &jobs, size, scale, fill);
        let file = self.folder.join(format!("{name}.png"));
        // Small files take long without the optimizer.
        use image::{ExtendedColorType, ImageEncoder, codecs::png};
        let saved = std::fs::File::create(&file).expect("the picture can be saved");
        png::PngEncoder::new_with_quality(
            saved,
            png::CompressionType::Fast,
            png::FilterType::NoFilter,
        )
        .write_image(&image, size[0], size[1], ExtendedColorType::Rgba8)
        .expect("the picture can be saved");
        println!("{}", file.display());
    }

    #[allow(dead_code)]
    pub fn shot(&self, shot: Shot, draw: impl FnMut(&Context)) {
        self.press(shot, &[], draw);
    }

    /// Presses the named controls one after another before the picture.
    #[allow(dead_code)]
    pub fn press(&self, shot: Shot, presses: &[&str], draw: impl FnMut(&Context)) {
        self.play(shot, presses, &[], draw);
    }

    /// Holds the pointer over this place, without the note beside it.
    #[allow(dead_code)]
    pub fn point(&self, shot: Shot, at: egui::Pos2, mut draw: impl FnMut(&Context)) {
        let over = [egui::Event::PointerMoved(at)];
        self.play(shot, &[], &over, |ctx| {
            ctx.all_styles_mut(|style| style.interaction.tooltip_delay = f32::INFINITY);
            draw(ctx);
        });
    }

    /// Presses the named controls, and then does what the pointer and the
    /// keys do, one in each frame.
    #[allow(dead_code)]
    pub fn play(
        &self,
        shot: Shot,
        presses: &[&str],
        acts: &[egui::Event],
        mut draw: impl FnMut(&Context),
    ) {
        if !self.only.is_empty() && !self.only.iter().any(|name| shot.name.contains(name)) {
            return;
        }
        for dark in [false, true] {
            let ctx = Context::default();
            if shot.phone {
                theme::apply(&ctx);
            } else {
                theme::apply_desktop_style(&ctx);
            }
            if std::env::var_os("LINEAR_TEXT").is_some() {
                ctx.all_styles_mut(|style| {
                    style.visuals.text_alpha_from_coverage =
                        egui::epaint::AlphaFromCoverage::Linear;
                });
            }
            ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
            ctx.set_pixels_per_point(shot.scale);
            ctx.enable_accesskit();
            let mut renderer = egui_wgpu::Renderer::new(&self.device, FORMAT, Default::default());
            let mut output = None;
            // Sizes settle after the first frames, as they do in the app.
            let mut targets = presses.iter();
            let mut events = Vec::new();
            let start = 4 + 4 * presses.len();
            for frame in 0..start + acts.len() + 4 {
                view::notes();
                let act = frame.checked_sub(start).and_then(|at| acts.get(at));
                events.extend(act.cloned());
                let full = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            pos2(0., 0.),
                            vec2(shot.size[0], shot.size[1]),
                        )),
                        time: Some(1. + frame as f64 * 0.4),
                        focused: true,
                        events: std::mem::take(&mut events),
                        ..Default::default()
                    },
                    |ctx| draw(ctx),
                );
                for (id, delta) in &full.textures_delta.set {
                    renderer.update_texture(&self.device, &self.queue, *id, delta);
                }
                if frame % 4 == 3
                    && let Some(label) = targets.next()
                {
                    events.push(press(&full, label));
                }
                output = Some(full);
            }
            let output = output.expect("a frame was drawn");
            let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
            let size = shot.size.map(|side| (side * shot.scale).round() as u32);
            let fill = theme::palette(&ctx.style().visuals).surface;
            let image = self.read(&mut renderer, &jobs, size, output.pixels_per_point, fill);
            let mode = if dark { "dark" } else { "light" };
            let file = self.folder.join(format!("{}-{mode}.png", shot.name));
            image::save_buffer(&file, &image, size[0], size[1], image::ColorType::Rgba8)
                .expect("the preview image can be saved");
            println!("{}", file.display());
            if dark {
                let file = self.folder.join(format!("{}.json", shot.name));
                std::fs::write(file, words(&view::notes())).expect("the words can be saved");
            }
        }
    }

    fn read(
        &self,
        renderer: &mut egui_wgpu::Renderer,
        jobs: &[egui::ClippedPrimitive],
        [width, height]: [u32; 2],
        scale: f32,
        fill: Color32,
    ) -> Vec<u8> {
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: scale,
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        renderer.update_buffers(&self.device, &self.queue, &mut encoder, jobs, &screen);
        {
            let channel = |value: u8| f64::from(value) / 255.;
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: channel(fill.r()),
                                g: channel(fill.g()),
                                b: channel(fill.b()),
                                a: 1.,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, jobs, &screen);
        }
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            extent,
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |result| {
            result.expect("the preview can be read back");
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the preview finishes rendering");
        let bytes = buffer.slice(..).get_mapped_range();
        bytes
            .chunks(row as usize)
            .flat_map(|line| &line[..width as usize * 4])
            .copied()
            .collect()
    }
}

/// Every word of the page with its place, for `compare.py`.
fn words(notes: &[view::Note]) -> String {
    let lines = notes.iter().map(|note| {
        let [r, g, b, _] = note.ink.to_array();
        let rect = [
            note.rect.left(),
            note.rect.top(),
            note.rect.width(),
            note.rect.height(),
        ];
        serde_json::json!({
            "word": note.word, "at": rect, "size": note.size, "weight": note.weight, "ink": [r, g, b],
        })
        .to_string()
    });
    format!("[{}]", lines.collect::<Vec<_>>().join(",\n"))
}

fn press(output: &egui::FullOutput, label: &str) -> egui::Event {
    let update = output.platform_output.accesskit_update.as_ref();
    let nodes = &update.expect("the frame has labels").nodes;
    let controls: Vec<_> = nodes
        .iter()
        .filter(|(_, node)| node.supports_action(egui::accesskit::Action::Click))
        .filter_map(|(id, node)| Some((*id, node.label().or_else(|| node.value())?)))
        .collect();
    let found = controls.iter().find(|(_, text)| text.starts_with(label));
    let (target, _) = found.unwrap_or_else(|| {
        let names: Vec<_> = controls.iter().map(|(_, text)| text).collect();
        panic!("no control is called {label}: {names:?}")
    });
    egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target: *target,
        data: None,
    })
}
