//! Which agent reaches an account, with which tool, and what is in the way.
//! The Inbox, the calendar, Geni and the settings show it with these parts.
use crate::{
    theme::Palette,
    ui::{AgentMark, MenuItem, Symbol, menu},
    view::*,
};
use egui::{Response, Sense, Shape, Stroke, vec2};
use taffy::prelude::{AlignItems, auto, fr};
use togle_session::Service;

/// The way from a service of an account to the agent that uses it.
#[derive(Clone, PartialEq)]
pub struct Route {
    /// None while nobody has chosen one.
    pub agent: Option<Agent>,
    /// What the account is used for, such as "Email".
    pub service: String,
    /// The name of the tool, such as "Outlook Mail".
    pub tool: String,
    /// What the agent may do with it, such as "Read and send".
    pub access: String,
    pub issue: Option<Issue>,
}

/// An agent on its computer.
#[derive(Clone, PartialEq)]
pub struct Agent {
    pub mark: AgentMark,
    pub name: String,
    pub host: String,
}

/// What keeps an agent from the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// Its computer does not answer.
    Offline,
    /// It does not have the tool.
    Missing,
    /// The tool needs a new sign-in.
    Expired,
    /// The tool leads to another account.
    Identity,
    /// What its computer said about it.
    Said(String),
}

impl Issue {
    /// `host` is the computer of the agent.
    pub fn words(&self, host: &str) -> String {
        match self {
            Issue::Offline => format!("{host} is offline"),
            Issue::Missing => "Tool setup required".to_owned(),
            Issue::Expired => "Connection expired".to_owned(),
            Issue::Identity => "Profile or account changed".to_owned(),
            Issue::Said(words) => words.clone(),
        }
    }
}

impl Route {
    pub fn label(&self) -> String {
        match &self.agent {
            Some(agent) => format!("{} · {}", agent.name, agent.host),
            None => "Choose an agent".to_owned(),
        }
    }

    /// What is in the way, or else what the agent may do.
    pub fn standing(&self) -> String {
        let Some(agent) = &self.agent else {
            return "Choose an agent".to_owned();
        };
        match &self.issue {
            Some(issue) => issue.words(&agent.host),
            None => self.access.clone(),
        }
    }

    /// The agent is there and nothing is in its way.
    pub fn ready(&self) -> bool {
        self.agent.is_some() && self.issue.is_none()
    }

    /// What the settings of an agent list about it: names and values.
    pub fn facts(&self, profile: &str, actions: &[&str]) -> Vec<(String, String)> {
        let actions = if self.issue.is_some() {
            "Unavailable".to_owned()
        } else {
            actions.join(" · ")
        };
        [
            ("Profile", profile.to_owned()),
            ("Service", format!("{} MCP", self.tool)),
            ("Available actions", actions),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into()
    }
}

/// Email and calendar feed the scheduled briefing of their account.
fn feeds_briefing(service: Option<Service>) -> bool {
    matches!(service, Some(Service::Email | Service::Calendar))
}

/// What stands under the agent of an account.
pub fn agent_note(service: Option<Service>) -> (Symbol, String) {
    let mut words = "Geni asks this agent on its computer. You review each action.".to_owned();
    if feeds_briefing(service) {
        words.push_str(" Changing this agent pauses scheduled briefings.");
    }
    (Symbol::Shield, words)
}

/// The question before an agent leaves its account: `words`, and what happens
/// to the briefing.
pub fn unassign_question(words: &str, service: Option<Service>) -> String {
    let brief = if feeds_briefing(service) {
        " A scheduled briefing for this account pauses."
    } else {
        ""
    };
    format!("{words}{brief}")
}

/// What someone can do about an [`Issue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Shows the computer of the agent.
    Computer,
    /// Shows how to set the tool up. [`repair_agent`] is the page for it.
    Setup,
    /// Shows the agents of all computers.
    Agents,
}

fn mark_of<'a, A>(p: &'static Palette, route: &Route, size: f32) -> El<'a, A> {
    match &route.agent {
        Some(agent) => tool_mark(p, agent.mark, size),
        None => icon(Symbol::Terminal, size),
    }
}

