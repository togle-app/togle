//! What the page says before an agent reads the accounts.
use super::*;
use crate::pages::recover::{self, Recovery};
use egui::{Mesh, Painter, Pos2, Shape, Stroke, Vec2, pos2, vec2};

/// `<Connect>`: no agent can read an account now.
pub struct Connect {
    /// What there is to connect, such as "inbox" or "Slack".
    pub what: String,
    /// What keeps the one agent from its account.
    pub why: Option<String>,
    /// The words of the list, which stands beside the page.
    pub list: (String, String),
    /// The failed checks that keep the accounts away, with their buttons.
    pub recover: Vec<Recovery>,
}

/// `.empty` beside the list, or in its place where only one of them fits.
pub(super) fn connect<'a>(p: &'static Palette, page: &'a Connect, room: Room) -> Part<'a> {
    if !page.recover.is_empty() {
        return failed(p, page);
    }
    if room.phone {
        return empty(
            p,
            icon(Symbol::Lock, 29.),
            &format!("No shared {}", page.what),
            "Check the connection and phone access on your desktop.",
        )
        .kid(btn(p, Look::Soft, "Shared connections").on(InboxAction::Connections));
    }
    let why = page.why.as_deref();
    let words = why.unwrap_or("Choose an account to use with Geni across your devices.");
    empty(p, orb(52.), &format!("Connect your {}", page.what), words).kids([
        btn_of(
            p,
            Look::Primary,
            [text("Find with Geni"), icon(Symbol::ArrowRight, 17.)],
        )
        .mt(8.)
        .on(InboxAction::Find),
        btn(p, Look::Text, "Manage connections").on(InboxAction::Connections),
    ])
}

/// The accounts have agents, and their last checks did not reach them.
fn failed<'a>(p: &'static Palette, page: &'a Connect) -> Part<'a> {
    let mut what = page.what.chars();
    let first = what.next().into_iter().flat_map(char::to_uppercase);
    let (symbol, title, words) = match recover::waiting(&page.recover) {
        Some(one) => (Symbol::Mail, one.title.to_owned(), one.page),
        None => (
            Symbol::Alert,
            format!("{} unavailable", first.chain(what).collect::<String>()),
            recover::behind(&page.recover),
        ),
    };
    let cards = page.recover.iter().map(|one| {
        recover::card(p, one, InboxAction::Recover)
            .css(|css| css.align_self = Some(AlignSelf::STRETCH))
            .text_align(Align::Min)
    });
    empty(p, icon(symbol, 29.), &title, words)
        .kids(cards)
        .kid(btn(p, Look::Text, "Manage connections").on(InboxAction::Connections))
}

/// The whole page before any account has an agent.
pub struct Start {
    pub accounts: Vec<StartAccount>,
    /// It shows on a phone, where Geni has no button of its own.
    pub phone: bool,
    pub narrow: bool,
    /// The width of the whole window.
    pub app: f32,
    /// Geni shows the conversation about everything in the Inbox.
    pub managing: bool,
}

/// An account and the agents that can read it.
pub struct StartAccount {
    pub name: String,
    pub address: String,
    /// What can read it.
    pub tools: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAction {
    Settings,
    /// Opens Geni on everything in the Inbox.
    Manage,
    Geni,
    /// One of the accounts, by its place.
    Account(usize),
    /// Someone wants to say what they need in their own words.
    Ask,
    /// Goes to the terminals without an agent for the accounts.
    Skip,
}

/// `.starter`.
pub fn start<'a>(p: &'static Palette, page: &'a Start) -> El<'a, StartAction> {
    let sides = clamp(17., 0.037 * page.app, 40.);
    let top = row()
        .kid(h1(p, "Inbox").grow())
        .kid(super::list::manage_area(
            p,
            page.managing,
            StartAction::Manage,
        ))
        .kid(
            btn_icon(p, Look::Plain, Symbol::Settings, 16., "Manage connections")
                .on(StartAction::Settings),
        )
        .kid_if(page.phone, || mobile_geni(p).on(StartAction::Geni));
    let accounts = page
        .accounts
        .iter()
        .enumerate()
        .map(|(index, one)| account(p, one, page).on(StartAction::Account(index)));
    let skip = btn_with(
        p,
        Look::Quiet,
        Symbol::Terminal,
        "Skip setup and open a terminal",
    )
    .on(StartAction::Skip);
    let welcome = col()
        .align(AlignItems::CENTER)
        .wide()
        .max_w(394.)
        .css(|css| css.margin = taffy::geometry::Rect::auto())
        .pad((14., 0., 34.))
        .text_align(Align::Center)
        .kids([
            orbit(p),
            h2(p, "Connect your inbox")
                .px(clamp(24., 0.042 * page.app, 30.))
                .spacing(-0.85)
                .words(if page.narrow {
                    Wrap::Balance
                } else {
                    Wrap::Pretty
                }),
            text("Choose an account to add email, Slack, Jira and your calendar.")
                .px(14.)
                .line(1.55)
                .ink(p.muted)
                .words(Wrap::Balance)
                .max_w(354.)
                .m((12., 0., 25.)),
        ])
        .kids(accounts)
        .kids([
            btn_with(
                p,
                Look::Text,
                Symbol::GeniSpark,
                "Ask Geni in your own words",
            )
            .mt(5.)
            .on(StartAction::Ask),
            flex()
                .wide()
                .justify(JustifyContent::CENTER)
                .mt(23.)
                .pad((15., 0., 0.))
                .border_t(1., p.line)
                .kid(skip),
        ]);
    col()
        .align(AlignItems::STRETCH)
        .scroll()
        .id("inbox-start")
        .pad((20., sides))
        .fill(p.paper)
        .wash(Wash::Radial {
            center: [0.5, 0.38],
            radius: [0.55, 0.58],
            from: p.tint.gamma_multiply(0.49),
            to: Color32::TRANSPARENT,
        })
        .kids([top, welcome])
}

/// `.starter-account`.
fn account<'a>(p: &'static Palette, one: &'a StartAccount, page: &Start) -> El<'a, StartAction> {
    let pad = if page.narrow { (12., 14.) } else { (14., 17.) };
    press(p)
        .wide()
        .min_h(72.)
        .mb(10.)
        .gap(15.)
        .pad(pad)
        .radius(14.)
        .border(1., p.border)
        .fill(p.raised)
        .px(14.)
        .hover(|skin| {
            skin.fill(p.tint).edge(p.accent);
        })
        .kids([
            block()
                .grow()
                .text_align(Align::Min)
                .kid(strong(p, &one.name).px(14.))
                .kid_if(!one.address.is_empty(), || small(p, &one.address).mt(3.))
                .kid_if(!one.tools.is_empty(), || {
                    small(p, one.tools.join(" · ")).mt(4.)
                }),
            icon(Symbol::Right, 15.),
        ])
}

/// `.welcome-orb`: Geni between an account's mail and its calendar.
fn orbit<'a>(p: &'static Palette) -> El<'a, StartAction> {
    let ring = draw(194., 59., move |painter, rect, _| {
        // A browser draws the line inside the box, which it then turns.
        let (half, turn) = (rect.size() / 2. - vec2(0.5, 0.5), -13_f32.to_radians());
        let points = (0..128).map(|step| {
            let angle = step as f32 / 128. * std::f32::consts::TAU;
            let at = vec2(half.x * angle.cos(), half.y * angle.sin());
            rect.center() + turned(at, turn)
        });
        painter.add(Shape::closed_line(
            points.collect(),
            Stroke::new(1_f32, p.accent_line),
        ));
    });
    let light = draw(78., 78., |painter, rect, _| glow(painter, rect.center()));
    let geni = block().square(78.).fixed().kids([
        light.at(Some(0.), None, None, Some(0.)),
        // It lies over what has a place of its own.
        orb(78.).z(0),
    ]);
    flex()
        .center()
        .gap(21.)
        .mb(24.)
        .kid(ring.at(Some(9.), None, None, Some(0.)))
        .kids([
            tile(p, Symbol::Mail, 12., -12.).z(0),
            geni.z(0),
            tile(p, Symbol::Calendar2, -12., 12.).z(0),
        ])
}

