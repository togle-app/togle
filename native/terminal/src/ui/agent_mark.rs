//! The mark in front of an agent's name: its maker's drawing, or the first
//! letter of its name. `native/assets/licenses/agent-icons.txt` names the source
//! of each drawing.
use super::icon::{Icon, decode};
use crate::theme::bold;
use egui::{
    Align2, Color32, Context, Painter, Rect, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2,
};
use togle_session::{Provider, agent_program_id};

macro_rules! drawings {
    ($($id:literal)+) => {
        [$(($id, include_bytes!(concat!("agent_marks/", $id, ".png")) as &[u8])),+]
    };
}

/// White on nothing, so they take the color of the words beside them.
const DRAWINGS: [(&str, &[u8]); 43] = drawings![
    "agoragentic-acp" "aider" "amp-acp" "antigravity-acp" "auggie" "autohand" "bob" "cline"
    "codebuddy-code" "cortex-code" "corust-agent" "crow-cli" "cursor" "deepagents" "devin"
    "dimcode" "dirac" "factory-droid" "fast-agent" "gemini" "github-copilot" "glm-acp-agent"
    "goose" "grok-build" "harn" "junie" "kilo" "kimchi" "kimi-code" "kiro" "minimax-code"
    "minion-code" "mistral-vibe" "muse-code" "nova" "opencode" "pi-acp" "poolside" "qoder"
    "qwen-code" "sigit" "stakpak" "vtcode"
];

/// Claude's own orange.
const CLAUDE: Color32 = Color32::from_rgb(0xff, 0x7e, 0x55);

/// The one drawing with colors of its own.
const COLORED: &str = "aider";

/// Other names of the same agents.
const ALIASES: [(&str, &str); 32] = [
    ("agoragentic", "agoragentic-acp"),
    ("agy", "antigravity-acp"),
    ("aider-chat", "aider"),
    ("amp", "amp-acp"),
    ("antigravity", "antigravity-acp"),
    ("antigravity-cli", "antigravity-acp"),
    ("auggie-cli", "auggie"),
    ("autohand-code", "autohand"),
    ("claude-acp", "claude"),
    ("claude-agent", "claude"),
    ("claude-code", "claude"),
    ("cline-cli", "cline"),
    ("codex-acp", "codex"),
    ("copilot", "github-copilot"),
    ("copilot-cli", "github-copilot"),
    ("cursor-agent", "cursor"),
    ("gemini-cli", "gemini"),
    ("github-copilot-cli", "github-copilot"),
    ("glm-agent", "glm-acp-agent"),
    ("google-antigravity", "antigravity-acp"),
    ("grok", "grok-build"),
    ("hermes-agent", "hermes"),
    ("kilo-code", "kilo"),
    ("kimi", "kimi-code"),
    ("kimi-cli-legacy", "kimi-code"),
    ("kiro-cli", "kiro"),
    ("openai-codex", "codex"),
    ("opencode-v2", "opencode"),
    ("qoder-cli", "qoder"),
    ("qwen", "qwen-code"),
    ("sigit-code", "sigit"),
    ("vt-code", "vtcode"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AgentMark(Shape);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Icon(Icon),
    Drawing(usize),
    Letter(char),
}

impl From<Icon> for AgentMark {
    fn from(icon: Icon) -> Self {
        Self(Shape::Icon(icon))
    }
}

impl From<Provider> for AgentMark {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Claude => Icon::Claude.into(),
            Provider::Codex => Icon::Codex.into(),
            Provider::Hermes => Icon::Hermes.into(),
            Provider::Grok => Self::of("grok-build", "Grok"),
            Provider::Antigravity => Self::of("antigravity-acp", "Antigravity CLI"),
        }
    }
}

fn find(id: &str) -> Option<Shape> {
    let alias = ALIASES.iter().find(|(alias, _)| *alias == id);
    let id = alias.map_or(id, |(_, id)| id);
    let known = Provider::ALL
        .into_iter()
        .find(|provider| provider.key() == id);
    if let Some(provider) = known {
        return Some(AgentMark::from(provider).0);
    }
    let place = DRAWINGS.iter().position(|(drawing, _)| *drawing == id);
    place.map(Shape::Drawing)
}

