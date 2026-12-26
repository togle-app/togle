//! The agents of another computer and their profiles. The computer installs
//! an agent, signs it in and keeps a new profile when someone asks for it here.
use super::form::*;
use crate::{
    pages::route::warning,
    ui::AgentMark,
    view::{Look, *},
};
use egui::{Context, Id};
use taffy::prelude::AlignItems;

pub struct Profiles {
    pub computer: String,
    pub agents: Vec<Agent>,
    pub sign_in: Option<SignIn>,
    /// The agents that take a new profile.
    pub kinds: Choices,
    pub name: String,
    pub problem: Option<String>,
    /// The computer has not answered yet.
    pub waits: bool,
}

pub struct Agent {
    pub mark: AgentMark,
    pub name: String,
    /// "Installed", or how far the installation is.
    pub state: String,
    /// The computer can install it now.
    pub installs: bool,
    pub problem: Option<String>,
    pub profiles: Vec<Profile>,
}

pub struct Profile {
    pub name: String,
    /// Someone can sign it in from here.
    pub signs_in: bool,
}

/// A sign-in that someone confirms in the browser.
pub struct SignIn {
    /// "Codex · Work".
    pub profile: String,
    pub words: String,
    pub code: Option<String>,
    /// It still waits, and can be called off.
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProfilesAction {
    Install(usize),
    SignIn(usize, usize),
    Copy,
    /// Opens the page that takes the code.
    Visit,
    CallOff,
    Kind(usize),
    Add,
    Close,
}

pub fn id() -> Id {
    Id::new("agent-profiles")
}

/// Where the name of a new profile is written.
pub fn name() -> Id {
    id().with("name")
}

fn sign_in<'a>(form: Fields, one: &SignIn) -> El<'a, ProfilesAction> {
    let p = form.p;
    let code = one.code.as_ref().map(|code| {
        row()
            .mt(9.)
            .kid(strong(p, code).tabular().px(18.).grow())
            .kid(btn(p, Look::Outline, "Copy code").on(ProfilesAction::Copy))
    });
    let known = code.is_some();
    form.review()
        .kids([form.quiet(&one.profile), para(&one.words).m(0.)])
        .maybe(code)
        .kid_if(one.waits, || {
            row()
                .wrap()
                .mt(9.)
                .kid_if(known, || {
                    btn(p, Look::Outline, "Continue in ChatGPT").on(ProfilesAction::Visit)
                })
                .kid(btn(p, Look::Plain, "Cancel sign-in").on(ProfilesAction::CallOff))
        })
}

fn agent<'a>(form: Fields, index: usize, one: &Agent, free: bool) -> El<'a, ProfilesAction> {
    let p = form.p;
    let install = format!("Install {}", one.name);
    let head = row()
        .kid(tool_mark(p, one.mark, 20.))
        .kid(
            col()
                .align(AlignItems::STRETCH)
                .grow()
                .kids([strong(p, &one.name).px(13.), small(p, &one.state)]),
        )
        .kid_if(one.installs, || {
            btn(p, Look::Soft, "Install")
                .label(install)
                .disabled(!free)
                .on(ProfilesAction::Install(index))
        });
    let profiles = one.profiles.iter().enumerate().map(|(at, profile)| {
        let label = format!("Sign in to {}", profile.name);
        row()
            .min_h(38.)
            .pad((0., 0., 0., 28.))
            .kid(text(&profile.name).px(13.).ellipsis().grow())
            .kid_if(profile.signs_in, || {
                btn(p, Look::Text, "Sign in")
                    .label(label)
                    .disabled(!free)
                    .on(ProfilesAction::SignIn(index, at))
            })
    });
    col()
        .align(AlignItems::STRETCH)
        .gap(5.)
        .pad((10., 12.))
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        .kid(head)
        .maybe(one.problem.as_ref().map(|words| warning(p, words).m(0.)))
        .kids(profiles)
}

pub fn dialog(form: Fields, page: &mut Profiles) -> Dialog<'_, ProfilesAction> {
    let p = form.p;
    let free = !page.waits;
    let named = !page.name.trim().is_empty();
    let agents = page.agents.iter().enumerate();
    let mut rows = form
        .rows()
        .maybe(page.sign_in.as_ref().map(|one| sign_in(form, one)))
        .maybe(page.problem.as_ref().map(|words| warning(p, words).m(0.)))
        .kids(agents.map(|(index, one)| agent(form, index, one, free)));
    if !page.kinds.options.is_empty() {
        let new = row().kids([
            form.input(name(), "Name of the new profile", &mut page.name, "Work 2")
                .grow(),
            btn(p, Look::Soft, "Add")
                .label("Add profile")
                .disabled(!named || !free)
                .on(ProfilesAction::Add),
        ]);
        rows = rows.kids([
            form.list("kind", "New profile for", &page.kinds),
            titled(p, "Profile name", new, None),
        ]);
    }
    Dialog {
        title: format!("Agents on {}", page.computer),
        width: 478.,
        body: rows,
        footer: vec![btn(p, Look::Primary, "Done").on(ProfilesAction::Close)],
        close: ProfilesAction::Close,
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Profiles) -> Vec<ProfilesAction> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, name());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    if let Some(Took::One(kind)) = page.kinds.pick(seen.answer("kind")) {
        seen.actions.push(ProfilesAction::Kind(kind));
    }
    if entered && !page.name.trim().is_empty() && !page.waits {
        seen.actions.push(ProfilesAction::Add);
    }
    seen.actions
}
