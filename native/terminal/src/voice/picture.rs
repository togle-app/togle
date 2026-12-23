//! The picture that Show leaves: the chosen part of the screen, in the
//! screen's own pixels, with what was drawn on it.
use super::paint::{Canvas, Painter};
use anyhow::{Context as _, Result, ensure};
use egui::{Context, LayerId, Pos2, RawInput, Rect, Theme, Vec2, vec2};
use image::{
    ExtendedColorType, ImageEncoder as _,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::path::{Path, PathBuf};
use togle_native_terminal::{theme, ui::show::ShowSurface};

/// No agent takes a larger one.
const LARGEST: u64 = 60 * 1024 * 1024;

/// A frozen screen when the person is done with it.
pub struct Shot {
    /// Blue, green, red and alpha.
    pub pixels: Vec<u32>,
    pub width: usize,
    /// Pixels in a point.
    pub scale: f32,
    pub surface: ShowSurface,
}

impl Shot {
    /// Saves it under a name that Togle knows again in a conversation.
    pub fn save(self, folder: &Path, now: chrono::DateTime<chrono::Utc>) -> Result<PathBuf> {
        let (size, colors) = self.finish()?;
        std::fs::create_dir_all(folder).context("Could not create the folder for pictures")?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        let quick = PngEncoder::new_with_quality(
            std::io::BufWriter::new(file.as_file_mut()),
            CompressionType::Fast,
            FilterType::Up,
        );
        quick.write_image(&colors, size[0], size[1], ExtendedColorType::Rgb8)?;
        ensure!(
            file.as_file().metadata()?.len() <= LARGEST,
            "The screenshot is too large"
        );
        let name = now.format("show-%Y-%m-%dT%H-%M-%S-%3fZ.png").to_string();
        let path = folder.join(name);
        file.persist(&path)?;
        Ok(path)
    }

    /// Its size, and its colors from the top left.
    fn finish(mut self) -> Result<([u32; 2], Vec<u8>)> {
        self.surface.finish();
        let height = self.pixels.len() / self.width.max(1);
        ensure!(
            height > 0 && self.width * height == self.pixels.len(),
            "The screenshot has no size"
        );
        let part = self.surface.part();
        self.draw(height);
        let whole = Rect::from_min_size(Pos2::ZERO, vec2(self.width as f32, height as f32));
        let part = part.map_or(whole, |part| {
            let corner = (part.min.to_vec2() * self.scale).round().to_pos2();
            let size = (part.size() * self.scale).round().max(Vec2::splat(1.));
            Rect::from_min_size(corner, size).intersect(whole)
        });
        ensure!(part.is_positive(), "Choose a part of the screen");
        let (left, top) = (part.left() as usize, part.top() as usize);
        let (right, bottom) = (part.right() as usize, part.bottom() as usize);
        let mut colors = Vec::with_capacity((right - left) * (bottom - top) * 3);
        for y in top..bottom {
            let row = &self.pixels[y * self.width + left..y * self.width + right];
            colors.extend(row.iter().flat_map(|pixel| {
                let [blue, green, red, _] = pixel.to_le_bytes();
                [red, green, blue]
            }));
        }
        Ok(([(right - left) as u32, (bottom - top) as u32], colors))
    }

    /// The same shapes as on the screen, one time for the file.
    fn draw(&mut self, height: usize) {
        let ctx = Context::default();
        theme::apply_desktop_style(&ctx);
        ctx.set_theme(Theme::Dark);
        ctx.set_pixels_per_point(self.scale);
        let size = vec2(self.width as f32, height as f32) / self.scale;
        let mut painter = Painter::default();
        let mut shapes = Vec::new();
        // The first pass makes the letters, the second one uses them.
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..RawInput::default()
            };
            let output = ctx.run(input, |ctx| {
                let painter = ctx.layer_painter(LayerId::background());
                self.surface.paint(&painter, Pos2::ZERO);
            });
            painter.load(&output.textures_delta);
            shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
        }
        let mut canvas = Canvas {
            width: self.width,
            height,
            pixels: &mut self.pixels,
        };
        let whole = canvas.whole();
        painter.paint(&mut canvas, &shapes, self.scale, whole);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;
    use egui::{Event, Modifiers, PointerButton, pos2};

    /// A stroke with the tool in use, as a person draws it.
    fn stroke(ctx: &Context, surface: &mut ShowSurface, points: &[(f32, f32)]) {
        let button = |at: (f32, f32), pressed| Event::PointerButton {
            pos: at.into(),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut steps = vec![
            vec![],
            vec![Event::PointerMoved(points[0].into())],
            vec![button(points[0], true)],
        ];
        steps.extend(
            points
                .iter()
                .map(|at| vec![Event::PointerMoved((*at).into())]),
        );
        steps.push(vec![button(points[points.len() - 1], false)]);
        for events in steps {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                events,
                ..RawInput::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| surface.show(ui, "F8"));
            });
        }
    }

    #[test]
    fn the_chosen_part_is_saved_with_the_arrow_on_it() {
        let ctx = Context::default();
        theme::apply_desktop_style(&ctx);
        let mut surface = ShowSurface::default();
        stroke(&ctx, &mut surface, &[(40., 20.), (240., 120.)]);
        assert_eq!(
            surface.part(),
            Some(Rect::from_min_max(pos2(40., 20.), pos2(240., 120.)))
        );
        stroke(&ctx, &mut surface, &[(60., 70.), (140., 70.)]);
        let (width, height) = (600, 450);
        // Each column has its own color, so a shift would show.
        let pixels = (0..width * height)
            .map(|at| 0xff00_0000 | ((at % width) as u32 / 3))
            .collect();
        let shot = Shot {
            pixels,
            width,
            scale: 1.5,
            surface,
        };
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("pictures");
        let now = chrono::Utc
            .with_ymd_and_hms(2026, 12, 23, 6, 14, 5)
            .unwrap()
            + chrono::Duration::milliseconds(7);
        let file = shot.save(&folder, now).unwrap();
        assert!(file.ends_with("pictures/show-2026-12-23T06-14-05-007Z.png"));
        let picture = image::open(file).unwrap().into_rgb8();
        assert_eq!(picture.dimensions(), (300, 150));
        assert_eq!(picture.get_pixel(0, 0).0, [0, 0, 20]);
        assert_eq!(picture.get_pixel(299, 149).0, [0, 0, 119]);
        // The arrow runs at 70 of the screen: 50 points down in the part.
        let ink = picture.get_pixel(90, 75).0;
        assert!(ink[0] > 200 && ink[1] < 70, "{ink:?}");
        // The saved picture has no frame around the part and no controls.
        assert_eq!(picture.get_pixel(150, 0).0, [0, 0, 70]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn without_a_part_the_whole_screen_goes() {
        let shot = Shot {
            pixels: vec![0xff11_2233; 40 * 30],
            width: 40,
            scale: 1.,
            surface: ShowSurface::default(),
        };
        let (size, colors) = shot.finish().unwrap();
        assert_eq!((size, &colors[..3]), ([40, 30], &[0x11, 0x22, 0x33][..]));
        let empty = Shot {
            pixels: Vec::new(),
            width: 0,
            scale: 1.,
            surface: ShowSurface::default(),
        };
        assert!(empty.finish().is_err());
    }
}
