//! Choose the execution host independently from the computer answering Geni.
//! This stage can open a draft. It never submits or moves work.
use super::{Local, Report, Status};
use crate::{
    pages::{choices::option, tree::form::Fields},
    ui::Symbol,
    view::{self, Dialog, El, Look, block, btn, para, small, strong},
};
use egui::{Context, Id};
use taffy::prelude::AlignItems;
use togle_session::{
    checks::Worker,
    geni_workspace::HostPreference,
    schedules::{
        Setup,
        agent::{self, Assignment, Place},
        chat,
    },
};

#[derive(Clone)]
pub(super) struct Origin {
    pub name: String,
    device: String,
    preference: Option<HostPreference>,
}

impl Origin {
    pub(super) fn from_prompt(device: &str, name: &str, mut text: String) -> (Self, String) {
        let mut preference = None;
        if let Some((prompt, host)) = chat::targeted_task(&text) {
            preference = Some(host);
            text = prompt.to_owned();
        }
        (
            Self {
                name: name.into(),
                device: device.into(),
                preference,
            },
            text,
        )
    }
    pub(super) fn allows(&self, device: &str, name: &str, server: bool) -> bool {
        self.preference
            .as_ref()
            .is_none_or(|host| host.matches(name, server, self.device == device))
    }
}

/// New work as the person wrote it. It may name the agent.
#[derive(Clone, Copy)]
pub(super) struct Job<'a> {
    pub origin: Option<&'a Origin>,
    pub text: &'a str,
}

impl Job<'_> {
    /// Absent when this computer has no agent with the requested name.
    pub(super) fn assign<'a>(
        self,
        (device, name, server): (&str, &str, bool),
        agents: impl Iterator<Item = &'a str>,
    ) -> Option<Assignment> {
        let place = Place {
            name,
            server,
            runs_geni: self.origin.is_some_and(|origin| origin.device == device),
        };
        agent::assign(self.text, place, agents)
    }
}

pub(super) fn names(offer: &Setup) -> impl Iterator<Item = &str> {
    offer.workers.iter().map(|worker| worker.name.as_str())
}

/// The only free agent among those that the work may use.
pub(super) fn only_ready<'a>(offer: &'a Setup, agents: &[usize]) -> Option<&'a Worker> {
    let mut ready = free(offer, agents);
    let worker = ready.next()?;
    ready.next().is_none().then_some(worker)
}

fn free<'a>(offer: &'a Setup, agents: &[usize]) -> impl Iterator<Item = &'a Worker> {
    agents
        .iter()
        .filter_map(|index| offer.workers.get(*index))
        .filter(|worker| worker.automatic && !offer.reading)
}

#[derive(Clone, Copy)]
struct Destination<'a> {
    device: &'a str,
    name: &'a str,
    server: bool,
    ready: bool,
    offer: &'a Setup,
}

impl Destination<'_> {
    fn caption(self) -> &'static str {
        match (
            self.ready,
            self.server,
            self.offer.reading || self.offer.can_refresh,
        ) {
            (true, true, _) => "Recommended · VPS",
            (true, false, _) => "Computer",
            (_, true, true) => "VPS · Checking allowance…",
            (_, false, true) => "Computer · Checking allowance…",
            (_, true, false) => "VPS · No available agent",
            (_, false, false) => "Computer · No available agent",
        }
    }
}

fn destinations<'a>(
    reports: &[Report<'a>],
    selected: Option<&str>,
    job: Job<'_>,
) -> Vec<Destination<'a>> {
    let mut options: Vec<_> = reports
        .iter()
        .filter(|r| selected.is_none_or(|target| target == r.device))
        .filter(|r| {
            job.origin
                .is_none_or(|o| o.allows(r.device, r.name, r.server))
        })
        .filter_map(|r| {
            let offer = r.schedule_setup?;
            let work = job.assign((r.device, r.name, r.server), names(offer))?;
            Some(Destination {
                device: r.device,
                name: r.name,
                server: r.server,
                ready: free(offer, &work.agents).next().is_some(),
                offer,
            })
        })
        .collect();
    options.sort_by_key(|d| (!d.ready, !d.server, d.name, d.device));
    options
}

fn local_option<'a>(
    feeds: &'a Status<'_>,
    selected: Option<&str>,
    job: Job<'_>,
) -> Option<&'a Local<'a>> {
    feeds.local.as_ref().filter(|local| {
        let agents = local.agents.iter().map(String::as_str);
        selected.is_none()
            && job
                .origin
                .is_none_or(|o| o.allows("", "This computer", false))
            && job.assign(("", local.name, false), agents).is_some()
    })
}

