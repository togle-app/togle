use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme,
    Visuals,
};
use std::sync::LazyLock;

mod motion;
pub use motion::set_reduced_motion;

/// The product palette in `src/renderer/src/design.css`.
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub stage: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub wait: Color32,
    pub wait_soft: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub raised: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
}

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(238, 240, 245),
    surface: Color32::WHITE,
    stage: Color32::from_rgb(223, 227, 236),
    ink: Color32::from_rgb(22, 26, 36),
    muted: Color32::from_rgb(88, 96, 118),
    line: Color32::from_rgb(211, 216, 226),
    accent: Color32::from_rgb(67, 80, 207),
    accent_soft: Color32::from_rgb(228, 231, 255),
    wait: Color32::from_rgb(149, 92, 6),
    wait_soft: Color32::from_rgb(252, 239, 211),
    ok: Color32::from_rgb(8, 115, 92),
    ok_soft: Color32::from_rgb(214, 240, 231),
    raised: Color32::from_rgb(232, 235, 242),
    danger: Color32::from_rgb(185, 45, 45),
    danger_soft: Color32::from_rgb(253, 224, 224),
};

const DARK: Palette = Palette {
    bg: Color32::from_rgb(15, 17, 21),
    surface: Color32::from_rgb(23, 27, 35),
    stage: Color32::from_rgb(8, 10, 14),
    ink: Color32::from_rgb(233, 236, 245),
    muted: Color32::from_rgb(160, 167, 188),
    line: Color32::from_rgb(43, 49, 66),
    accent: Color32::from_rgb(152, 165, 255),
    accent_soft: Color32::from_rgb(32, 38, 77),
    wait: Color32::from_rgb(229, 184, 101),
    wait_soft: Color32::from_rgb(53, 42, 16),
    ok: Color32::from_rgb(85, 211, 182),
    ok_soft: Color32::from_rgb(15, 50, 44),
    raised: Color32::from_rgb(30, 35, 48),
    danger: Color32::from_rgb(255, 122, 122),
    danger_soft: Color32::from_rgb(58, 32, 38),
};

const LIGHT_PRIMARY_HOVER: Color32 = Color32::from_rgb(0x35, 0x41, 0xb4);

pub fn palette(visuals: &Visuals) -> &'static Palette {
    if visuals.dark_mode { &DARK } else { &LIGHT }
}

/// Fill and text of a main action. The phone uses ink in both themes. The
/// desktop's light theme uses the accent, as in design.css.
pub fn primary(visuals: &Visuals, desktop: bool, hovered: bool) -> (Color32, Color32) {
    let colors = palette(visuals);
    match (desktop, visuals.dark_mode, hovered) {
        (true, false, false) => (colors.accent, Color32::WHITE),
        (true, false, true) => (LIGHT_PRIMARY_HOVER, Color32::WHITE),
        (true, true, true) => (Color32::WHITE, colors.bg),
        _ => (colors.ink, colors.bg),
    }
}

pub fn apply(ctx: &Context) {
    register_fonts(ctx);
    apply_palette(ctx, false);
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

pub const BODY: &str = "Inter";
pub const SEMIBOLD: &str = "Inter Semibold";
pub const BOLD: &str = "Inter Bold";
pub const DISPLAY: &str = "Bricolage Grotesque";

static SEMIBOLD_FAMILY: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name(SEMIBOLD.into()));
static BOLD_FAMILY: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name(BOLD.into()));
static DISPLAY_FAMILY: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name(DISPLAY.into()));

pub const FONT_LICENSES: &str = concat!(
    include_str!("../../../mobile/android/app/src/main/assets/fonts/OFL-Inter.txt"),
    "\n",
    include_str!("../../../mobile/android/app/src/main/assets/fonts/OFL-Bricolage-Grotesque.txt"),
);

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, SEMIBOLD_FAMILY.clone())
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, BOLD_FAMILY.clone())
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, DISPLAY_FAMILY.clone())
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
    let proportional = FontFamily::Proportional;
    let fallback = fonts
        .families
        .get(&proportional)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        (
            BODY,
            include_bytes!(
                "../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Regular.ttf"
            )
            .as_slice(),
        ),
        (
            SEMIBOLD,
            include_bytes!(
                "../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Semibold.ttf"
            )
            .as_slice(),
        ),
        (
            BOLD,
            include_bytes!("../../../mobile/android/app/src/main/assets/fonts/Togle-Text-Bold.ttf")
                .as_slice(),
        ),
        (
            DISPLAY,
            include_bytes!(
                "../../../mobile/android/app/src/main/assets/fonts/Togle-Display-Bold.ttf"
            )
            .as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        let mut names = vec![name.to_owned()];
        names.extend_from_slice(&fallback);
        if name == BODY {
            fonts.families.insert(proportional.clone(), names.clone());
        }
        fonts.families.insert(FontFamily::Name(name.into()), names);
    }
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
    apply_desktop, apply_desktop_style, change_terminals, keep_terminals, save_desktop_setting,
    show_appearance,
};