impl AgentMark {
    /// The mark of an agent by its ID, and then by its name.
    pub fn of(id: &str, name: &str) -> Self {
        let plain = ["known:", "registry:", "acp-", "term-"]
            .iter()
            .fold(id, |id, prefix| id.strip_prefix(prefix).unwrap_or(id));
        // A second agent of the same name has a number after its ID.
        let first = match plain.rsplit_once('-') {
            Some((head, number))
                if !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()) =>
            {
                head
            }
            _ => plain,
        };
        let named = agent_program_id(name);
        let named = named.strip_prefix("term-").unwrap_or(&named);
        Self(
            [plain, first, named]
                .into_iter()
                .find_map(find)
                .unwrap_or_else(|| {
                    let letter = name.trim().chars().next();
                    Shape::Letter(letter.map_or('?', |c| c.to_uppercase().next().unwrap_or(c)))
                }),
        )
    }

    /// The mark of what a paired computer calls the agent of a session.
    pub fn reported(agent: &str) -> Option<Self> {
        let agent = agent.trim();
        if agent.is_empty() || ["terminal", "archive", "acp"].contains(&agent) {
            return None;
        }
        Some(Self::of(agent, agent))
    }

    /// Claude's own orange, and the brightest neutral for everything else.
    pub fn color(self, p: &crate::theme::Palette) -> Color32 {
        match self.0 {
            Shape::Icon(Icon::Claude) => CLAUDE,
            _ if p.dark => Color32::from_gray(0xeb),
            _ => Color32::BLACK,
        }
    }

    /// In a list it takes the color of its row. Claude keeps its own.
    pub fn row_ink(self, ink: Color32) -> Color32 {
        match self.0 {
            Shape::Icon(Icon::Claude) => CLAUDE,
            _ => ink,
        }
    }

    /// The picture for a place that is `side` pixels wide, and the color that
    /// tints it.
    fn image(self, ctx: &Context, side: u32, ink: Color32) -> (TextureHandle, Color32) {
        match self.0 {
            Shape::Icon(icon) => (icon.texture_at(ctx, Some(side)), ink),
            Shape::Drawing(place) => {
                let (id, png) = DRAWINGS[place];
                let colored = id == COLORED;
                let tint = if colored { Color32::WHITE } else { ink };
                let side = (!colored).then_some(side);
                (decode(ctx, id, png, colored, side), tint)
            }
            // The button keeps this place free, and the letter goes there.
            Shape::Letter(_) => (Icon::Agents.texture(ctx), Color32::TRANSPARENT),
        }
    }

    pub fn paint(self, ui: &Ui, place: Rect, ink: Color32) {
        if ui.is_rect_visible(place) {
            self.draw(ui.painter(), place, ink);
        }
    }

    pub fn draw(self, painter: &Painter, place: Rect, ink: Color32) {
        if !painter.clip_rect().intersects(place) {
            return;
        }
        if let Shape::Letter(letter) = self.0 {
            let side = place.width();
            let frame = place.shrink(side * 0.04);
            let line = Stroke::new(1_f32, ink);
            painter.rect_stroke(frame, side * 0.24, line, StrokeKind::Inside);
            let (middle, font) = (place.center(), bold(side * 0.62));
            painter.text(middle, Align2::CENTER_CENTER, letter, font, ink);
            return;
        }
        // It starts at a whole pixel and has the size of its picture, so its
        // edges stay sharp.
        let scale = painter.pixels_per_point();
        let side = (place.width() * scale).round().max(1.);
        let (image, tint) = self.image(painter.ctx(), side as u32, ink);
        let corner = (place.min * scale).round() / scale;
        let place = Rect::from_min_size(corner, Vec2::splat(side / scale));
        let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        painter.image(image.id(), place, whole, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(mark: AgentMark) -> Option<&'static str> {
        match mark.0 {
            Shape::Drawing(place) => Some(DRAWINGS[place].0),
            _ => None,
        }
    }

    #[test]
    fn an_agent_is_known_by_its_id_an_old_name_or_its_own_name() {
        for (id, name, mark) in [
            ("term-gemini-cli", "Gemini CLI", "gemini"),
            ("term-gemini-cli-2", "Work", "gemini"),
            ("term-antigravity-cli", "Work", "antigravity-acp"),
            ("term-agy", "Work", "antigravity-acp"),
            ("term-agent", "Antigravity", "antigravity-acp"),
            ("term-agent", "GitHub Copilot", "github-copilot"),
            ("term-grok", "Grok", "grok-build"),
            ("known:goose", "goose", "goose"),
            ("acp-qwen-code", "Mine", "qwen-code"),
            ("term-aider", "Aider", "aider"),
        ] {
            assert_eq!(drawing(AgentMark::of(id, name)), Some(mark), "{id}");
        }
        let claude = AgentMark::from(Provider::Claude);
        assert!(AgentMark::of("term-claude-code", "Claude Code") == claude);
        assert!(AgentMark::reported("claude") == Some(claude));
        assert!(AgentMark::of("term-my-agent", " my agent").0 == Shape::Letter('M'));
        assert!(AgentMark::of("term-agent", " ").0 == Shape::Letter('?'));
        assert!(AgentMark::reported("terminal").is_none());
        assert!(drawing(AgentMark::reported("OpenCode").unwrap()) == Some("opencode"));
    }

    #[test]
    fn every_alias_and_drawing_can_be_painted() {
        for (alias, _) in ALIASES {
            assert!(find(alias).is_some(), "{alias}");
        }
        let ctx = Context::default();
        for (place, (id, _)) in DRAWINGS.iter().enumerate() {
            let mark = AgentMark(Shape::Drawing(place));
            let (image, tint) = mark.image(&ctx, 200, Color32::RED);
            assert!(image.size().iter().all(|side| (32..=64).contains(side)));
            assert_eq!(tint == Color32::RED, *id != COLORED);
            // A small place gets a picture of its own size.
            let small = |side| mark.image(&ctx, side, Color32::RED).0;
            if *id != COLORED {
                assert_eq!(small(15).size(), [15, 15]);
            }
            assert_eq!(small(15).id(), small(15).id());
        }
    }
}
