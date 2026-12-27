#[cfg(windows)]
use egui::FontData;
use egui::{Color32, Context, CornerRadius, FontDefinitions, FontId, Id, Stroke, Theme, Visuals};

pub mod fonts;
mod motion;
pub use motion::set_reduced_motion;

/// The product palette, by the names of the design.
#[derive(PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub rail: Color32,
    pub list: Color32,
    /// The page itself.
    pub paper: Color32,
    pub raised: Color32,
    pub strong: Color32,
    /// Dialogs, menus and notes above the page.
    pub float: Color32,
    pub field: Color32,
    pub line: Color32,
    /// A line inside a card.
    pub hair: Color32,
    pub border: Color32,
    pub ink: Color32,
    pub body: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub tint: Color32,
    pub tint2: Color32,
    pub picked: Color32,
    pub accent_line: Color32,
    pub violet: Color32,
    pub btn: Color32,
    pub btn_hover: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub bad: Color32,
    pub bad_bg: Color32,
    pub peach: Color32,
    pub glow: Color32,
    /// Over the page while a dialog is open.
    pub veil: Color32,
    // The names that parts from before the design use.
    pub bg: Color32,
    pub surface: Color32,
    pub stage: Color32,
    pub accent_soft: Color32,
    pub wait: Color32,
    pub wait_soft: Color32,
    pub ok_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

const LIGHT: Palette = Palette {
    dark: false,
    rail: hex(0xf3f5fa),
    list: hex(0xfafbfe),
    paper: hex(0xffffff),
    raised: hex(0xf1f4fa),
    strong: hex(0xe6eaf3),
    float: hex(0xffffff),
    field: hex(0xf6f7fb),
    line: hex(0xdfe3ed),
    hair: hex(0xe9ecf3),
    border: hex(0xcbd1df),
    ink: hex(0x171b29),
    body: hex(0x30374a),
    muted: hex(0x57637b),
    faint: hex(0x616e86),
    accent: hex(0x4756ca),
    tint: hex(0xe9edff),
    tint2: hex(0xe2e8ff),
    picked: hex(0xeaeefe),
    accent_line: hex(0xc1cbfc),
    violet: hex(0x525edb),
    btn: hex(0x4957d6),
    btn_hover: hex(0x3c48bc),
    ok: hex(0x087961),
    ok_bg: hex(0xdef7ec),
    warn: hex(0x915716),
    warn_bg: hex(0xfff1d9),
    bad: hex(0xb4383b),
    bad_bg: hex(0xfce9e9),
    peach: hex(0xc7693f),
    glow: Color32::from_rgba_premultiplied(8, 9, 20, 23),
    veil: Color32::from_rgba_premultiplied(7, 8, 15, 89),
    bg: hex(0xf3f5fa),
    surface: hex(0xffffff),
    stage: hex(0xe7eaf2),
    accent_soft: hex(0xe9edff),
    wait: hex(0x915716),
    wait_soft: hex(0xfff1d9),
    ok_soft: hex(0xdef7ec),
    danger: hex(0xb4383b),
    danger_soft: hex(0xfce9e9),
};

const DARK: Palette = Palette {
    dark: true,
    rail: hex(0x11141b),
    list: hex(0x151820),
    paper: hex(0x191d26),
    raised: hex(0x202530),
    strong: hex(0x292e3a),
    float: hex(0x20242e),
    field: hex(0x151920),
    line: hex(0x2a2f3b),
    hair: hex(0x262b37),
    border: hex(0x394051),
    ink: hex(0xf0f2f9),
    body: hex(0xdce0ed),
    muted: hex(0xa3abc0),
    faint: hex(0x939bb1),
    accent: hex(0xa6b2ff),
    tint: hex(0x252b48),
    tint2: hex(0x272e54),
    picked: hex(0x222943),
    accent_line: hex(0x3b4574),
    violet: hex(0x6873fa),
    btn: hex(0x5562e2),
    btn_hover: hex(0x6470ee),
    ok: hex(0x66d8bd),
    ok_bg: hex(0x173830),
    warn: hex(0xf2bf78),
    warn_bg: hex(0x3b3022),
    bad: hex(0xff918e),
    bad_bg: hex(0x41272d),
    peach: hex(0xedab84),
    glow: Color32::from_rgba_premultiplied(13, 13, 28, 29),
    veil: Color32::from_rgba_premultiplied(2, 3, 7, 145),
    bg: hex(0x11141b),
    surface: hex(0x191d26),
    stage: hex(0x0b0d12),
    accent_soft: hex(0x252b48),
    wait: hex(0xf2bf78),
    wait_soft: hex(0x3b3022),
    ok_soft: hex(0x173830),
    danger: hex(0xff918e),
    danger_soft: hex(0x41272d),
};

