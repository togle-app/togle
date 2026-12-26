//! How terminals write: their size and colors, with a small terminal that
//! shows both. The window and the phone keep the choice themselves.
use super::{Button, End, Line, Row, Screen, Seg};
use crate::{
    terminal_look::{SIZES, Scheme, Shade, TerminalLook},
    ui::Density,
    view::Look,
};
use egui::{Context, Key, KeyboardShortcut, Modifiers, Style};

/// `folder` is the one that the small terminal stands in.
pub fn lines<K>(
    ctx: &Context,
    density: Density,
    folder: &str,
    set: impl Fn(TerminalLook) -> K,
) -> Vec<Line<'static, K>> {
    let look = TerminalLook::of(ctx);
    let schemes = Scheme::ALL.map(|scheme| {
        let look = TerminalLook { scheme, ..look };
        (scheme.name().to_owned(), set(look))
    });
    let shades = Shade::ALL.map(|shade| {
        let look = TerminalLook { shade, ..look };
        (shade.name().to_owned(), set(look))
    });
    let scheme = Scheme::ALL.iter().position(|one| *one == look.scheme);
    let shade = Shade::ALL.iter().position(|one| *one == look.shade);
    vec![
        size(ctx, density, look, &set).into(),
        Row::new("Colors").pick(scheme, schemes.into()).into(),
        Row::new("Light or dark").pick(shade, shades.into()).into(),
        Line::Screen(screen(&ctx.style(), density, look, folder)),
    ]
}

/// Smaller, bigger, and back to the usual size.
pub fn size<K>(
    ctx: &Context,
    density: Density,
    look: TerminalLook,
    set: impl Fn(TerminalLook) -> K,
) -> Row<'static, K> {
    let size = look.size(density);
    let keys = |key| {
        let keys = KeyboardShortcut::new(Modifiers::COMMAND, key);
        // Nobody holds a key down on a phone.
        match density {
            Density::Desktop => format!("{} in a terminal", ctx.format_shortcut(&keys)),
            Density::Touch => String::new(),
        }
    };
    let step = |words, label: &str, steps, key, usable: bool| {
        let button = Button::new(Look::Outline, words, set(look.resized(density, steps)));
        End::Button(button.label(label).tip(keys(key)).when(usable))
    };
    let mut sizes = vec![
        step("−", "Smaller text", -1, Key::Minus, size > *SIZES.start()),
        End::Strong(format!("{size} px")),
        step("+", "Bigger text", 1, Key::Plus, size < *SIZES.end()),
    ];
    if size != TerminalLook::default().size(density) {
        let usual = set(TerminalLook { size: None, ..look });
        let reset = Button::new(Look::Text, "Reset", usual).label("Reset text size");
        sizes.push(End::Button(reset.tip(keys(Key::Num0))));
    }
    Row::new("Text size").end(End::Group(sizes))
}

/// Light, dark or like the app, all in sight. A list would close the menu of
/// a terminal that these stand in.
pub fn shades(look: TerminalLook) -> Seg<TerminalLook> {
    let shades = Shade::ALL.iter();
    Seg {
        label: "Light or dark".into(),
        chosen: shades
            .clone()
            .position(|one| *one == look.shade)
            .unwrap_or_default(),
        options: shades
            .map(|&shade| {
                let set = TerminalLook { shade, ..look };
                (shade.name().to_owned(), None, set)
            })
            .collect(),
    }
}

/// How a terminal writes with this look.
fn screen(style: &Style, density: Density, look: TerminalLook, folder: &str) -> Screen {
    let colors = look.palette(&style.visuals);
    let folder = folder.trim_end_matches(['/', '\\']);
    let name = folder.rsplit(['/', '\\']).next().unwrap_or_default();
    Screen {
        size: look.size(density),
        fill: colors.background,
        ink: colors.foreground,
        mark: colors.ansi[14],
        prompt: if cfg!(windows) {
            format!("PS {name}>")
        } else {
            format!("{name} $")
        },
        command: "git status".into(),
        answer: "On branch main".into(),
    }
}
