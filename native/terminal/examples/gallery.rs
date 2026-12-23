//! Renders shared UI blocks off screen, so they can be compared with the
//! design images. Nothing opens a window or reads product data.
use eframe::egui::{self, Color32, Context, Theme, pos2, vec2};
use eframe::egui_wgpu;
use std::future::Future;
use std::path::Path;
use std::task::{Context as Task, Poll, Waker};
use togle_native_terminal::{theme, ui as blocks};

#[path = "gallery/scenes.rs"]
mod scenes;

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
    pub fn shot(&self, shot: Shot, draw: impl FnMut(&Context)) {
        self.press(shot, &[], draw);
    }

    /// Presses the named controls one after another before the picture.
    pub fn press(&self, shot: Shot, presses: &[&str], mut draw: impl FnMut(&Context)) {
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
            ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
            ctx.set_pixels_per_point(shot.scale);
            ctx.enable_accesskit();
            let mut renderer = egui_wgpu::Renderer::new(&self.device, FORMAT, Default::default());
            let mut output = None;
            // Sizes settle after the first frames, as they do in the app.
            let mut targets = presses.iter();
            let mut events = Vec::new();
            for frame in 0..6 + 4 * presses.len() {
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

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("pass an output folder");
    let instance = wgpu::Instance::new(&Default::default());
    let adapter = wait(instance.request_adapter(&Default::default())).expect("a graphics adapter");
    let (device, queue) = wait(adapter.request_device(&Default::default())).expect("a device");
    let studio = Studio {
        device,
        queue,
        folder: Path::new(&folder).to_owned(),
        only: args.collect(),
    };
    scenes::draw(&studio);
}