pub(super) enum Decision<'a> {
    Pending,
    Cancel,
    Local,
    Remote(&'a str, &'a Setup),
}

pub(super) fn choose<'a>(
    ctx: &Context,
    reports: &[Report<'a>],
    feeds: &Status<'_>,
    selected: Option<&str>,
    job: Job<'_>,
) -> Decision<'a> {
    let offers = destinations(reports, selected, job);
    let local = local_option(feeds, selected, job);
    let checking = selected.is_none() && feeds.checking;
    let requested = job.origin.and_then(|o| o.preference.as_ref());
    let named = agent::is_named(job.text);
    if !checking {
        if let [only] = offers.as_slice()
            && local.is_none()
        {
            return Decision::Remote(only.device, only.offer);
        }
        if offers.is_empty()
            && local.is_some_and(|l| {
                l.ready && ((l.alone && reports.is_empty()) || requested.is_some() || named)
            })
        {
            return Decision::Local;
        }
    }
    let form = Fields::new(ctx);
    let p = form.p;
    let id = Id::new((
        "schedule-host",
        selected,
        requested.map(HostPreference::label),
    ));
    let mut about = Vec::new();
    if let Some(origin) = job.origin {
        let words = format!("Geni runs on {}. Choose where the job runs.", origin.name);
        about.push(small(p, words));
    }
    if let Some(host) = requested {
        about.push(para(format!("Requested computer · {}", host.label())));
    }
    if checking {
        let words = "Checking the group for available computers and servers…";
        about.push(small(p, words));
    } else if offers.is_empty() && (requested.is_none() || local.is_none()) {
        about.push(para(if named {
            "No available computer has that agent. Check its name in Sessions or cancel."
        } else if requested.is_some() {
            "The requested computer isn’t available for scheduling. Check its name and connection, or cancel and choose another one."
        } else {
            "Waiting for a computer that allows scheduling."
        }));
        about.push(small(p, "On the computer, open Settings → Devices & access. For this device, turn on Share project tasks, Allow scheduled jobs and Schedule new tasks."));
    }
    let missing = offers
        .iter()
        .any(|option| !option.ready && !option.offer.reading && !option.offer.can_refresh);
    let mut rows: Vec<_> = offers
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            let symbol = if choice.server {
                Symbol::Server
            } else {
                Symbol::Monitor
            };
            let title = format!("{} · {}", choice.name, choice.offer.folder);
            let detail = format!("{} · {}", choice.caption(), choice.offer.timezone);
            place(form, symbol, &title, &detail).on(Press::Remote(index))
        })
        .collect();
    if let Some(local) = local {
        let detail = format!("Local · {}", local.timezone);
        let row = place(form, Symbol::Monitor, "This computer", &detail);
        rows.push(row.disabled(!local.ready).on(Press::Local));
        if !local.ready {
            let words = "Connect an agent on this computer to schedule here.";
            rows.push(small(p, words));
        }
    }
    if missing {
        rows.push(small(p, "Scheduling needs an idle subscription profile with available allowance. Service checks reserve their own profiles."));
    }
    let dialog = Dialog {
        title: "Choose a computer".into(),
        width: 478.,
        body: form
            .rows()
            .kid_if(!about.is_empty(), || below(about))
            .kid_if(!rows.is_empty(), || below(rows)),
        footer: vec![btn(p, Look::Plain, "Cancel").on(Press::Cancel)],
        close: Press::Cancel,
    };
    let seen = view::dialog(ctx, id, form.narrow, dialog);
    match seen.actions.first() {
        Some(Press::Cancel) => Decision::Cancel,
        Some(Press::Local) => Decision::Local,
        Some(Press::Remote(index)) => offers.get(*index).map_or(Decision::Pending, |choice| {
            Decision::Remote(choice.device, choice.offer)
        }),
        None => Decision::Pending,
    }
}

enum Press {
    Remote(usize),
    Local,
    Cancel,
}