/// Behind selected words in both looks, `::selection` with #7682ea65.
pub const SELECTED: Color32 = Color32::from_rgba_premultiplied(0x2f, 0x33, 0x5d, 0x65);

pub fn palette(visuals: &Visuals) -> &'static Palette {
    if visuals.dark_mode { &DARK } else { &LIGHT }
}

/// Fill and text of a main action.
pub fn primary(visuals: &Visuals, hovered: bool) -> (Color32, Color32) {
    let colors = palette(visuals);
    let fill = if hovered {
        colors.btn_hover
    } else {
        colors.btn
    };
    (fill, Color32::WHITE)
}

pub fn apply(ctx: &Context) {
    #[cfg(feature = "terminal-accessibility")]
    crate::ui::reader::prepare(ctx);
    register_fonts(ctx);
    apply_palette(ctx, false);
    ctx.data_mut(|data| data.insert_temp(Id::new("phone"), true));
}

/// Whether this is the phone app, whose bars lie over what scrolls.
pub fn on_phone(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(Id::new("phone")))
        .unwrap_or_default()
}

fn apply_palette(ctx: &Context, desktop: bool) {
    for (theme, palette) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |style| {
            let visual = &mut style.visuals;
            visual.panel_fill = palette.surface;
            visual.window_fill = palette.surface;
            visual.faint_bg_color = palette.raised;
            visual.extreme_bg_color = if desktop {
                palette.stage
            } else {
                palette.surface
            };
            visual.hyperlink_color = palette.accent;
            visual.selection.bg_fill = palette.accent_soft;
            visual.selection.stroke = Stroke::new(1.0_f32, palette.accent);
            visual.text_cursor.stroke = Stroke::new(1.0_f32, palette.ink);
            visual.warn_fg_color = palette.wait;
            visual.error_fg_color = palette.danger;
            if desktop {
                visual.weak_text_color = Some(palette.muted);
                visual.text_edit_bg_color = Some(palette.bg);
                visual.code_bg_color = palette.bg;
                visual.window_corner_radius = CornerRadius::same(10);
                visual.menu_corner_radius = CornerRadius::same(10);
                visual.window_stroke = Stroke::new(1.0_f32, palette.line);
            }
            for widget in [
                &mut visual.widgets.noninteractive,
                &mut visual.widgets.inactive,
                &mut visual.widgets.hovered,
                &mut visual.widgets.active,
                &mut visual.widgets.open,
            ] {
                widget.bg_fill = if desktop { palette.bg } else { palette.raised };
                widget.weak_bg_fill = palette.surface;
                widget.bg_stroke = Stroke::new(1.0_f32, palette.line);
                widget.fg_stroke.color = palette.ink;
                widget.corner_radius = CornerRadius::same(if desktop { 8 } else { 6 });
            }
            visual.widgets.hovered.weak_bg_fill = palette.raised;
            visual.widgets.hovered.bg_stroke.color = palette.muted;
            visual.widgets.active.weak_bg_fill = palette.accent_soft;
            visual.widgets.active.bg_stroke.color = palette.accent;
            visual.widgets.open.weak_bg_fill = palette.accent_soft;
        });
    }
}

