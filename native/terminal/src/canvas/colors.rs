//! The colors of one screen. They are picked at paint time, so each device
//! can change its own look without altering the program, the host's screen or
//! any other viewer's selection.
use crate::{Cell, Rgb, terminal_look::Palette};
use egui::Color32;
use std::collections::HashMap;
use togle_session::{CellStyle, ColorSource};

/// Detect a full-screen program painting its own solid direct-colored canvas
/// across the entire border of the terminal grid.
pub fn has_solid_canvas(frame: &crate::Frame) -> Option<Color32> {
    let [first, middle @ .., last] = &frame.rows[..] else {
        return None;
    };
    if first.len() < 3 {
        return None;
    }
    let rgb = first[0].background;
    let same = |cell: &Cell| {
        cell.style.background == ColorSource::Direct
            && !cell.style.has(CellStyle::INVERSE)
            && cell.background == rgb
    };
    (first.len() == last.len()
        && first.iter().chain(last).all(same)
        && middle
            .iter()
            .all(|row| row.len() == first.len() && same(&row[0]) && same(&row[row.len() - 1])))
    .then(|| Color32::from_rgb(rgb.0, rgb.1, rgb.2))
}

/// Extend a full-screen program's own solid ground through the gutters.
/// A colored prompt, selection, or status bar alone leaves the theme intact.
pub fn pane_background(frame: Option<&crate::Frame>, fallback: Color32) -> Color32 {
    frame.and_then(has_solid_canvas).unwrap_or(fallback)
}

/// How far faint words go toward what is behind them.
const FAINT: f32 = 0.37;
/// WCAG's least contrast for words.
const LEAST: f64 = 4.5;
/// White with less than this was not meant for the terminal's own background.
const LOST: f64 = 3.;
/// White on a row that a program colors itself has to look white.
const CLEAR: f64 = 6.;
/// Enough to see a thin line.
const LINE: f64 = 2.;

pub(super) struct Colors {
    pub palette: &'static Palette,
    cache: HashMap<Ink, Color32>,
    /// Most letters look like the one before.
    last: Option<(Ink, Color32)>,
}

/// A color, what is behind it, whether it is faint, and what it draws.
type Ink = (Color32, Color32, bool, Draws);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Draws {
    Words,
    /// Words in white, or in the usual color of the terminal.
    Plain,
    /// A thin line, such as the frame around a prompt.
    Line,
}

impl Colors {
    pub fn new(palette: &'static Palette) -> Self {
        Self {
            palette,
            cache: HashMap::new(),
            last: None,
        }
    }

    fn resolve(&self, source: ColorSource, Rgb(r, g, b): Rgb, default: Color32) -> Color32 {
        match source {
            ColorSource::Default => default,
            ColorSource::Palette(index @ 0..=15) => self.palette.ansi[usize::from(index)],
            _ => Color32::from_rgb(r, g, b),
        }
    }

    pub fn background(&self, cell: &Cell, selected: bool) -> Color32 {
        if selected {
            self.palette.selection
        } else if cell.style.has(CellStyle::INVERSE) {
            let default = self.palette.foreground;
            self.resolve(cell.style.foreground, cell.foreground, default)
        } else {
            let default = self.palette.background;
            self.resolve(cell.style.background, cell.background, default)
        }
    }

    pub fn foreground(&mut self, cell: &Cell, selected: bool) -> Color32 {
        let (source, color) = if cell.style.has(CellStyle::INVERSE) {
            let default = self.palette.background;
            let source = cell.style.background;
            (source, self.resolve(source, cell.background, default))
        } else {
            let default = self.palette.foreground;
            let source = cell.style.foreground;
            (source, self.resolve(source, cell.foreground, default))
        };
        let behind = self.background(cell, selected);
        let faint = cell.style.has(CellStyle::FAINT);
        let named = matches!(source, ColorSource::Default | ColorSource::Palette(0..=15));
        let draws = if drawn(&cell.text) {
            // The dark background of Solarized is also its bright black.
            if !(line(&cell.text) && named && behind == self.palette.background) {
                return dimmed(color, behind, faint);
            }
            Draws::Line
        } else if matches!(source, ColorSource::Default | ColorSource::Palette(7 | 15)) {
            Draws::Plain
        } else {
            Draws::Words
        };
        self.ink((color, behind, faint, draws))
    }

    /// The letter on a cursor that fills its cell.
    pub fn on_cursor(&mut self) -> Color32 {
        let ink = self.palette.background;
        self.ink((ink, self.palette.cursor, false, Draws::Words))
    }