/// Rows that belong together, one below the other.
fn below(rows: Vec<El<'_, Press>>) -> El<'_, Press> {
    view::col().align(AlignItems::STRETCH).gap(8.).kids(rows)
}

/// A computer, with what someone has to know before they choose it.
fn place(form: Fields, symbol: Symbol, title: &str, detail: &str) -> El<'static, Press> {
    let p = form.p;
    let words = block()
        .min_w(0.)
        .kids([strong(p, title), small(p, detail).mt(1.)]);
    option(p, symbol, words).label(format!("{title} · {detail}"))
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{offer, report};
    use super::*;

    #[test]
    fn an_explicit_target_cannot_be_replaced_by_any_other_offer() {
        let setup = offer();
        let pc = report(&setup);
        let server = Report {
            device: "vps",
            server: true,
            name: "VEGA",
            ..pc
        };
        let remote = [pc, server];
        let feeds = Status {
            saving: false,
            checking: false,
            error: None,
            local: Some(Local {
                name: "Laptop",
                agents: vec!["Team · Codex".into()],
                ready: true,
                alone: true,
                timezone: "Europe/Berlin",
            }),
        };
        for (source, request, matches, local) in [
            ("", "VEGA", Some("vps"), false),
            ("", "my VPS", Some("vps"), false),
            ("", "missing VPS", None, false),
            ("", "this computer", None, true),
            ("desktop", "this computer", Some("desktop"), false),
            ("vps", "this computer", Some("vps"), false),
            ("vps", "Computer", Some("desktop"), false),
        ] {
            let (origin, text) = Origin::from_prompt(
                source,
                "Geni host",
                format!("  Review builds daily at 9 on {request}.  "),
            );
            assert_eq!(text, "Review builds daily at 9");
            let job = Job {
                origin: Some(&origin),
                text: "Review builds",
            };
            let options = destinations(&remote, None, job);
            assert_eq!(options.first().map(|d| d.device), matches);
            assert!(options.len() <= 1);
            assert_eq!(local_option(&feeds, None, job).is_some(), local);
            if matches == Some("vps") {
                assert!(destinations(&[pc], None, job).is_empty());
            }
        }
        // An agent's name leaves only the computers that have it.
        for (text, matches, local) in [
            (
                "Ask Planning to review builds",
                vec!["vps", "desktop"],
                false,
            ),
            ("Ask Codex to review builds", vec![], true),
            (
                "Use Planning on my VPS to review builds",
                vec!["vps"],
                false,
            ),
            ("Ask Hermes to review builds", vec![], false),
        ] {
            let job = Job { origin: None, text };
            let options = destinations(&remote, None, job);
            let found = options.iter().map(|d| d.device).collect::<Vec<_>>();
            assert_eq!(found, matches, "{text}");
            assert_eq!(local_option(&feeds, None, job).is_some(), local, "{text}");
        }
    }
    #[test]
    fn eligible_servers_are_recommended_only_for_unassigned_work() {
        let pc = offer();
        let desktop = report(&pc);
        for (reading, automatic, preferred) in [
            (false, true, "server"),
            (true, true, "desktop"),
            (false, false, "desktop"),
        ] {
            let mut setup = offer();
            setup.reading = reading;
            setup.workers[0].automatic = automatic;
            let vps = Report {
                device: "server",
                server: true,
                ..report(&setup)
            };
            let both = [desktop, vps];
            let job = Job {
                origin: None,
                text: "",
            };
            let choices = destinations(&both, None, job);
            assert_eq!(choices[0].device, preferred);
            assert_eq!(
                choices[0].caption().contains("Recommended"),
                preferred == "server"
            );
            let fixed = destinations(&both, Some("desktop"), job);
            assert_eq!(fixed.len(), 1);
            assert_eq!(fixed[0].device, "desktop");
            assert!(destinations(&both, Some("removed"), job).is_empty());
        }
    }

    #[test]
    fn a_press_on_a_computer_opens_its_draft_and_the_cross_ends_it() {
        use crate::ui::{Density, probe::Probe};
        let mut busy = offer();
        busy.workers[0].automatic = false;
        let ready = offer();
        let vps = Report {
            device: "vps",
            server: true,
            name: "VEGA",
            ..report(&ready)
        };
        let reports = [report(&busy), vps];
        let feeds = Status {
            saving: false,
            checking: false,
            error: None,
            local: Some(Local {
                name: "Laptop",
                agents: Vec::new(),
                ready: false,
                alone: false,
                timezone: "UTC",
            }),
        };
        let job = Job {
            origin: None,
            text: "",
        };
        let here = "This computer · Local · UTC";
        let server = "VEGA · Project · Recommended · VPS · UTC";
        for (name, expected) in [(server, "vps"), ("Cancel", ""), ("Close dialog", "")] {
            let mut done = Vec::new();
            let mut draw = |ui: &mut egui::Ui| match choose(ui.ctx(), &reports, &feeds, None, job) {
                Decision::Pending => {}
                Decision::Cancel => done.push(""),
                Decision::Local => done.push("local"),
                Decision::Remote(device, _) => done.push(device),
            };
            let mut probe = Probe::new(Density::Touch);
            probe.show(&mut draw);
            assert!(!probe.offers(here));
            assert!(probe.offers("Computer · Project · Computer · No available agent · UTC"));
            assert!(probe.says("Connect an agent on this computer to schedule here."));
            probe.press(name, &mut draw);
            assert_eq!(done, [expected], "{name}");
        }
    }
}