pub const FONT_LICENSES: &str = concat!(
    include_str!("../../assets/fonts/OFL-Inter.txt"),
    "\n",
    include_str!("../../assets/fonts/OFL-Bricolage-Grotesque.txt"),
);

/// The words on a button of the design.
pub fn medium(size: f32) -> FontId {
    fonts::text(size, 530)
}

pub fn semibold(size: f32) -> FontId {
    fonts::text(size, 610)
}

pub fn bold(size: f32) -> FontId {
    fonts::text(size, 650)
}

pub fn display(size: f32) -> FontId {
    fonts::head(size, 670)
}

pub fn register_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    #[cfg(windows)]
    if let Some(symbols) = windows_symbols() {
        fonts.font_data.insert("Windows symbols".into(), symbols);
        for names in fonts.families.values_mut() {
            names.push("Windows symbols".into());
        }
    }
    fonts::add(&mut fonts);
    ctx.set_fonts(fonts);
}

/// Fallback for arrows and box drawing characters absent from the bundled
/// text faces. Leave the embedded text and terminal fonts first.
#[cfg(windows)]
fn windows_symbols() -> Option<std::sync::Arc<FontData>> {
    use std::sync::{Arc, OnceLock};
    static SYMBOLS: OnceLock<Option<Arc<FontData>>> = OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            let windows = std::path::PathBuf::from(std::env::var_os("WINDIR")?);
            if !windows.is_absolute() {
                return None;
            }
            let bytes = std::fs::read(windows.join("Fonts").join("seguisym.ttf")).ok()?;
            Some(Arc::new(FontData::from_owned(bytes)))
        })
        .clone()
}

#[cfg(feature = "window")]
pub use desktop::{
    appearance, apply_desktop, apply_desktop_style, change_appearance, change_terminals,
    keep_terminals, save_desktop_setting, terminals_unsaved,
};