    fn ink(&mut self, ink: Ink) -> Color32 {
        if let Some((last, color)) = self.last
            && last == ink
        {
            return color;
        }
        if self.cache.len() >= 4096 {
            self.cache.clear();
        }
        let (color, behind, faint, draws) = ink;
        let palette = self.palette;
        let own = behind == palette.background;
        let least = if own { LOST } else { CLEAR };
        let color = *self.cache.entry(ink).or_insert_with(|| {
            let color = dimmed(color, behind, faint);
            match draws {
                Draws::Line => visible(color, behind, LINE),
                // Such as white in a light terminal, on the dark row of a
                // change. The paper of that terminal is its white there.
                Draws::Plain if between(color, behind) < least => {
                    let (paper, ink) = (palette.background, palette.foreground);
                    let clear = between(paper, behind) >= between(ink, behind);
                    let color = if clear { paper } else { ink };
                    readable(dimmed(color, behind, faint), behind)
                }
                Draws::Plain | Draws::Words => readable(color, behind),
            }
        });
        self.last = Some((ink, color));
        color
    }
}

fn dimmed(color: Color32, behind: Color32, faint: bool) -> Color32 {
    if faint {
        color.lerp_to_gamma(behind, FAINT)
    } else {
        color
    }
}

/// Lines, blocks and the marks of a prompt are pictures. They keep their
/// color, because it often has to match what stands beside them.
fn drawn(text: &str) -> bool {
    matches!(
        text.chars().next(),
        Some('\u{2500}'..='\u{259f}' | '\u{e0a0}'..='\u{e0d7}' | '\u{1fb00}'..='\u{1fbff}')
    )
}

fn line(text: &str) -> bool {
    matches!(text.chars().next(), Some('\u{2500}'..='\u{257f}'))
}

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

fn between(a: Color32, b: Color32) -> f64 {
    contrast(luminance(a), luminance(b))
}

/// The color itself, or the nearest one that people can read there.
pub(crate) fn readable(fg: Color32, bg: Color32) -> Color32 {
    visible(fg, bg, LEAST)
}