/// `<AgentTag>`: names the agent beside what it brought. The caller says what
/// a press on it does. `compact` leaves its computer out.
pub fn agent_tag<'a, A>(p: &'static Palette, route: &Route, compact: bool) -> El<'a, A> {
    let label = route.label();
    let words = match &route.agent {
        Some(agent) if compact => agent.name.clone(),
        _ => label.clone(),
    };
    press(p)
        .font(12., 510)
        .line(1.35)
        .pad((4., 6.))
        .ink(p.muted)
        .nowrap()
        .hover(|skin| {
            skin.fill(p.tint).ink(p.accent);
        })
        .kid(match &route.agent {
            Some(agent) => tool_mark(p, agent.mark, 14.),
            None => icon(Symbol::Plug, 14.),
        })
        .kids([text(words), icon(Symbol::Chevron, 12.)])
        .tip(format!("{} · {label} · {} MCP", route.service, route.tool))
}

/// `<RouteLine>`: which agent and tool an action goes through. `confirm` is
/// for an action that it does only after someone said yes.
pub fn route_line<'a, A>(p: &'static Palette, route: &Route, confirm: bool) -> Option<El<'a, A>> {
    let standing = if confirm {
        "Confirm once for this action".to_owned()
    } else {
        route.standing()
    };
    let line = via(
        p,
        mark_of(p, route, 16.),
        route.label(),
        format!("{} MCP · {standing}", route.tool),
    );
    route.ready().then_some(line)
}

/// `<RouteLine>` of a change that this computer makes itself, without an
/// agent: the calendar and where it is changed from.
pub fn tool_line<'a, A>(p: &'static Palette, name: &str, detail: &str) -> El<'a, A> {
    let mark = icon(Symbol::Shield, 16.);
    via(p, mark, name.to_owned(), detail.to_owned())
}

/// `.via-line`.
fn via<'a, A>(p: &'static Palette, mark: El<'a, A>, name: String, detail: String) -> El<'a, A> {
    row()
        .gap(11.)
        .border(1., p.line)
        .pad(11.)
        .radius(10.)
        .fill(p.paper)
        .px(13.)
        .kid(mark)
        .kid(block().grow().kids([strong(p, name), small(p, detail)]))
}

/// `<FixAgent>`: the button that helps, or what to check by hand.
pub fn fix_agent<'a, A>(
    p: &'static Palette,
    route: &Route,
    fix: impl Fn(Fix) -> A,
) -> Option<El<'a, A>> {
    let agent = route.agent.as_ref()?;
    let (symbol, words, meant) = match route.issue.as_ref()? {
        Issue::Offline => (
            Symbol::Monitor,
            format!("Check {}", agent.host),
            Fix::Computer,
        ),
        Issue::Missing => (
            Symbol::Plug,
            format!("Set up in {}", agent.name),
            Fix::Setup,
        ),
        Issue::Expired => (
            Symbol::Plug,
            format!("Reconnect in {}", agent.name),
            Fix::Setup,
        ),
        Issue::Identity => {
            let words = "Check which account this agent can reach before continuing.";
            return Some(warning(p, words));
        }
        Issue::Said(_) => return None,
    };
    Some(btn_with(p, Look::Soft, symbol, words).on(fix(meant)))
}

/// `<AgentChoice>`: the list of the agents that reach the account, or its only
/// one. The caller shows the list with [`options`] at the key "agents".
pub fn agent_choice<'a, A>(
    p: &'static Palette,
    route: &Route,
    agents: &[String],
    chosen: Option<usize>,
    fix: impl Fn(Fix) -> A,
) -> El<'a, A> {
    let value = chosen.and_then(|chosen| agents.get(chosen)).cloned();
    let head = if agents.len() > 1 {
        let label = format!("{} agent", route.service);
        select(p, &label, value.unwrap_or_else(|| route.label())).id("agents")
    } else {
        row().kids([mark_of(p, route, 16.), strong(p, route.label())])
    };
    let ink = if route.issue.is_some() {
        p.warn
    } else {
        p.muted
    };
    let known = !route.tool.is_empty();
    block()
        .kid(head)
        .kid_if(known, || {
            small(p, format!("{} MCP · {}", route.tool, route.standing()))
                .ink(ink)
                .mt(6.)
        })
        .maybe(fix_agent(p, route, &fix).map(|el| el.mt(10.)))
        .kid_if(agents.is_empty(), || {
            btn(p, Look::Text, "Check agents on your computers")
                .mt(10.)
                .on(fix(Fix::Agents))
        })
}

/// What someone did in [`agent_route`] or [`repair_agent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteAction {
    Fix(Fix),
    /// One of the tools of the page, by its place.
    Tool(usize),
    /// Asks before the agent leaves the account.
    AskUnassign,
    /// Goes back from that question.
    Back,
    Unassign,
    /// Uses the chosen agent, or is done with the one that it has.
    Save,
    /// Opens the setup of the agent.
    Setup,
    /// Looks again whether the agent has its tools.
    Check,
    Close,
}

