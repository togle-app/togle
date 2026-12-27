//! The product's original mobile glyphs, tinted by the active theme.
//! An egui context owns each decoded texture, including after surface recreation.
use egui::{Color32, Context, Id, Rect, TextureHandle, Ui, pos2};
use image::imageops::{FilterType, resize};
use togle_session::Provider;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub enum Icon {
    Claude,
    Codex,
    Hermes,
    Agents,
    Calendar,
    Computer,
    Server,
    Usage,
    Search,
    More,
    Clock,
    Play,
    Pause,
    Chat,
    Right,
    Down,
    External,
    Check,
    DoubleCheck,
    Close,
    Plus,
    Slash,
    Refresh,
    Sparkle,
}

impl From<Provider> for Icon {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Claude => Self::Claude,
            Provider::Codex => Self::Codex,
            Provider::Hermes => Self::Hermes,
        }
    }
}

macro_rules! icon {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../assets/icons/", $name, ".png")) as &[u8],
        )
    };
}

/// Decodes an embedded PNG once per context. A glyph takes its color from the
/// theme when painted. Artwork such as Geni's rings keeps its own.
///
/// `side` is the width of its place in pixels. The painter reads four pixels of
/// a picture for each one that it draws, so a much larger one would lose its
/// thin lines there.
pub(super) fn decode(
    ctx: &Context,
    name: &'static str,
    png: &[u8],
    keep_color: bool,
    side: Option<u32>,
) -> TextureHandle {
    let id = Id::new(("togle-icon", name, keep_color, side));
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return handle;
    }
    let mut png = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("Togle embeds valid PNG icons")
        .into_rgba8();
    if !keep_color {
        for pixel in png.pixels_mut() {
            pixel.0[..3].fill(255);
        }
    }
    if let Some(side) = side.filter(|side| *side < png.width()) {
        png = resize(&png, side, side, FilterType::CatmullRom);
    }
    let size = [png.width() as usize, png.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, png.as_raw());
    let handle = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    handle
}

impl Icon {
    /// The mark of a device that runs agents.
    pub fn host(server: bool) -> Self {
        if server { Self::Server } else { Self::Computer }
    }

    pub fn texture(self, ctx: &Context) -> TextureHandle {
        self.texture_at(ctx, None)
    }

    /// The picture for a place that is `side` pixels wide.
    pub(super) fn texture_at(self, ctx: &Context, side: Option<u32>) -> TextureHandle {
        let (name, png) = match self {
            Self::Claude => icon!("claude"),
            Self::Codex => icon!("codex"),
            Self::Hermes => icon!("hermes"),
            Self::Agents => icon!("bot"),
            Self::Calendar => icon!("calendar"),
            Self::Computer => icon!("laptop"),
            Self::Server => icon!("server"),
            Self::Usage => icon!("usage"),
            Self::Search => icon!("search"),
            Self::More => icon!("more"),
            Self::Clock => icon!("clock"),
            Self::Play => icon!("play"),
            Self::Pause => icon!("pause"),
            Self::Chat => icon!("geniChat"),
            Self::Right => icon!("right"),
            Self::Down => icon!("down"),
            Self::External => icon!("geniExternal"),
            Self::Check => icon!("check"),
            Self::DoubleCheck => icon!("check-double"),
            Self::Close => icon!("close"),
            Self::Plus => icon!("plus"),
            Self::Slash => icon!("slash"),
            Self::Refresh => icon!("refresh"),
            Self::Sparkle => icon!("sparkle"),
        };
        decode(ctx, name, png, false, side)
    }

    pub fn paint(self, ui: &Ui, rect: Rect, tint: Color32) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let image = self.texture(ui.ctx());
        ui.painter().image(
            image.id(),
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            tint,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_icons_decode_once_per_context() {
        let ctx = Context::default();
        for icon in [
            Icon::Codex,
            Icon::Claude,
            Icon::Hermes,
            Icon::Agents,
            Icon::Calendar,
            Icon::Computer,
            Icon::Server,
            Icon::Usage,
            Icon::Clock,
            Icon::Pause,
            Icon::Play,
            Icon::More,
            Icon::Chat,
            Icon::Right,
            Icon::External,
            Icon::Check,
            Icon::DoubleCheck,
            Icon::Close,
            Icon::Refresh,
        ] {
            let image = icon.texture(&ctx);
            assert_eq!(image.id(), icon.texture(&ctx).id());
            assert!(image.size().iter().all(|side| (16..=512).contains(side)));
        }
    }
}