fn visible(fg: Color32, bg: Color32, least: f64) -> Color32 {
    let base = luminance(bg);
    if contrast(luminance(fg), base) >= least {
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
        if contrast(luminance(mix(middle)), base) >= least {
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
    use crate::terminal_look::{Scheme, Shade, TerminalLook};
    use egui::Visuals;

    const fn hex(n: u32) -> Color32 {
        Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }

    fn look(scheme: Scheme, shade: Shade) -> &'static Palette {
        let look = TerminalLook {
            scheme,
            shade,
            size: None,
        };
        look.palette(&Visuals::dark())
    }

    fn sample() -> Cell {
        Cell {
            text: "x".into(),
            background: Rgb(0, 0, 0),
            foreground: Rgb(255, 255, 255),
            style: CellStyle::default(),
            selected: false,
        }
    }

    fn ratio(a: Color32, b: Color32) -> f64 {
        contrast(luminance(a), luminance(b))
    }

    #[test]
    fn a_full_screen_color_reaches_the_edges_without_changing_a_plain_terminal() {
        let mut cell = sample();
        cell.background = Rgb(20, 20, 20);
        cell.style.background = ColorSource::Direct;
        let mut frame = crate::Frame {
            rows: vec![vec![cell; 10]; 5],
            background: Rgb(0, 0, 0),
            cursor: None,
        };
        let theme = Color32::LIGHT_YELLOW;
        assert_eq!(pane_background(None, theme), theme);
        assert_eq!(pane_background(Some(&frame), theme), Color32::from_gray(20));
        frame.rows[1][0].style.background = ColorSource::Default;
        assert_eq!(pane_background(Some(&frame), theme), theme);
        frame.rows[1].clear();
        assert_eq!(pane_background(Some(&frame), theme), theme);
    }

    #[test]
    fn viewer_theme_preserves_explicit_colors_and_selection() {
        let mut light = Colors::new(look(Scheme::Togle, Shade::Light));
        let mut dark = Colors::new(look(Scheme::Togle, Shade::Dark));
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
    fn words_are_readable_in_every_palette() {
        for scheme in Scheme::ALL {
            for shade in [Shade::Light, Shade::Dark] {
                let palette = look(scheme, shade);
                let mut colors = Colors::new(palette);
                let name = format!("{} {}", scheme.name(), shade.name());
                let named = (0..16).map(ColorSource::Palette);
                let inks: Vec<_> = named.chain([ColorSource::Default]).collect();
                for ink in &inks {
                    for paper in &inks {
                        for flags in [0, CellStyle::FAINT, CellStyle::INVERSE] {
                            for selected in [false, true] {
                                let mut cell = sample();
                                cell.style = CellStyle {
                                    foreground: *ink,
                                    background: *paper,
                                    flags,
                                };
                                let words = colors.foreground(&cell, selected);
                                let behind = colors.background(&cell, selected);
                                let ratio = ratio(words, behind);
                                assert!(
                                    ratio >= LEAST,
                                    "{name}: {ink:?} on {paper:?} has {ratio:.2}"
                                );
                            }
                        }
                    }
                }
                assert!(ratio(colors.on_cursor(), palette.cursor) >= LEAST, "{name}");
                // The cursor and the marked words stand out from the rest.
                assert!(ratio(palette.cursor, palette.background) >= 2., "{name}");
                assert!(
                    ratio(palette.selection, palette.background) >= 1.3,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn a_readable_color_stays_as_it_was_published() {
        let palette = look(Scheme::Togle, Shade::Light);
        let mut colors = Colors::new(palette);
        let mut cell = sample();
        for (index, &published) in palette.ansi.iter().enumerate() {
            cell.style.foreground = ColorSource::Palette(index as u8);
            // The original bright magenta measures 4.448:1. The phone's
            // contrast pass moves it two red and blue levels darker.
            let seen = if index == 13 {
                hex(0xae3cae)
            } else {
                published
            };
            assert_eq!(colors.foreground(&cell, false), seen);
        }
        for bg in [hex(0xeef0f5), hex(0x888888), hex(0x111111)] {
            assert!(ratio(readable(bg, bg), bg) >= LEAST);
        }
    }

    #[test]
    fn white_words_stay_white_on_the_dark_rows_of_a_change() {
        for scheme in Scheme::ALL {
            let palette = look(scheme, Shade::Light);
            let mut colors = Colors::new(palette);
            for behind in [Rgb(0, 95, 0), Rgb(95, 0, 0), Rgb(38, 38, 38)] {
                for source in [
                    ColorSource::Default,
                    ColorSource::Palette(7),
                    ColorSource::Palette(15),
                ] {
                    let mut cell = sample();
                    cell.background = behind;
                    cell.style.background = ColorSource::Direct;
                    cell.style.foreground = source;
                    let ratio = ratio(
                        colors.foreground(&cell, false),
                        colors.background(&cell, false),
                    );
                    let name = scheme.name();
                    assert!(
                        ratio >= CLEAR,
                        "{name}: {source:?} on {behind:?} has {ratio:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_frame_shows_in_every_palette() {
        for scheme in Scheme::ALL {
            for shade in [Shade::Light, Shade::Dark] {
                let palette = look(scheme, shade);
                let mut colors = Colors::new(palette);
                let mut cell = sample();
                for source in (0..16).map(ColorSource::Palette) {
                    cell.style.foreground = source;
                    cell.text = "─".into();
                    let ratio = ratio(colors.foreground(&cell, false), palette.background);
                    let name = format!("{} {}", scheme.name(), shade.name());
                    assert!(ratio >= LINE, "{name}: {source:?} has {ratio:.2}");
                    // The end of a colored bar still matches the bar.
                    cell.text = "\u{e0b0}".into();
                    let bar = colors.resolve(source, cell.foreground, palette.foreground);
                    assert_eq!(colors.foreground(&cell, false), bar, "{name}");
                }
            }
        }
    }

    #[test]
    fn faint_words_are_dimmer_and_pictures_keep_their_color() {
        for shade in [Shade::Light, Shade::Dark] {
            let palette = look(Scheme::Togle, shade);
            let mut colors = Colors::new(palette);
            let mut cell = sample();
            cell.style.flags = CellStyle::FAINT;
            let faint = ratio(colors.foreground(&cell, false), palette.background);
            assert!((LEAST..12.).contains(&faint), "{faint:.1}");
            // A line in the color of what is behind it stays hidden.
            cell.style = CellStyle {
                foreground: ColorSource::Direct,
                background: ColorSource::Direct,
                flags: 0,
            };
            cell.foreground = Rgb(40, 44, 52);
            cell.background = cell.foreground;
            for text in ["─", "█", "\u{e0b0}"] {
                cell.text = text.into();
                assert_eq!(colors.foreground(&cell, false), hex(0x282c34), "{text}");
            }
            cell.text = "x".into();
            assert_ne!(colors.foreground(&cell, false), hex(0x282c34));
        }
    }
}
