//! How terminals look on this device: their colors, and the size of their
//! letters. Every terminal of the app shares one choice.
use crate::{
    canvas, theme,
    ui::{
        Density, Icon,
        page::{Face, SmallStyle, segments},
    },
};
use egui::{
    Align2, Color32, Context, FontId, Id, Key, KeyboardShortcut, Modifiers, Rect, Sense, Stroke,
    StrokeKind, Ui, Visuals, WidgetInfo, WidgetType, pos2, vec2,
};
use std::ops::RangeInclusive;

/// The sizes that someone can choose.
pub const SIZES: RangeInclusive<f32> = 9.0..=24.0;

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub struct Palette {
    pub background: Color32,
    pub foreground: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// Black, red, green, yellow, blue, magenta, cyan and white, then the
    /// bright ones in the same order.
    pub ansi: [Color32; 16],
    pub dark: bool,
}

impl Palette {
    /// The background, the words, the cursor and the selection, then the 16.
    const fn dark(ground: [u32; 4], named: [u32; 16]) -> Self {
        let mut ansi = [Color32::BLACK; 16];
        let mut index = 0;
        while index < ansi.len() {
            ansi[index] = hex(named[index]);
            index += 1;
        }
        let [background, foreground, cursor, selection] = ground;
        Self {
            background: hex(background),
            foreground: hex(foreground),
            cursor: hex(cursor),
            selection: hex(selection),
            ansi,
            dark: true,
        }
    }

    const fn light(ground: [u32; 4], named: [u32; 16]) -> Self {
        Self {
            dark: false,
            ..Self::dark(ground, named)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    #[default]
    Togle,
    Github,
    Solarized,
    Catppuccin,
    Gruvbox,
}

impl Scheme {
    pub const ALL: [Self; 5] = [
        Self::Togle,
        Self::Github,
        Self::Solarized,
        Self::Catppuccin,
        Self::Gruvbox,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Togle => "Togle",
            Self::Github => "GitHub",
            Self::Solarized => "Solarized",
            Self::Catppuccin => "Catppuccin",
            Self::Gruvbox => "Gruvbox",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Togle => "togle",
            Self::Github => "github",
            Self::Solarized => "solarized",
            Self::Catppuccin => "catppuccin",
            Self::Gruvbox => "gruvbox",
        }
    }

    fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scheme| scheme.key() == key)
    }
}

/// Whether a terminal is light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shade {
    /// Like the rest of the app.
    #[default]
    App,
    Light,
    Dark,
}

impl Shade {
    pub const ALL: [Self; 3] = [Self::App, Self::Light, Self::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Self::App => "Match app",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shade| shade.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerminalLook {
    pub scheme: Scheme,
    pub shade: Shade,
    /// None is the usual size of the device.
    pub size: Option<f32>,
}

fn id() -> Id {
    Id::new("terminal-look")
}

impl TerminalLook {
    /// The choice for this window.
    pub fn of(ctx: &Context) -> Self {
        ctx.data(|data| data.get_temp(id())).unwrap_or_default()
    }

    /// Every terminal takes it with the next frame. The device keeps `text`.
    pub fn set(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(id(), self));
        ctx.request_repaint();
    }

    pub fn dark(self, visuals: &Visuals) -> bool {
        match self.shade {
            Shade::App => visuals.dark_mode,
            Shade::Light => false,
            Shade::Dark => true,
        }
    }

    pub fn palette(self, visuals: &Visuals) -> &'static Palette {
        match (self.scheme, self.dark(visuals)) {
            (Scheme::Togle, true) => &TOGLE_DARK,
            (Scheme::Togle, false) => &TOGLE_LIGHT,
            (Scheme::Github, true) => &GITHUB_DARK,
            (Scheme::Github, false) => &GITHUB_LIGHT,
            (Scheme::Solarized, true) => &SOLARIZED_DARK,
            (Scheme::Solarized, false) => &SOLARIZED_LIGHT,
            (Scheme::Catppuccin, true) => &CATPPUCCIN_DARK,
            (Scheme::Catppuccin, false) => &CATPPUCCIN_LIGHT,
            (Scheme::Gruvbox, true) => &GRUVBOX_DARK,
            (Scheme::Gruvbox, false) => &GRUVBOX_LIGHT,
        }
    }