/// The agent for one service of an account.
pub struct AgentRoute {
    /// Such as "Work · Email agent".
    pub title: String,
    pub address: String,
    /// The agents that reach the account, as their list names them.
    pub agents: Vec<String>,
    pub chosen: Option<usize>,
    /// The way through the chosen agent.
    pub route: Route,
    pub facts: Vec<(String, String)>,
    /// What else someone can do with the agent now.
    pub tools: Vec<RouteTool>,
    pub notes: Vec<(Symbol, String)>,
    /// The account has an agent that can leave it.
    pub unassign: bool,
    /// The chosen agent is the one that the account has.
    pub saved: bool,
    /// The question before the agent leaves the account.
    pub question: Option<String>,
}

pub struct RouteTool {
    pub symbol: Symbol,
    pub words: String,
    pub enabled: bool,
}

/// `<AgentRoute>`. `app` is the width of the whole window.
pub fn agent_route<'a>(
    p: &'static Palette,
    page: &'a AgentRoute,
    app: f32,
) -> Dialog<'a, RouteAction> {
    let mut rows = rows(app).kid_if(!page.address.is_empty(), || strong(p, &page.address));
    let footer;
    if let Some(question) = &page.question {
        rows = rows.kid(para(question));
        footer = vec![
            btn(p, Look::Plain, "Back").on(RouteAction::Back),
            btn(p, Look::Danger, "Unassign agent").on(RouteAction::Unassign),
        ];
    } else {
        let tools = page.tools.iter().enumerate().map(|(index, tool)| {
            btn_with(p, Look::Soft, tool.symbol, &tool.words)
                .disabled(!tool.enabled)
                .on(RouteAction::Tool(index))
        });
        rows = rows
            .kid(agent_choice(
                p,
                &page.route,
                &page.agents,
                page.chosen,
                RouteAction::Fix,
            ))
            .kid_if(!page.facts.is_empty(), || facts(p, &page.facts, app))
            .kid_if(!page.tools.is_empty(), || row().wrap().kids(tools))
            .kids(
                page.notes
                    .iter()
                    .map(|(symbol, words)| note(p, *symbol, words)),
            )
            .kid_if(page.unassign, || {
                btn(p, Look::Quiet, "Unassign agent").on(RouteAction::AskUnassign)
            });
        let save = if page.saved { "Done" } else { "Use this agent" };
        footer = vec![
            btn(p, Look::Plain, "Cancel").on(RouteAction::Close),
            btn(p, Look::Primary, save)
                .disabled(!page.route.ready())
                .on(RouteAction::Save),
        ];
    }
    Dialog {
        title: page.title.clone(),
        width: 478.,
        body: rows,
        footer,
        close: RouteAction::Close,
    }
}

/// `.source-info`: names on the left, values on the right.
fn facts<'a, A>(p: &'static Palette, facts: &'a [(String, String)], app: f32) -> El<'a, A> {
    let (y, x) = if app <= 480. { (8., 12.) } else { (9., 18.) };
    grid([auto(), fr(1.)])
        .gaps(y, x)
        .align(AlignItems::BASELINE)
        .px(13.)
        .kids(
            facts
                .iter()
                .flat_map(|(name, value)| [text(name).ink(p.muted), strong(p, value)]),
        )
}

/// How to give an agent the tool that it misses.
pub struct RepairAgent {
    pub route: Route,
    /// The account that the tool should reach.
    pub account: String,
    pub heading: String,
    pub text: String,
    pub note: String,
    /// Someone was in the setup of the agent and can look again.
    pub opened: bool,
    /// The computer of the agent answers.
    pub online: bool,
}

impl RepairAgent {
    /// `opened` is after someone was in the setup of the agent.
    pub fn new(route: Route, account: impl Into<String>, online: bool, opened: bool) -> Self {
        let (name, host) = match &route.agent {
            Some(agent) => (agent.name.as_str(), agent.host.as_str()),
            None => ("the agent", "its computer"),
        };
        let tool = &route.tool;
        let (heading, text, note) = if opened {
            (
                "Agent setup".to_owned(),
                format!(
                    "In {name} on {host}, enable {tool} MCP for this profile and sign in to the account above. Return here to check its tools."
                ),
                "The agent keeps your credentials on its computer.",
            )
        } else {
            (
                route.standing(),
                format!(
                    "Geni will keep your request here. The connection belongs to {name} on {host}."
                ),
                "Your other agents and sessions keep running.",
            )
        };
        Self {
            account: account.into(),
            heading,
            text,
            note: note.to_owned(),
            opened,
            online,
            route,
        }
    }
}