#[cfg(feature = "window")]
mod desktop {
    use super::{apply_palette, display, register_fonts, semibold};
    use crate::{
        terminal_look::{self, TerminalLook},
        ui::Density,
    };
    use egui::{Context, FontId, Id, TextStyle, Theme, ThemePreference, Ui, vec2};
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

    const APPEARANCES: [(ThemePreference, &str, &str); 3] = [
        (ThemePreference::Light, "Light", "light"),
        (ThemePreference::Dark, "Dark", "dark"),
        (ThemePreference::System, "System", "system"),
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
            .find_map(|(preference, _, key)| (value.trim() == *key).then_some(*preference))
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

    pub fn show_appearance(ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let current = ctx.options(|options| options.theme_preference);
        let error_id = Id::new("desktop-appearance-save-error");
        ui.heading("Appearance");
        ui.horizontal(|ui| {
            ui.label("Theme");
            for (preference, label, key) in APPEARANCES {
                if ui.selectable_label(current == preference, label).clicked()
                    && current != preference
                {
                    let result = appearance_file()
                        .ok_or(io::ErrorKind::NotFound.into())
                        .and_then(|path| save_desktop_setting(&path, key));
                    if result.is_ok() {
                        ctx.set_theme(preference);
                    }
                    ctx.data_mut(|data| data.insert_temp(error_id, result.is_err()));
                }
            }
        });
        let failed = |id| ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
        if failed(error_id) {
            ui.colored_label(ui.visuals().error_fg_color, "Could not save the theme.");
        }
        ui.add_space(6.);
        ui.label("Terminals");
        if terminal_look::controls(ui, Density::Desktop) {
            keep_terminals(&ctx);
        }
        if failed(terminals()) {
            let text = "Could not save the look of the terminals.";
            ui.colored_label(ui.visuals().error_fg_color, text);
        }
        ui.add_space(6.);
    }

    #[cfg(test)]
    #[test]
    fn appearance_defaults_to_dark_and_restores_each_selection() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("desktop-appearance");
        assert_eq!(read_appearance(&path), ThemePreference::Dark);
        for (preference, _, key) in APPEARANCES {
            save_desktop_setting(&path, key).unwrap();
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

        let failed = || ctx.data(|data| data.get_temp::<bool>(terminals()));
        assert_eq!(failed(), Some(false));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        change_terminals(&ctx, TerminalLook::default());
        assert_eq!(failed(), Some(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_matches_the_electron_product_design() {
        let css = include_str!("../../../src/renderer/src/design.css");
        let (dark_css, light_css) = css
            .split_once("@media (prefers-color-scheme: light)")
            .unwrap();
        for (palette, css) in [(&DARK, dark_css), (&LIGHT, light_css)] {
            let (_, root) = css.split_once(":root {").unwrap();
            let (declarations, _) = root.split_once('}').unwrap();
            for (token, color) in [
                ("bg", palette.bg),
                ("surface", palette.surface),
                ("stage", palette.stage),
                ("ink", palette.ink),
                ("muted", palette.muted),
                ("line", palette.line),
                ("togle", palette.accent),
                ("togle-soft", palette.accent_soft),
                ("wait", palette.wait),
                ("wait-soft", palette.wait_soft),
                ("ok", palette.ok),
                ("ok-soft", palette.ok_soft),
                ("raised", palette.raised),
                ("danger", palette.danger),
                ("danger-soft", palette.danger_soft),
            ] {
                let token = format!("--{token}:");
                let declaration = declarations
                    .lines()
                    .find_map(|line| line.trim_start().strip_prefix(&token))
                    .unwrap();
                let expected = declaration.trim().trim_end_matches(';');
                let actual = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
                assert_eq!(actual, expected, "{token}");
            }
        }
        // Light alone names a hover color other than white.
        let hover = LIGHT_PRIMARY_HOVER;
        let hover = format!("#{:02x}{:02x}{:02x}", hover.r(), hover.g(), hover.b());
        assert!(light_css.contains(&format!("--primary-hover: {hover};")));
        let light = Visuals::light();
        assert_eq!(primary(&light, true, false).0, LIGHT.accent);
        assert_eq!(primary(&light, false, false).0, LIGHT.ink);
        assert_eq!(primary(&Visuals::dark(), true, false).0, DARK.ink);
    }
}
