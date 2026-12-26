//! `<AccountAgent>`: one agent for the tools of an account.
use crate::{
    pages::{
        route::{note, rows},
        setup::{AgentPlan, SetupAction, account_plan},
    },
    theme::Palette,
    ui::Symbol,
    view::{Dialog, Look, btn, para, small, strong},
};

/// What the dialog shows. The caller shows the list of agents at the key
/// "agent".
pub struct AccountAgent {
    pub account: String,
    /// Where the account is, when an agent knows it.
    pub address: String,
    pub plan: AgentPlan,
    /// The name of the chosen agent, such as "Codex".
    pub agent: String,
    /// What the computer still does for it.
    pub says: Option<&'static str>,
    pub problem: Option<String>,
    /// The plan can be used as it is.
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountAction {
    Plan(SetupAction),
    Use,
    /// Goes back to the connected tools.
    Back,
    Close,
}

const PLAN: &str = "The selected tools use this agent’s MCP connections. Unchecked tools keep their current settings.";
const REVIEW: &str = "You review each outgoing message and calendar change.";

pub fn account_agent<'a>(
    p: &'static Palette,
    page: AccountAgent,
    app: f32,
) -> Dialog<'a, AccountAction> {
    let plan = account_plan(p, page.plan).map(AccountAction::Plan);
    let body = rows(app)
        .kid_if(!page.address.is_empty(), || strong(p, page.address))
        .kids([plan, para(PLAN), note(p, Symbol::Shield, REVIEW)])
        .maybe(page.says.map(|words| small(p, words)))
        .maybe(page.problem.map(|words| small(p, words).ink(p.bad)));
    Dialog {
        title: format!("{} connections", page.account),
        width: 478.,
        body,
        footer: vec![
            btn(p, Look::Plain, "Back").on(AccountAction::Back),
            btn(p, Look::Primary, format!("Use {}", page.agent))
                .disabled(!page.ready)
                .on(AccountAction::Use),
        ],
        close: AccountAction::Close,
    }
}