/// `box-shadow: 0 0 51px #667bff55` of Geni. A browser leaves out the part
/// below the box itself, so the light starts at a circle around the orb.
fn glow(painter: &Painter, center: Pos2) {
    /// What is left of the light at the circle and each 7 points further.
    const LEFT: [f32; 12] = [
        0.36, 0.274, 0.198, 0.136, 0.087, 0.053, 0.03, 0.016, 0.008, 0.004, 0.002, 0.,
    ];
    const STEPS: u32 = 96;
    let light = Color32::from_rgb(0x66, 0x7b, 0xff);
    let rings = LEFT.into_iter().enumerate();
    let rings = rings.map(|(ring, left)| (39.5 + 7. * ring as f32, left));
    let mut mesh = Mesh::default();
    for (radius, left) in std::iter::once((38.5, 0.)).chain(rings) {
        let color = veil(light, (85. * left).round() as u8);
        for step in 0..=STEPS {
            let angle = step as f32 / STEPS as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(center + radius * Vec2::angled(angle), color);
        }
    }
    for ring in 0..LEFT.len() as u32 {
        for step in 0..STEPS {
            let at = ring * (STEPS + 1) + step;
            mesh.add_triangle(at, at + 1, at + STEPS + 1);
            mesh.add_triangle(at + 1, at + STEPS + 1, at + STEPS + 2);
        }
    }
    painter.add(mesh);
}

fn turned(at: egui::Vec2, angle: f32) -> egui::Vec2 {
    let (sin, cos) = angle.sin_cos();
    vec2(at.x * cos - at.y * sin, at.x * sin + at.y * cos)
}

/// An icon on a small sheet that is moved and turned.
fn tile<'a>(p: &'static Palette, symbol: Symbol, down: f32, degrees: f32) -> El<'a, StartAction> {
    draw(37., 37., move |painter, rect, _| {
        let angle = degrees.to_radians();
        let rect = rect.translate(vec2(0., down));
        let outline = |inside: f32| {
            let half = 18.5 - inside;
            let round = 12. - inside;
            let corners = [
                (1., 1., 0.),
                (-1., 1., 90.),
                (-1., -1., 180.),
                (1., -1., 270.),
            ];
            let points = corners
                .into_iter()
                .flat_map(move |(x, y, from): (f32, f32, f32)| {
                    let middle = vec2(x, y) * (half - round);
                    (0..=12).map(move |step| {
                        let at = (from + step as f32 * 7.5).to_radians();
                        middle + round * vec2(at.cos(), at.sin())
                    })
                });
            points
                .map(|at| rect.center() + turned(at, angle))
                .collect::<Vec<_>>()
        };
        painter.add(Shape::convex_polygon(
            outline(0.5),
            p.raised,
            Stroke::new(1_f32, p.accent_line),
        ));
        let inner =
            egui::Rect::from_center_size(pos2(rect.center().x, rect.center().y), vec2(17., 17.));
        symbol.paint_turned(painter, inner, p.accent, angle);
    })
}