/// `<RepairAgent>`. `app` is the width of the whole window.
pub fn repair_agent<'a>(
    p: &'static Palette,
    page: &'a RepairAgent,
    app: f32,
) -> Dialog<'a, RouteAction> {
    let (words, next) = match &page.route.agent {
        _ if page.opened => ("Recheck agent tools".to_owned(), RouteAction::Check),
        Some(agent) => (format!("Open {} setup", agent.name), RouteAction::Setup),
        None => ("Open agent setup".to_owned(), RouteAction::Setup),
    };
    let line = via(
        p,
        mark_of(p, &page.route, 22.),
        page.route.label(),
        page.account.clone(),
    );
    Dialog {
        title: format!("{} MCP", page.route.tool),
        width: 478.,
        body: rows(app).kids([
            line,
            h3(p, &page.heading),
            para(&page.text),
            note(p, Symbol::Shield, &page.note),
        ]),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(RouteAction::Close),
            btn(p, Look::Primary, words).disabled(!page.online).on(next),
        ],
        close: RouteAction::Close,
    }
}

/// `.rows` in a dialog. `app` is the width of the whole window.
pub fn rows<'a, A>(app: f32) -> El<'a, A> {
    col()
        .align(AlignItems::STRETCH)
        .gap(if app < 740. { 13. } else { 17. })
}

/// `p.note`: a quiet line with an icon.
pub fn note<'a, A>(p: &Palette, symbol: Symbol, words: impl Into<String>) -> El<'a, A> {
    flex()
        .align(AlignItems::START)
        .gap(9.)
        .px(12.5)
        .line(1.5)
        .ink(p.muted)
        .kids([icon(symbol, 17.).mt(2.), text(words).min_w(0.)])
}

/// `p.warning`.
pub fn warning<'a, A>(p: &Palette, words: impl Into<String>) -> El<'a, A> {
    text(words)
        .px(13.)
        .line(1.55)
        .pad(12.)
        .m((12., 0.))
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
}

/// A `select`: a box with what is chosen. [`options`] shows its list.
pub fn select<'a, A>(p: &'static Palette, label: &str, value: impl Into<String>) -> El<'a, A> {
    let value = value.into();
    // A browser draws this arrow itself, 5 before the edge of the box.
    let arrow = draw(8., 4., |painter, rect, ink| {
        let corner = [
            rect.left_top(),
            rect.center_top() + vec2(0., 4.),
            rect.right_top(),
        ];
        painter.add(Shape::line(corner.into(), Stroke::new(2_f32, ink)));
    });
    row()
        .gap(0.)
        .wide()
        .border(1., p.border)
        .radius(8.)
        .pad((9., 22., 9., 10.))
        .fill(p.raised)
        .ink(p.ink)
        .px(13.)
        .line_px(16.)
        .label(format!("{label}: {value}"))
        .like_select()
        .sense(Sense::click())
        .kids([
            text(value).ellipsis().grow(),
            arrow.at(None, Some(4.), None, None),
        ])
}

