#[path = "tree/dialogs.rs"]
mod dialogs;
#[path = "tree/library.rs"]
mod library;

use crate::{Studio, above, desk, phone, sized};
use eframe::egui::{Context, Pos2, Rect, Ui, pos2, vec2};
use togle_native_terminal::{
    pages::tree::*,
    theme::Palette,
    ui::Symbol,
    view::{self, State},
};

/// What of the sample workspace shows.
#[derive(Clone, Copy, Default)]
struct Scene {
    phone: bool,
    chosen: &'static str,
    /// The computer can't be reached.
    offline: bool,
    folded: bool,
    find: &'static str,
    show: Filter,
}

struct Row {
    key: &'static str,
    title: &'static str,
    symbol: Symbol,
    state: State,
    account: &'static str,
    geni: bool,
}

const fn row(
    key: &'static str,
    title: &'static str,
    symbol: Symbol,
    state: State,
    account: &'static str,
) -> Row {
    Row {
        key,
        title,
        symbol,
        state,
        account,
        geni: false,
    }
}

fn sessions(folder: &str) -> Vec<Row> {
    let task = Symbol::Tasks;
    match folder {
        "pc/storefront" => vec![
            row("store", "Storefront", task, State::Ready, "Work"),
            Row {
                geni: true,
                ..row(
                    "friday",
                    "Friday release",
                    Symbol::Bot,
                    State::Working,
                    "Work",
                )
            },
        ],
        "pc/web" => vec![row("web", "Welcome screen", task, State::Waiting, "Work")],
        "pc/api-server" | "vps/api-server" => {
            vec![row("api", "Release checks", task, State::Working, "Work")]
        }
        "pc/experiments" => vec![row(
            "shell",
            "Local shell",
            Symbol::Terminal,
            State::Idle,
            "Personal",
        )],
        _ => vec![row(
            "release",
            "Release notes",
            task,
            State::Working,
            "Work",
        )],
    }
}

fn tree(scene: Scene) -> Tree {
    let found = |one: &Row| {
        let geni = if one.geni { " geni" } else { "" };
        format!("{}{geni}", one.title.to_lowercase()).contains(scene.find)
            && match scene.show {
                Filter::All => true,
                Filter::Working => one.state == State::Working,
                Filter::Waiting => one.state == State::Waiting,
                Filter::Review => one.state == State::Ready,
            }
    };
    let folder = |host: &str, computer: &str, live: bool, name: &str, pinned: bool| {
        let key = match (host, name) {
            ("vps", "storefront") => "vps/release".to_owned(),
            _ => format!("{host}/{name}"),
        };
        let branches: Vec<_> = sessions(&key)
            .into_iter()
            .filter(|one| found(one))
            .map(|one| {
                // The design has its Geni session at rest while a computer is
                // offline.
                let rests = scene.offline && one.geni;
                let state = if rests { State::Idle } else { one.state };
                let state = if live { state } else { State::Offline };
                let what = match (one.geni, one.symbol) {
                    (true, _) => "Geni · Can coordinate linked sessions",
                    (_, Symbol::Tasks) => "Linked task",
                    _ => "Terminal",
                };
                Branch::Session(Session {
                    key: one.key.into(),
                    // The design shows only what kind of session it is.
                    mark: None,
                    symbol: one.symbol,
                    title: one.title.into(),
                    account: one.account.into(),
                    geni: one.geni,
                    state: (state != State::Idle).then_some(state),
                    fresh: false,
                    queued_start: false,
                    phase: 0.,
                    tip: format!("{what} · {} · {}", one.account, state.name()),
                    chosen: one.key == scene.chosen,
                    seek: false,
                    held: false,
                })
            })
            .collect();
        let can = if live {
            Ok(())
        } else {
            Err("Offline or terminal input is off".into())
        };
        let shows = !branches.is_empty();
        let folder = Branch::Folder(Folder {
            open: !(scene.folded && key == "pc/storefront"),
            label: format!("{name} on {computer}"),
            tip: format!("{name} · Work"),
            key,
            name: name.into(),
            symbol: Symbol::Folder,
            pinned,
            bare: false,
            aimed: false,
            starters: pinned.then(|| Starters {
                folder: name.into(),
                computer: computer.into(),
                terminal: can.clone(),
                agent: can,
            }),
            branches,
        });
        shows.then_some(folder)
    };
    let live = !scene.offline;
    // The phone of the design has a paired computer. The desktop has one.
    // It also has one while that one is offline.
    let two = scene.phone || scene.offline;
    let here = match two {
        true => vec![("storefront", true), ("web", false), ("experiments", false)],
        false => vec![
            ("storefront", true),
            ("web", false),
            ("api-server", false),
            ("experiments", false),
        ],
    };
    let mut computers = vec![("pc", Symbol::Monitor, "My computer", true, here)];
    if two {
        let there = vec![("api-server", true), ("storefront", false)];
        computers.push(("vps", Symbol::Monitor, "Remote PC", live, there));
    }
    let computers = computers
        .into_iter()
        .map(|(key, symbol, name, live, folders)| Computer {
            key: key.into(),
            symbol,
            name: name.into(),
            live,
            tip: String::new(),
            open: true,
            branches: folders
                .into_iter()
                .filter_map(|(one, pinned)| folder(key, name, live, one, pinned))
                .collect(),
        })
        .filter(|one| !one.branches.is_empty())
        .collect();
    Tree { computers }
}

