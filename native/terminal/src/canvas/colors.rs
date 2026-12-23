//! Product terminal palettes from src/shared/terminal-colors.ts.
//! Apply them at paint time. Each device can change its own theme without
//! altering the PTY, the host's screen or any other viewer's selection.
use crate::{Cell, Rgb};
use egui::Color32;
use std::collections::HashMap;
use togle_session::{CellStyle, ColorSource};

const fn hex(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

const LIGHT_ANSI: [Color32; 16] = [
    hex(0x161a24),
    hex(0xb92d2d),
    hex(0x08735c),
    hex(0x8a5604),
    hex(0x2f43c9),
    hex(0xa02ca0),
    hex(0x0a7083),
    hex(0x586076),
    hex(0x5f6781),
    hex(0xc03333),
    hex(0x0a7a62),
    hex(0x8f5a05),
    hex(0x4350cf),
    hex(0xb03db0),
    hex(0x087489),
    hex(0x0b0e15),
];

pub(super) struct Colors {
    pub background: Color32,
    pub cursor: Color32,
    selection: Color32,
    light: bool,
    cache: HashMap<(Color32, Color32), Color32>,
}

impl Colors {
    pub fn new(dark: bool) -> Self {
        let (background, cursor, selection) = if dark {
            (hex(0x0f1217), hex(0xe6e8ee), hex(0x3b4a6b))
        } else {
            (hex(0xeef0f5), hex(0x161a24), hex(0xc5ccf8))
        };
        Self {
            background,
            cursor,
            selection,
            light: !dark,
            cache: HashMap::new(),
        }
    }

    fn resolve(&self, source: ColorSource, Rgb(r, g, b): Rgb, default: Color32) -> Color32 {
        match source {
            ColorSource::Default => default,
            ColorSource::Palette(index @ 0..=15) if self.light => LIGHT_ANSI[usize::from(index)],
            _ => Color32::from_rgb(r, g, b),
        }
    }

    pub fn background(&self, cell: &Cell, selected: bool) -> Color32 {
        if selected {
            self.selection
        } else if cell.style.has(CellStyle::INVERSE) {
            self.resolve(cell.style.foreground, cell.foreground, self.cursor)
        } else {
            self.resolve(cell.style.background, cell.background, self.background)
        }
    }

    pub fn foreground(&mut self, cell: &Cell, selected: bool) -> Color32 {
        let mut color = if cell.style.has(CellStyle::INVERSE) {
            self.resolve(cell.style.background, cell.background, self.background)
        } else {
            self.resolve(cell.style.foreground, cell.foreground, self.cursor)
        };
        if self.light {
            let bg = self.background(cell, selected);
            if self.cache.len() >= 4096 {
                self.cache.clear();
            }
            color = *self
                .cache
                .entry((color, bg))
                .or_insert_with(|| readable(color, bg));
        }
        if cell.style.has(CellStyle::FAINT) {
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 160)
        } else {
            color
        }
    }
}

// Same 8-step search and rounding as mobile/modules/terminal/core/readable.h.
fn luminance(color: Color32) -> f64 {
    let linear = |byte| {
        let c = f64::from(byte) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055_f64).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn contrast(x: f64, y: f64) -> f64 {
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn readable(fg: Color32, bg: Color32) -> Color32 {
    let base = luminance(bg);
    if contrast(luminance(fg), base) >= 4.5 {
        return fg;
    }
    let target = if contrast(0.0, base) >= contrast(1.0, base) {
        0.0
    } else {
        255.0
    };
    let mix = |amount: f64| {
        let channel = |c: u8| (f64::from(c) + (target - f64::from(c)) * amount).round() as u8;
        Color32::from_rgb(channel(fg.r()), channel(fg.g()), channel(fg.b()))
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..8 {
        let middle = (low + high) / 2.0;
        if contrast(luminance(mix(middle)), base) >= 4.5 {
            high = middle;
        } else {
            low = middle;
        }
    }
    mix(high)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Cell {
        Cell {
            text: "x".into(),
            background: Rgb(0, 0, 0),
            foreground: Rgb(255, 255, 255),
            style: CellStyle::default(),
            selected: false,
        }
    }

    #[test]
    fn viewer_theme_preserves_explicit_colors_and_selection() {
        let mut light = Colors::new(false);
        let mut dark = Colors::new(true);
        let mut cell = sample();
        assert_eq!(light.background(&cell, false), hex(0xeef0f5));
        assert_eq!(light.foreground(&cell, false), hex(0x161a24));
        assert_eq!(light.background(&cell, true), hex(0xc5ccf8));
        assert_eq!(dark.background(&cell, false), hex(0x0f1217));
        assert_eq!(dark.foreground(&cell, false), hex(0xe6e8ee));
        assert_eq!(dark.background(&cell, true), hex(0x3b4a6b));
        cell.style.flags = CellStyle::INVERSE;
        assert_eq!(light.background(&cell, false), hex(0x161a24));
        assert_eq!(light.foreground(&cell, false), hex(0xeef0f5));
        cell.style.flags = 0;
        cell.style.background = ColorSource::Direct;
        cell.style.foreground = ColorSource::Direct;
        assert_eq!(light.background(&cell, false), Color32::BLACK);
        assert_eq!(light.foreground(&cell, false), Color32::WHITE);
    }

    #[test]
    fn light_named_and_custom_inks_remain_legible_on_both_surfaces() {
        let mut colors = Colors::new(false);
        let mut cell = sample();
        for (index, &expected) in LIGHT_ANSI.iter().enumerate() {
            cell.style.foreground = ColorSource::Palette(index as u8);
            assert_eq!(
                colors.resolve(cell.style.foreground, cell.foreground, colors.cursor),
                expected
            );
            // The original bright magenta measures 4.448:1. The phone's
            // contrast pass moves it two red and blue levels darker.
            let visible = if index == 13 { hex(0xae3cae) } else { expected };
            assert_eq!(colors.foreground(&cell, false), visible);
            for selected in [false, true] {
                let ink = colors.foreground(&cell, selected);
                let paper = colors.background(&cell, selected);
                assert!(contrast(luminance(ink), luminance(paper)) >= 4.5);
            }
        }
        for bg in [hex(0xeef0f5), hex(0x888888), hex(0x111111)] {
            let ink = readable(bg, bg);
            assert!(contrast(luminance(ink), luminance(bg)) >= 4.5);
        }
    }
}
