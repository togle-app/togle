//! The product's original mobile glyphs, tinted by the active theme.
//! An egui context owns each decoded texture, including after surface recreation.
use crate::theme::palette;
use egui::{Color32, Context, Id, Mesh, Rect, Sense, TextureHandle, Ui, emath::Rot2, pos2, vec2};
use togle_session::Provider;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub enum Icon {
    Claude,
    Codex,
    Hermes,
    Agents,
    Inbox,
    Calendar,
    Geni,
    Computer,
    Lock,
    Server,
    Usage,
    Search,
    More,
    Clock,
    Play,
    Pause,
    History,
    Chat,
    Right,
    Left,
    Down,
    External,
    Check,
    DoubleCheck,
    Close,
    Plus,
    Send,
    Slash,
    Refresh,
    Quote,
    Sparkle,
    Email,
    Slack,
    Jira,
    Alert,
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
            include_bytes!(concat!("../../../../mobile/assets/icons/", $name, ".png")) as &[u8],
        )
    };
}

/// Decodes an embedded PNG once per context. A glyph takes its color from the
/// theme when painted. Artwork such as Geni's rings keeps its own.
pub(super) fn decode(
    ctx: &Context,
    name: &'static str,
    png: &[u8],
    keep_color: bool,
) -> TextureHandle {
    let id = Id::new(("togle-icon", name, keep_color));
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return handle;
    }
    let mut png = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("Togle embeds valid PNG icons")
        .into_rgba8();
    let size = [png.width() as usize, png.height() as usize];
    if !keep_color {
        for pixel in png.pixels_mut() {
            pixel.0[..3].fill(255);
        }
    }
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
        let (name, png) = match self {
            Self::Claude => icon!("claude"),
            Self::Codex => icon!("codex"),
            Self::Hermes => icon!("hermes"),
            Self::Agents => icon!("bot"),
            Self::Inbox => icon!("inbox"),
            Self::Calendar => icon!("calendar"),
            Self::Geni => icon!("geniSpark"),
            Self::Computer => icon!("laptop"),
            Self::Lock => icon!("lock"),
            Self::Server => icon!("server"),
            Self::Usage => icon!("usage"),
            Self::Search => icon!("search"),
            Self::More => icon!("more"),
            Self::Clock => icon!("clock"),
            Self::Play => icon!("play"),
            Self::Pause => icon!("pause"),
            Self::History => icon!("history"),
            Self::Chat => icon!("geniChat"),
            Self::Right => icon!("right"),
            Self::Left => icon!("left"),
            Self::Down => icon!("down"),
            Self::External => icon!("geniExternal"),
            Self::Check => icon!("check"),
            Self::DoubleCheck => icon!("check-double"),
            Self::Close => icon!("close"),
            Self::Plus => icon!("plus"),
            Self::Send => icon!("send"),
            Self::Slash => icon!("slash"),
            Self::Refresh => icon!("refresh"),
            Self::Quote => icon!("quote"),
            Self::Sparkle => icon!("sparkle"),
            Self::Email => icon!("email"),
            Self::Slack => icon!("slack"),
            Self::Jira => icon!("jira"),
            Self::Alert => icon!("alert"),
        };
        decode(ctx, name, png, false)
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

    /// Turned clockwise around its middle by an angle in radians.
    pub fn paint_turned(self, ui: &Ui, rect: Rect, tint: Color32, angle: f32) {
        if angle == 0. {
            return self.paint(ui, rect, tint);
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        let mut mesh = Mesh::with_texture(self.texture(ui.ctx()).id());
        mesh.add_rect_with_uv(rect, whole, tint);
        mesh.rotate(Rot2::from_angle(angle), rect.center());
        ui.painter().add(mesh);
    }

    pub fn show(self, ui: &mut Ui, side: f32, tile: bool) {
        let colors = palette(ui.visuals());
        let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        if tile {
            ui.painter().rect_filled(rect, side * 0.26, colors.raised);
        }
        self.paint(
            ui,
            if tile { rect.shrink(side * 0.15) } else { rect },
            colors.ink,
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
            Icon::Inbox,
            Icon::Calendar,
            Icon::Geni,
            Icon::Computer,
            Icon::Lock,
            Icon::Server,
            Icon::Usage,
            Icon::Clock,
            Icon::Pause,
            Icon::Play,
            Icon::History,
            Icon::More,
            Icon::Chat,
            Icon::Right,
            Icon::Left,
            Icon::External,
            Icon::Check,
            Icon::DoubleCheck,
            Icon::Close,
            Icon::Send,
            Icon::Refresh,
            Icon::Quote,
            Icon::Email,
            Icon::Slack,
            Icon::Jira,
        ] {
            let image = icon.texture(&ctx);
            assert_eq!(image.id(), icon.texture(&ctx).id());
            assert!(image.size().iter().all(|side| (16..=512).contains(side)));
        }
    }
}