/// The pictures of the design show the first moment of everything that moves.
fn still(ctx: &Context) {
    ctx.all_styles_mut(|style| style.animation_time = 0.);
}

/// The sidebar of the design around the tree, which starts at `top`.
fn rail(ui: &Ui, p: &Palette, width: f32, person: f32) {
    let painter = ui.painter();
    let screen = ui.ctx().content_rect();
    let rail = Rect::from_min_max(pos2(0., 46.), pos2(width, screen.bottom()));
    painter.rect_filled(rail, 0, p.rail);
    let edge = Rect::from_min_max(pos2(width - 1., 46.), rail.max);
    painter.rect_filled(edge, 0, p.line);
    let line = Rect::from_min_size(pos2(10., person), vec2(width - 21., 1.));
    painter.rect_filled(line, 0, p.line);
}

fn side(width: f32, height: f32, scene: Scene) -> impl FnMut(&Context) {
    move |ctx| {
        still(ctx);
        view::page(ctx, |ui| {
            let p = view::colors(ui);
            let top = if height <= 660. { 216. } else { 247. };
            rail(ui, p, width, height - 50.);
            let rect = Rect::from_min_max(pos2(10., top), pos2(width - 11., height - 56.));
            view::show(ui, rect, sidebar(p, &tree(scene)));
        });
    }
}

fn wide(size: [f32; 2], scene: Scene) -> impl FnMut(&Context) {
    let mut find = scene.find.to_owned();
    move |ctx| {
        still(ctx);
        let narrow = view::narrow(ctx);
        view::page(ctx, |ui| {
            let p = view::colors(ui);
            let rect = if narrow {
                above()
            } else {
                let width = (size[0] * 0.23).clamp(276., 336.);
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(62., 46.), vec2(width, size[1])),
                    0,
                    p.line,
                );
                Rect::from_min_max(pos2(62., 46.), pos2(61. + width, size[1]))
            };
            let tree = tree(scene);
            let page = List {
                empty: tree.computers.is_empty(),
                tree: &tree,
                devices: if scene.phone {
                    "All devices".into()
                } else {
                    String::new()
                },
                search: &mut find,
                show: scene.show,
                profiles: true,
            };
            let room = Room {
                window: size[0],
                page: size[0] - 62.,
                narrow,
                typing: false,
            };
            view::show(ui, rect, list(p, page, room));
        });
    }
}