    pub fn size(self, density: Density) -> f32 {
        let usual = match density {
            Density::Desktop => 13.,
            Density::Touch => 15.,
        };
        self.size
            .unwrap_or(usual)
            .clamp(*SIZES.start(), *SIZES.end())
    }

    /// One size up or down for each step.
    pub fn resized(self, density: Density, steps: i32) -> Self {
        let size = (self.size(density) + steps as f32).round();
        Self {
            size: Some(size.clamp(*SIZES.start(), *SIZES.end())),
            ..self
        }
    }

    /// What the device keeps: the colors, light or dark, and the size.
    pub fn text(self) -> String {
        let size = self.size.map(|size| format!(" {size}")).unwrap_or_default();
        format!("{} {}{size}", self.scheme.key(), self.shade.key())
    }

    /// Anything unknown is the usual look.
    pub fn read(text: &str) -> Self {
        let mut words = text.split_whitespace();
        let scheme = words.next().and_then(Scheme::named).unwrap_or_default();
        let shade = words.next().and_then(Shade::named).unwrap_or_default();
        let size = words
            .next()
            .and_then(|size| size.parse().ok())
            .filter(|size| SIZES.contains(size));
        Self {
            scheme,
            shade,
            size,
        }
    }
}

/// The controls for it, on the desktop and on a phone. True when someone
/// changed it, so that the device keeps it.
pub fn controls(ui: &mut Ui, density: Density) -> bool {
    let before = TerminalLook::of(ui.ctx());
    let mut look = before;
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(WIDEST));
        ui.spacing_mut().item_spacing = vec2(GAP, GAP + 2.);
        schemes(ui, density, &mut look);
        let shades = Shade::ALL.map(|shade| (shade, shade.name()));
        segments(ui, density, &shades, &mut look.shade);
        sizes(ui, density, &mut look);
    });
    if look == before {
        return false;
    }
    look.set(ui.ctx());
    true
}

/// Wider controls would be hard to take in at once.
const WIDEST: f32 = 560.;
const GAP: f32 = 8.;

/// Each palette shows its name and its colors on its own background.
fn schemes(ui: &mut Ui, density: Density, look: &mut TerminalLook) {
    let least = match density {
        Density::Desktop => 86.,
        Density::Touch => 98.,
    };
    let room = ui.available_width();
    // Four in a row would leave the last one alone.
    let across = match ((room + GAP) / (least + GAP)) as usize {
        5.. => 5,
        3 | 4 => 3,
        2 => 2,
        _ => 1,
    };
    let width = (room - GAP * (across - 1) as f32) / across as f32;
    for row in Scheme::ALL.chunks(across) {
        ui.horizontal(|ui| {
            for scheme in row {
                if sample(ui, density, width, *scheme, look) {
                    look.scheme = *scheme;
                }
            }
        });
    }
}

/// Returns whether someone chose this palette.
fn sample(ui: &mut Ui, density: Density, width: f32, scheme: Scheme, look: &TerminalLook) -> bool {
    let (height, pad, font) = match density {
        Density::Desktop => (50., 9., 12.),
        Density::Touch => (60., 11., 13.),
    };
    let chosen = look.scheme == scheme;
    let shown = TerminalLook { scheme, ..*look }.palette(ui.visuals());
    let ink = canvas::readable(shown.foreground, shown.background);
    let colors = theme::palette(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        let kind = WidgetType::RadioButton;
        WidgetInfo::selected(kind, ui.is_enabled(), chosen, scheme.name())
    });
    let edge = if chosen || response.has_focus() {
        Stroke::new(2_f32, colors.accent)
    } else if response.hovered() {
        Stroke::new(1_f32, colors.muted)
    } else {
        Stroke::new(1_f32, colors.line)
    };
    let painter = ui.painter_at(rect);
    painter.rect(rect, 9, shown.background, edge, StrokeKind::Inside);
    let corner = rect.min + vec2(pad, pad);
    let name = theme::semibold(font);
    painter.text(corner, Align2::LEFT_TOP, scheme.name(), name, ink);
    let dot = height * 0.07;
    let row = rect.bottom() - pad - dot;
    for (place, index) in [1, 3, 2, 6, 4, 5].into_iter().enumerate() {
        let center = pos2(corner.x + dot + place as f32 * dot * 2.7, row);
        painter.circle_filled(center, dot, shown.ansi[index]);
    }
    if chosen {
        // Beside the dots, because a long name takes the whole width.
        let place = pos2(rect.right() - pad - font * 0.4, row);
        let place = Rect::from_center_size(place, vec2(font, font));
        Icon::Check.paint(ui, place, ink);
    }
    response.clicked()
}