#[cfg(feature = "window")]
mod desktop {
    use super::{apply_palette, display, register_fonts, semibold};
    use crate::terminal_look::TerminalLook;
    use egui::{Context, FontId, Id, TextStyle, Theme, ThemePreference, vec2};
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};

    pub fn apply_desktop(ctx: &Context) {
        let preference = appearance_file()
            .as_deref()
            .map_or(ThemePreference::Dark, read_appearance);
        ctx.set_theme(preference);
        apply_desktop_style(ctx);
        if let Some(path) = setting_file("desktop-terminal-look") {
            read_terminals(ctx, path);
        }
    }

    pub fn apply_desktop_style(ctx: &Context) {
        #[cfg(feature = "terminal-accessibility")]
        crate::ui::reader::prepare(ctx);
        register_fonts(ctx);
        apply_palette(ctx, true);
        for theme in [Theme::Light, Theme::Dark] {
            ctx.style_mut_of(theme, |style| {
                style
                    .text_styles
                    .insert(TextStyle::Body, FontId::proportional(13.0));
                style.text_styles.insert(TextStyle::Button, semibold(12.0));
                style
                    .text_styles
                    .insert(TextStyle::Small, FontId::proportional(11.0));
                style.text_styles.insert(TextStyle::Heading, display(17.0));
                style.spacing.button_padding = vec2(9.0, 3.0);
                style.spacing.interact_size.y = 24.0;
            });
        }
    }

    const APPEARANCES: [(ThemePreference, &str); 3] = [
        (ThemePreference::Light, "light"),
        (ThemePreference::Dark, "dark"),
        (ThemePreference::System, "system"),
    ];

    fn setting_file(name: &str) -> Option<PathBuf> {
        let folder = togle_native_host::dev_home().ok()?;
        Some(folder.join(name))
    }

    fn appearance_file() -> Option<PathBuf> {
        setting_file("desktop-appearance")
    }

    /// Under this name a window has the file with the look of its terminals,
    /// and whether the last change could not be saved there.
    fn terminals() -> Id {
        Id::new("desktop-terminal-look")
    }

    fn read_terminals(ctx: &Context, path: PathBuf) {
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        TerminalLook::read(&kept).set(ctx);
        ctx.data_mut(|data| data.insert_temp(terminals(), path));
    }

    /// Every open terminal takes the look at once.
    pub fn change_terminals(ctx: &Context, look: TerminalLook) {
        if look != TerminalLook::of(ctx) {
            look.set(ctx);
            keep_terminals(ctx);
        }
    }

    /// Keeps the look of the terminals for the next start. Settings says when
    /// that fails. A window that did not read the file leaves it alone.
    pub fn keep_terminals(ctx: &Context) {
        if let Some(path) = ctx.data(|data| data.get_temp::<PathBuf>(terminals())) {
            let saved = save_desktop_setting(&path, &TerminalLook::of(ctx).text());
            ctx.data_mut(|data| data.insert_temp(terminals(), saved.is_err()));
        }
    }

    fn read_appearance(path: &Path) -> ThemePreference {
        let value = std::fs::read_to_string(path).unwrap_or_default();
        APPEARANCES
            .iter()
            .find_map(|(preference, key)| (value.trim() == *key).then_some(*preference))
            .unwrap_or(ThemePreference::Dark)
    }

    pub fn save_desktop_setting(path: &Path, value: &str) -> io::Result<()> {
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        writeln!(file, "{value}")?;
        file.persist(path)?;
        Ok(())
    }

    /// The look of the whole app that someone chose.
    pub fn appearance(ctx: &Context) -> ThemePreference {
        ctx.options(|options| options.theme_preference)
    }

    /// Changes the look of the whole app, also for the next start. When it
    /// can't be saved, the app keeps the look that it has.
    pub fn change_appearance(ctx: &Context, next: ThemePreference) -> io::Result<()> {
        let path = appearance_file().ok_or(io::ErrorKind::NotFound)?;
        write_appearance(&path, next)?;
        ctx.set_theme(next);
        Ok(())
    }

    fn write_appearance(path: &Path, next: ThemePreference) -> io::Result<()> {
        let mut known = APPEARANCES.iter();
        let (_, key) = known
            .find(|(one, _)| *one == next)
            .ok_or(io::ErrorKind::InvalidInput)?;
        save_desktop_setting(path, key)
    }

    /// Whether the last change to the look of the terminals could not be
    /// saved.
    pub fn terminals_unsaved(ctx: &Context) -> bool {
        ctx.data(|data| data.get_temp::<bool>(terminals()))
            .unwrap_or(false)
    }

    #[cfg(test)]
    #[test]
    fn appearance_defaults_to_dark_and_restores_each_selection() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("desktop-appearance");
        assert_eq!(read_appearance(&path), ThemePreference::Dark);
        for (preference, _) in APPEARANCES {
            write_appearance(&path, preference).unwrap();
            assert_eq!(read_appearance(&path), preference);
        }
        save_desktop_setting(&path, "invalid").unwrap();
        assert_eq!(read_appearance(&path), ThemePreference::Dark);
    }

    #[cfg(test)]
    #[test]
    fn the_look_of_the_terminals_comes_back_with_the_next_start() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("desktop-terminal-look");
        let start = || {
            let ctx = Context::default();
            read_terminals(&ctx, path.clone());
            ctx
        };
        let ctx = start();
        assert_eq!(TerminalLook::of(&ctx), TerminalLook::default());
        assert!(!path.exists());
        let look = TerminalLook::read("gruvbox dark 17");
        change_terminals(&ctx, look);
        assert_eq!(TerminalLook::of(&start()), look);
        // Another window without the file, such as one in a test.
        change_terminals(&Context::default(), TerminalLook::read("github light"));
        assert_eq!(TerminalLook::of(&start()), look);

        assert!(!terminals_unsaved(&ctx));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        change_terminals(&ctx, TerminalLook::default());
        assert!(terminals_unsaved(&ctx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_button_has_one_color_on_every_device() {
        let light = Visuals::light();
        assert_eq!(primary(&light, false), (LIGHT.btn, Color32::WHITE));
        assert_eq!(primary(&Visuals::dark(), true).0, DARK.btn_hover);
    }
}