pub fn draw(studio: &Studio) {
    let calm = Scene::default();
    let terminal = Scene {
        chosen: "store",
        ..calm
    };
    let offline = Scene {
        chosen: "release",
        offline: true,
        ..calm
    };
    let folded = Scene {
        folded: true,
        ..calm
    };
    let geni = Scene {
        chosen: "friday",
        ..calm
    };
    studio.shot(desk("tree-today"), side(246., 900., calm));
    studio.shot(desk("tree-terminal"), side(246., 900., terminal));
    studio.shot(desk("tree-offline"), side(246., 900., offline));
    studio.shot(desk("tree-geni"), side(246., 900., geni));
    studio.shot(desk("tree-folded"), side(246., 900., folded));
    studio.shot(desk("tree-wide"), side(440., 900., terminal));
    let hovers: [(&str, Pos2, Scene); 9] = [
        ("tree-hover-machine", pos2(100., 300.), calm),
        ("tree-hover-devices", pos2(221., 300.), calm),
        ("tree-hover-pinned", pos2(100., 329.), calm),
        ("tree-hover-starter", pos2(193., 329.), calm),
        ("tree-hover-session", pos2(100., 358.), calm),
        ("tree-hover-selected", pos2(100., 358.), terminal),
        ("tree-hover-folder", pos2(100., 416.), calm),
        ("tree-hover-caption", pos2(60., 268.), calm),
        ("tree-hover-new", pos2(221., 268.), calm),
    ];
    for (name, at, scene) in hovers {
        studio.point(desk(name), at, side(246., 900., scene));
    }
    let short = sized("tree-short", [1180., 560.]);
    studio.shot(short, side(246., 560., calm));
    for (name, size, beside) in [
        ("tree-slim", [900., 700.], Beside::Nothing),
        ("tree-slim-terminal", [900., 700.], Beside::Terminal),
        ("tree-slim-list", [900., 700.], Beside::List),
    ] {
        studio.shot(sized(name, size), |ctx| {
            view::page(ctx, |ui| {
                let p = view::colors(ui);
                rail(ui, p, 62., size[1] - 51.);
                let rect = Rect::from_min_max(pos2(10., 247.), pos2(51., size[1] - 51.));
                view::show(ui, rect, slim(p, beside, false));
            });
        });
    }
    lists(studio, terminal);
    library::draw(studio);
    dialogs::draw(studio);
}

fn lists(studio: &Studio, base: Scene) {
    let size = [1440., 900.];
    let waiting = Scene {
        show: Filter::Waiting,
        ..base
    };
    let search = Scene {
        find: "release",
        chosen: "release",
        ..base
    };
    let none = Scene {
        find: "nothing here",
        ..base
    };
    let working = Scene {
        show: Filter::Working,
        ..base
    };
    let review = Scene {
        show: Filter::Review,
        ..base
    };
    studio.shot(desk("tree-list"), wide(size, base));
    let open = Scene {
        chosen: "friday",
        ..base
    };
    studio.shot(desk("tree-list-geni"), wide(size, open));
    studio.shot(desk("tree-list-working"), wide(size, working));
    studio.shot(desk("tree-list-waiting"), wide(size, waiting));
    studio.shot(desk("tree-list-review"), wide(size, review));
    studio.shot(desk("tree-list-search"), wide(size, search));
    studio.shot(desk("tree-list-none"), wide(size, none));
    studio.point(desk("tree-list-hover"), pos2(200., 387.), wide(size, base));
    let calm = Scene {
        chosen: "",
        phone: true,
        ..base
    };
    let small = [390., 844.];
    studio.shot(phone("tree-phone-list"), wide(small, calm));
    let waiting = Scene {
        show: Filter::Waiting,
        ..calm
    };
    studio.shot(phone("tree-phone-waiting"), wide(small, waiting));
    let none = Scene {
        find: "nothing here",
        ..calm
    };
    studio.shot(phone("tree-phone-none"), wide(small, none));
}
