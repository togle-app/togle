//! Read back the actual GPU output. The terminal, font atlas and surrounding
//! text stay in place while the same cell blinks and changes shape.
#![cfg(feature = "window")]

use eframe::{egui, egui_wgpu, wgpu};
use egui::{Pos2, RawInput, Rect, vec2};
use togle_native_terminal::{
    Cell, Frame, Rgb,
    canvas::{Grid, Selection, draw_selectable_terminal},
};
use togle_session::{CellStyle, CursorShape, TerminalMarks};
use wgpu::*;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 256;
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

struct Surface {
    device: Device,
    queue: Queue,
    renderer: egui_wgpu::Renderer,
    texture: Texture,
    pixels: Buffer,
}

impl Surface {
    fn new() -> Self {
        let instance = Instance::new(&InstanceDescriptor::default());
        let adapter =
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions::default()))
                .expect("This test requires a wgpu adapter");
        let info = adapter.get_info();
        println!("{:?} {:?}", info.backend, info.device_type);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, Default::default());
        let texture = device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let pixels = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(WIDTH * HEIGHT * 4),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            device,
            queue,
            renderer,
            texture,
            pixels,
        }
    }

    fn paint(&mut self, ctx: &egui::Context, output: egui::FullOutput) -> Vec<u8> {
        let Self {
            device,
            queue,
            renderer,
            texture,
            pixels,
        } = self;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [WIDTH, HEIGHT],
            pixels_per_point: output.pixels_per_point,
        };
        for (id, delta) in &output.textures_delta.set {
            renderer.update_texture(device, queue, *id, delta);
        }
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let before = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        let view = texture.create_view(&TextureViewDescriptor::default());
        let color = RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Clear(Color::BLACK),
                store: StoreOp::Store,
            },
        };
        {
            let mut pass = encoder
                .begin_render_pass(&RenderPassDescriptor {
                    color_attachments: &[Some(color)],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: pixels,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH * 4),
                    rows_per_image: Some(HEIGHT),
                },
            },
            texture.size(),
        );
        queue.submit(before.into_iter().chain([encoder.finish()]));
        let slice = pixels.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let image = slice.get_mapped_range().to_vec();
        pixels.unmap();
        for id in output.textures_delta.free {
            renderer.free_texture(&id);
        }
        image
    }
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn only_the_cursor_blinks_at_every_display_scale() {
    let mut surface = Surface::new();
    for (glyph, flags, fitted) in [
        ("M", 0, false),
        ("W", CellStyle::BOLD | CellStyle::ITALIC, false),
        ("f", CellStyle::BOLD | CellStyle::ITALIC, true),
        ("雪", 0, true),
    ] {
        check(&mut surface, glyph, flags, fitted);
    }
}

fn check(surface: &mut Surface, glyph: &str, flags: u16, fitted: bool) {
    let row = "> ready More text on this line"
        .chars()
        .map(|c| Cell {
            text: c.to_string(),
            foreground: Rgb(253, 253, 253),
            background: Rgb::default(),
            style: Default::default(),
            selected: false,
        })
        .collect::<Vec<_>>();
    let mut frame = Frame {
        cursor: Some((8, 3)),
        background: Rgb::default(),
        rows: vec![row; 7],
    };
    frame.rows[3][8].text = glyph.to_owned();
    frame.rows[3][8].style.flags = flags;
    let wide = glyph == "雪";
    if wide {
        frame.rows[3][9].text.clear();
    }
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply(&ctx);
    let mut selection = Selection::default();
    let mut start = 0.;
    for scale in [1., 1.25, 1.5, 2.] {
        ctx.set_pixels_per_point(scale);
        for cursor in [CursorShape::Block, CursorShape::Bar, CursorShape::Underline] {
            let mut cell = Rect::NOTHING;
            let mut render = |time: f64, visible: bool| {
                frame.cursor = visible.then_some((8, 3));
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        vec2(WIDTH as f32, HEIGHT as f32) / scale,
                    )),
                    focused: true,
                    time: Some(start + time),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let grid = Grid {
                            frame: &frame,
                            marks: &TerminalMarks::default(),
                            room: fitted.then_some(vec2(178., 100.)),
                            title: "Terminal",
                            typing: true,
                            cursor,
                        };
                        let (response, _) =
                            draw_selectable_terminal(ui, &grid, &mut selection, |_| {});
                        response.request_focus();
                        let size = grid.cell(ui);
                        let corner = |at| ((response.rect.min + at * size) * scale).round();
                        let right = if wide { 10. } else { 9. };
                        cell = Rect::from_min_max(corner(vec2(8., 3.)), corner(vec2(right, 4.)));
                    });
                });
                surface.paint(&ctx, output)
            };
            render(0., true);
            render(0.01, true);
            let on = render(0.05, true);
            // The CLI hides the cursor across a split redraw. No pixel
            // should change and the local blink clock must keep running.
            assert!(on == render(0.09, false));
            assert!(on == render(0.132, false));
            assert!(on == render(0.14, true));
            let off = render(0.56, true);
            assert!(off == render(0.61, false));
            assert!(off == render(0.65, true));
            assert!(
                on == render(1.06, true) && off == render(1.56, true) && on == render(2.06, true)
            );
            let mut bounds = Rect::NOTHING;
            let (visible, _) = on.as_chunks::<4>();
            let (hidden, _) = off.as_chunks::<4>();
            for (i, (a, b)) in visible.iter().zip(hidden).enumerate() {
                if a != b {
                    let x = (i as u32 % WIDTH) as f32;
                    let y = (i as u32 / WIDTH) as f32;
                    bounds.extend_with(Pos2::new(x, y));
                    bounds.extend_with(Pos2::new(x + 1., y + 1.));
                }
            }
            println!("glyph {glyph} scale {scale} {cursor:?} changed {bounds:?} in {cell:?}");
            assert!(bounds.is_positive() && cell.contains_rect(bounds));
            match cursor {
                CursorShape::Block => assert_eq!(bounds, cell),
                CursorShape::Bar => {
                    assert!(bounds.left() == cell.left() && bounds.width() < cell.width())
                }
                CursorShape::Underline => {
                    assert!(bounds.bottom() == cell.bottom() && bounds.height() < cell.height())
                }
            }
            start += 3.;
        }
    }
}