/// The list below a [`select`] or a [`choice`], with a tick at what is chosen.
/// Call it in every frame with [`Seen::answer`]. It returns what someone took.
pub fn options<T: Clone + PartialEq>(
    opener: &Response,
    value: Option<&T>,
    options: impl IntoIterator<Item = (T, String)>,
) -> Option<T> {
    let taken = menu(opener, |ui| {
        let mut taken = None;
        for (option, words) in options {
            let on = value == Some(&option);
            if MenuItem::new(&words).checked(on).show(ui, true) {
                taken = Some(option);
            }
        }
        taken
    });
    taken.flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ui::Density, ui::probe::Probe, view};
    use egui::{Context, Id, Pos2, RawInput, Rect, Ui};

    fn route(issue: Option<Issue>) -> Route {
        Route {
            agent: Some(Agent {
                mark: AgentMark::of("codex", "Codex"),
                name: "Codex".to_owned(),
                host: "Studio PC".to_owned(),
            }),
            service: "Email".to_owned(),
            tool: "Outlook Mail".to_owned(),
            access: "Read only".to_owned(),
            issue,
        }
    }

    fn page(route: Route) -> AgentRoute {
        AgentRoute {
            title: "Work · Email agent".to_owned(),
            address: "alex@northstar.example".to_owned(),
            agents: vec!["Codex · Studio PC".to_owned(), "Codex · VEGA".to_owned()],
            chosen: Some(0),
            facts: route.facts("work-codex", &["read"]),
            route,
            tools: vec![RouteTool {
                symbol: Symbol::Refresh,
                words: "Check now".to_owned(),
                enabled: true,
            }],
            notes: Vec::new(),
            unassign: true,
            saved: true,
            question: None,
        }
    }

    fn draw(ui: &mut Ui, page: &AgentRoute) -> Vec<RouteAction> {
        let shown = agent_route(view::colors(ui), page, 390.);
        dialog(ui.ctx(), Id::new("agent"), true, shown).actions
    }

    fn press_on(page: &AgentRoute, label: &str) -> Vec<RouteAction> {
        let mut probe = Probe::new(Density::Touch);
        let mut done = Vec::new();
        probe.show(|ui| done.extend(draw(ui, page)));
        probe.press(label, |ui| done.extend(draw(ui, page)));
        done
    }

    #[test]
    fn a_select_shows_its_arrow_inside_its_box() {
        let ctx = Context::default();
        crate::theme::apply_desktop(&ctx);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(200., 200.));
        let input = RawInput {
            screen_rect: Some(area),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            view::page(ctx, |ui| {
                let p = view::colors(ui);
                let list = select::<()>(p, "Agent", "Codex");
                view::show(ui, area, block().pad(20.).kid(block().kid(list)));
            });
        });
        let arrow = out.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Path(path) => Some(path.points.clone()),
            _ => None,
        });
        let corners = [(167., 36.), (171., 40.), (175., 36.)];
        assert_eq!(arrow.unwrap(), corners.map(|(x, y)| Pos2::new(x, y)));
    }

    #[test]
    fn a_route_says_what_is_in_the_way_and_offers_what_helps() {
        let ready = route(None);
        assert_eq!(ready.label(), "Codex · Studio PC");
        assert_eq!(ready.standing(), "Read only");
        assert!(ready.ready());
        for (issue, words, fix) in [
            (Issue::Offline, "Studio PC is offline", "Check Studio PC"),
            (Issue::Missing, "Tool setup required", "Set up in Codex"),
            (Issue::Expired, "Connection expired", "Reconnect in Codex"),
        ] {
            let page = page(route(Some(issue.clone())));
            assert_eq!(page.route.standing(), words);
            assert!(!page.route.ready());
            let meant = match issue {
                Issue::Offline => Fix::Computer,
                _ => Fix::Setup,
            };
            assert_eq!(press_on(&page, fix), [RouteAction::Fix(meant)]);
        }
        let nobody = Route {
            agent: None,
            ..route(None)
        };
        assert_eq!(nobody.label(), "Choose an agent");
        assert!(!nobody.ready());
    }

    #[test]
    fn only_what_a_briefing_reads_says_that_it_pauses() {
        for (service, pauses) in [
            (Service::Email, true),
            (Service::Calendar, true),
            (Service::Slack, false),
        ] {
            let (_, note) = agent_note(Some(service));
            assert!(note.starts_with("Geni asks this agent on its computer."));
            assert_eq!(note.contains("briefings"), pauses);
            let question = unassign_question("It stops checking.", Some(service));
            assert_eq!(question.contains("briefing"), pauses, "{question}");
        }
    }

    #[test]
    fn an_agent_leaves_its_account_only_after_the_question() {
        let mut page = page(route(None));
        assert_eq!(press_on(&page, "Check now"), [RouteAction::Tool(0)]);
        assert_eq!(
            press_on(&page, "Unassign agent"),
            [RouteAction::AskUnassign]
        );
        page.question = Some("Remove this agent?".to_owned());
        assert_eq!(press_on(&page, "Back"), [RouteAction::Back]);
        assert_eq!(press_on(&page, "Unassign agent"), [RouteAction::Unassign]);
    }

    #[test]
    fn an_agent_that_cannot_work_is_not_taken() {
        let blocked = page(route(Some(Issue::Expired)));
        let mut probe = Probe::new(Density::Touch);
        probe.show(|ui| assert!(draw(ui, &blocked).is_empty()));
        assert!(probe.says("Done") && !probe.offers("Done"));
        assert_eq!(press_on(&page(route(None)), "Done"), [RouteAction::Save]);
    }
}