/// Smaller, larger, and back to the usual size.
fn sizes(ui: &mut Ui, density: Density, look: &mut TerminalLook) {
    const LABEL: &str = "Text size";
    let (font, number) = match density {
        Density::Desktop => (13., 30.),
        Density::Touch => (15., 36.),
    };
    let colors = theme::palette(ui.visuals());
    let size = look.size(density);
    let usual = TerminalLook::default().size(density);
    let button = |label: &str, name: &str| {
        Face::small(ui, density, label, SmallStyle::Plain).named(name.to_owned())
    };
    let faces = [
        (button("−", "Smaller text"), size > *SIZES.start()),
        (button("+", "Larger text"), size < *SIZES.end()),
        (button("Reset", "Reset text size"), size != usual),
    ];
    let keys = [Key::Minus, Key::Plus, Key::Num0];
    let height = faces[0].0.size.y;
    let room = vec2(ui.available_width(), height);
    let (row, response) = ui.allocate_exact_size(room, Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{LABEL} {size}")));
    let words = |ui: &Ui, at, align: Align2, text: String| {
        let font = FontId::proportional(font);
        ui.painter().text(at, align, text, font, colors.ink);
    };
    words(ui, row.left_center(), Align2::LEFT_CENTER, LABEL.to_owned());
    // From the end of the row: Reset, larger, the size itself, smaller.
    let mut right = row.right();
    let mut pressed = [false; 3];
    for (index, (face, enabled)) in faces.into_iter().enumerate().rev() {
        let place = Rect::from_min_size(pos2(right - face.size.x, row.top()), face.size);
        right = place.left() - GAP;
        if index == 1 {
            let middle = pos2(right - number / 2. + GAP / 2., row.center().y);
            words(ui, middle, Align2::CENTER_CENTER, size.to_string());
            right -= number;
        }
        let mut button = face.place(ui, response.id.with(index), place, enabled);
        if density == Density::Desktop {
            let keys = KeyboardShortcut::new(Modifiers::COMMAND, keys[index]);
            let keys = ui.ctx().format_shortcut(&keys);
            button = button.on_hover_text(format!("{keys} in a terminal"));
        }
        pressed[index] = button.clicked();
    }
    match pressed {
        [true, ..] => *look = look.resized(density, -1),
        [_, true, _] => *look = look.resized(density, 1),
        [.., true] => look.size = None,
        _ => {}
    }
}

/// The product's own colors, from `src/shared/terminal-colors.ts`. The cursor
/// has the accent.
const TOGLE_DARK: Palette = Palette::dark(
    [0x0f1217, 0xe6e8ee, 0x98a5ff, 0x3b4a6b],
    [
        0x2e3440, 0xff7a7a, 0x55d3b6, 0xe5b865, 0x98a5ff, 0xd79bf5, 0x63c7e6, 0xc9cedb, //
        0x8089a3, 0xff9b9b, 0x7ee6cc, 0xf3d08b, 0xb5bfff, 0xe6baff, 0x8fdcf4, 0xffffff,
    ],
);
const TOGLE_LIGHT: Palette = Palette::light(
    [0xeef0f5, 0x161a24, 0x4350cf, 0xc5ccf8],
    [
        0x161a24, 0xb92d2d, 0x08735c, 0x8a5604, 0x2f43c9, 0xa02ca0, 0x0a7083, 0x586076, //
        0x5f6781, 0xc03333, 0x0a7a62, 0x8f5a05, 0x4350cf, 0xb03db0, 0x087489, 0x0b0e15,
    ],
);

/// GitHub's "Dark default" and "Light default" for terminals. Its themes for
/// VS Code leave the color of a selection to VS Code.
const GITHUB_DARK: Palette = Palette::dark(
    [0x0d1117, 0xf0f6fc, 0x2f81f7, 0x264f78],
    [
        0x2f3742, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbe8fff, 0x39c5cf, 0xf0f6fc, //
        0x656c76, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xffffff,
    ],
);
const GITHUB_LIGHT: Palette = Palette::light(
    [0xffffff, 0x1f2328, 0x0969da, 0xadd6ff],
    [
        0x1f2328, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x59636e, //
        0x393f46, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x818b98,
    ],
);

/// ethanschoonover.com/solarized. Both sides share their 16 colors.
const SOLARIZED: [u32; 16] = [
    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, //
    0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
];
const SOLARIZED_DARK: Palette = Palette::dark([0x002b36, 0x839496, 0x839496, 0x274642], SOLARIZED);
const SOLARIZED_LIGHT: Palette =
    Palette::light([0xfdf6e3, 0x657b83, 0x657b83, 0xd3d4c9], SOLARIZED);

/// catppuccin.com/palette, "Mocha" and "Latte".
const CATPPUCCIN_DARK: Palette = Palette::dark(
    [0x1e1e2e, 0xcdd6f4, 0xf5e0dc, 0x585b70],
    [
        0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8, //
        0x585b70, 0xf37799, 0x89d88b, 0xebd391, 0x74a8fc, 0xf2aede, 0x6bd7ca, 0xbac2de,
    ],
);
const CATPPUCCIN_LIGHT: Palette = Palette::light(
    [0xeff1f5, 0x4c4f69, 0xdc8a78, 0xbcc0cc],
    [
        0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be, //
        0x6c6f85, 0xde293e, 0x49af3d, 0xeea02d, 0x456eff, 0xfe85d8, 0x2d9fa8, 0xbcc0cc,
    ],
);

/// github.com/morhetz/gruvbox.
const GRUVBOX_DARK: Palette = Palette::dark(
    [0x282828, 0xebdbb2, 0xebdbb2, 0x665c54],
    [
        0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984, //
        0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
    ],
);
const GRUVBOX_LIGHT: Palette = Palette::light(
    [0xfbf1c7, 0x3c3836, 0x3c3836, 0xbdae93],
    [
        0xfbf1c7, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0x7c6f64, //
        0x928374, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58, 0x3c3836,
    ],
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_keeps_its_choice() {
        for scheme in Scheme::ALL {
            for shade in Shade::ALL {
                for size in [None, Some(9.), Some(13.), Some(24.)] {
                    let look = TerminalLook {
                        scheme,
                        shade,
                        size,
                    };
                    assert_eq!(TerminalLook::read(&format!("{}\n", look.text())), look);
                }
            }
        }
        assert_eq!(TerminalLook::default().text(), "togle app");
        let kept = TerminalLook::read("gruvbox dark 17");
        assert_eq!(kept.text(), "gruvbox dark 17");
        // A file from another version, or one that someone changed by hand.
        for text in ["", "newer", "newer brighter 200", "- - NaN"] {
            assert_eq!(TerminalLook::read(text), TerminalLook::default());
        }
        let partly = TerminalLook::read("github brighter 90");
        assert_eq!(partly.text(), "github app");
    }

    #[test]
    fn a_size_stays_between_the_smallest_and_the_largest() {
        let look = TerminalLook::default();
        for (density, usual) in [(Density::Desktop, 13.), (Density::Touch, 15.)] {
            assert_eq!(look.size(density), usual);
            assert_eq!(look.resized(density, 2).size(density), usual + 2.);
            assert_eq!(look.resized(density, -99).size(density), *SIZES.start());
            assert_eq!(look.resized(density, 99).size(density), *SIZES.end());
        }
    }

    #[test]
    fn each_palette_is_light_or_dark_as_someone_asked() {
        for scheme in Scheme::ALL {
            for (shade, visuals, dark) in [
                (Shade::App, Visuals::dark(), true),
                (Shade::App, Visuals::light(), false),
                (Shade::Light, Visuals::dark(), false),
                (Shade::Dark, Visuals::light(), true),
            ] {
                let look = TerminalLook {
                    scheme,
                    shade,
                    size: None,
                };
                let palette = look.palette(&visuals);
                assert_eq!((look.dark(&visuals), palette.dark), (dark, dark));
                let bright = |color: Color32| color.intensity();
                let night = bright(palette.background) < bright(palette.foreground);
                assert_eq!(night, dark, "{} {}", scheme.name(), shade.name());
            }
        }
    }
}
