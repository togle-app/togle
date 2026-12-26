use super::super::{Place, tests::whole};
use super::*;
use crate::ui::{Density, probe::Probe};
use togle_session::{
    geni_connections::{Choice, Models, Route},
    models::ModelOption,
};

fn plan(id: &str, name: &str, state: State) -> Row {
    Row {
        source: Source::Profile(id.into()),
        name: name.into(),
        service: None,
        local: false,
        address: None,
        model: None,
        state,
        default: false,
        spaces: Vec::new(),
    }
}

fn key(id: &str, name: &str, service: Service) -> Row {
    Row {
        source: Source::Connection(id.into()),
        service: Some(service),
        model: Some("model-one".into()),
        ..plan(id, name, State::Connected)
    }
}

/// The first row is the one in use.
fn view(mut rows: Vec<Row>) -> View {
    if let Some(first) = rows.first_mut() {
        first.default = true;
    }
    let routes = rows.first().map(|row| {
        Job::ALL
            .map(|job| Route {
                job,
                source: row.source.clone(),
                name: row.name.clone(),
                model: row.model.clone(),
                chosen: None,
                usable: true,
                follows: job != Job::Planning,
            })
            .to_vec()
    });
    View {
        at: "one".into(),
        rows,
        routes: routes.unwrap_or_default(),
        check: None,
        models: None,
        space: None,
    }
}

struct Page {
    probe: Probe,
    accounts: Connections,
    place: Place,
    wish: Option<Wish>,
}

/// Shows the accounts and does what someone pressed.
fn frame(
    ui: &mut egui::Ui,
    accounts: &mut Connections,
    place: &mut Place,
    wish: &mut Option<Wish>,
) {
    accounts.settle(ui.ctx());
    for step in whole(ui, place, accounts.parts(|step| step)) {
        let asked = accounts.act(step);
        *wish = wish.take().or(asked);
    }
}

impl Page {
    fn new(view: View) -> Self {
        let mut accounts = Connections::default();
        assert!(matches!(accounts.take_request(), Some(Command::List)));
        assert!(!accounts.receive(view));
        let mut page = Self {
            probe: Probe::new(Density::Desktop),
            accounts,
            place: Place::default(),
            wish: None,
        };
        page.draw();
        page
    }

    fn draw(&mut self) {
        let (accounts, place, wish) = (&mut self.accounts, &mut self.place, &mut self.wish);
        self.probe.show(|ui| frame(ui, accounts, place, wish));
    }

    fn press(&mut self, label: &str) {
        let (accounts, place, wish) = (&mut self.accounts, &mut self.place, &mut self.wish);
        self.probe
            .press(label, |ui| frame(ui, accounts, place, wish));
    }

    fn write(&mut self, label: &str, text: &str) {
        let (accounts, place, wish) = (&mut self.accounts, &mut self.place, &mut self.wish);
        self.probe
            .write(label, text, |ui| frame(ui, accounts, place, wish));
    }

    /// What the host gets now.
    fn sent(&mut self) -> Command {
        self.accounts.again = None;
        self.accounts.take_request().expect("a request")
    }

    fn answer(&mut self, view: View) {
        self.accounts.receive(view);
        self.draw();
    }
}

#[test]
fn presses_during_a_slow_change_go_out_in_their_order() {
    let rows = || {
        ["work", "home"]
            .map(|id| plan(id, id, State::Connected))
            .to_vec()
    };
    let mut page = Page::new(view(rows()));
    let choose = |id: &str| Step::Use(Source::Profile(id.into()));
    assert!(page.accounts.act(choose("home")).is_none());
    assert!(matches!(page.sent(), Command::Use { at, .. } if at == "one"));
    // The host still works on it.
    page.accounts.act(choose("work"));
    page.accounts.act(choose("home"));
    assert!(page.accounts.take_request().is_none());
    let after = |at: &str| View {
        at: at.into(),
        ..view(rows())
    };
    page.answer(after("two"));
    let next = page.sent();
    assert!(
        matches!(&next, Command::Use { at, source } if at == "two" && *source == Source::Profile("work".into())),
        "{next:?}"
    );
    // A refusal changes nothing, so the last one goes out as it is.
    page.accounts.failed("The accounts changed.".into());
    let last = page.sent();
    assert!(
        matches!(&last, Command::Use { at, source } if at == "two" && *source == Source::Profile("home".into())),
        "{last:?}"
    );
}

#[test]
fn a_computer_without_an_account_offers_the_sign_in_first() {
    let mut page = Page::new(view(Vec::new()));
    assert!(page.probe.offers("Sign in with ChatGPT"));
    page.press("Sign in with ChatGPT");
    let first = Wish::Add {
        name: "ChatGPT".into(),
        default: true,
    };
    assert_eq!(page.wish.take(), Some(first));

    // A profile that exists already signs in again under its own name.
    let mut page = Page::new(view(vec![plan("work", "Work", State::SignedOut)]));
    page.press("Sign in with Work");
    assert_eq!(page.wish.take(), Some(Wish::SignIn("work".into())));
    let used = page.sent();
    assert!(
        matches!(used, Command::Use { at, source: Source::Profile(id) }
        if at == "one" && id == "work")
    );
}

#[test]
fn a_key_leaves_with_a_press_and_is_forgotten_once_it_works() {
    let mut page = Page::new(view(Vec::new()));
    page.press("Use a key");
    assert!(page.probe.says("Use a key") && !page.probe.offers("Use this key"));
    page.write("Key", "typed-private-key");
    assert!(page.accounts.key_edited() && page.accounts.edited());
    assert!(!page.probe.says("typed-private-key"));
    page.press("Use this key");
    let Command::Add {
        service,
        name,
        key: typed,
        default,
        instead_of,
        ..
    } = page.sent()
    else {
        panic!("another command")
    };
    assert_eq!((service, name.as_str()), (Service::Claude, "Claude"));
    assert!(typed.0 == "typed-private-key" && default && instead_of.is_none());

    // The service turned it down. The form keeps the key and says why.
    let mut refused = view(Vec::new());
    refused.check = Some(Check::Running {
        name: "Claude".into(),
    });
    page.answer(refused.clone());
    assert!(page.probe.says("Checking the key…") && page.accounts.key_edited());
    refused.check = Some(Check::Refused {
        name: "Claude".into(),
        reason: "Claude did not take this key".into(),
    });
    page.answer(refused);
    assert!(page.probe.says("Claude did not take this key"));
    assert!(page.accounts.key_edited() && page.probe.offers("Use this key"));
    assert!(matches!(page.sent(), Command::Dismiss));
    page.answer(view(Vec::new()));

    page.press("Use this key");
    assert!(matches!(page.sent(), Command::Add { .. }));
    let mut added = view(vec![key("claude", "Claude", Service::Claude)]);
    added.check = Some(Check::Added {
        source: Source::Connection("claude".into()),
    });
    page.answer(added);
    assert!(!page.accounts.key_edited() && !page.probe.offers("Use this key"));
    assert!(page.probe.offers("Manage Claude"));
    assert!(page.probe.says("API · model-one · Geni uses it"));
}

#[test]
fn leaving_the_form_stops_the_check() {
    let mut page = Page::new(view(Vec::new()));
    page.press("Use a key");
    page.write("Key", "typed-private-key");
    page.press("Use this key");
    assert!(matches!(page.sent(), Command::Add { .. }));
    // The host started again and lost the key.
    page.accounts.interrupt();
    page.draw();
    assert!(page.probe.says("Send the key once more"));
    page.press("Use this key");
    assert!(matches!(page.sent(), Command::Add { .. }));
    page.press("Cancel");
    assert!(!page.accounts.key_edited());
    page.accounts.waiting = false;
    assert!(matches!(page.sent(), Command::Dismiss));
}

#[test]
fn every_account_is_managed_in_the_list() {
    let mut limited = key("work", "Work", Service::Kimi);
    limited.spaces = vec!["Clients".into()];
    let rows = vec![plan("main", "Personal", State::Connected), limited];
    let mut page = Page::new(view(rows.clone()));
    assert!(page.probe.says("ChatGPT · Signed in · Geni uses it"));
    assert!(page.probe.says("API · model-one · Used by Clients"));

    page.press("Manage Work");
    page.press("Rename");
    assert!(!page.probe.offers("Save name"));
    page.write("Connection name", "shop");
    page.press("Save name");
    let renamed = page.sent();
    assert!(matches!(renamed, Command::Rename { id, name, .. }
        if id == "work" && name.contains("Work") && name.contains("shop")));
    page.answer(view(rows.clone()));
    page.press("Manage Work");
    page.press("Remove");
    assert!(page.probe.says("Remove Work from this computer?"));
    page.press("Remove connection");
    assert!(matches!(page.sent(), Command::Remove { id, then: None, .. } if id == "work"));

    page.answer(view(rows));
    page.press("Add API key");
    page.write("Connection name", "Work");
    page.write("Key", "typed-private-key");
    assert!(page.probe.says("Choose a different name.") && !page.probe.offers("Add key"));
}

#[test]
fn removing_the_account_in_use_names_the_next_one() {
    let rows = vec![
        key("work", "Work", Service::Claude),
        plan("out", "Old", State::SignedOut),
        plan("main", "Personal", State::Connected),
    ];
    let mut page = Page::new(view(rows));
    page.press("Manage Work");
    page.press("Remove");
    assert!(page.probe.says("Geni then uses Personal."));
    page.press("Remove connection");
    let next = Source::Profile("main".into());
    assert!(matches!(page.sent(), Command::Remove { then: Some(then), .. } if then == next));
}

#[test]
fn work_can_get_a_model_of_its_own() {
    let rows = vec![
        plan("main", "Personal", State::Connected),
        key("work", "Work", Service::Claude),
    ];
    let mut page = Page::new(view(rows.clone()));
    page.press("Models by task");
    assert!(page.probe.says("Same as Chat & planning"));
    page.press("Change the model for Replies & recaps");
    page.press("Work");
    let work = Source::Connection("work".into());
    assert!(matches!(page.sent(), Command::Models { source, .. } if source == work));
    let mut listed = view(rows);
    let rows = (0..9)
        .map(|number| ModelOption {
            id: format!("model-{number}"),
            label: format!("Model {number}"),
        })
        .collect();
    listed.models = Some(Models {
        source: work.clone(),
        rows,
        loading: false,
        problem: None,
    });
    page.answer(listed);
    assert!(page.probe.is_on("Automatic") && page.probe.offers("Model 3"));
    page.write("Find a model", "model 7");
    assert!(!page.probe.offers("Model 3"));
    page.press("Model 7");
    let Command::Route { job, to, .. } = page.sent() else {
        panic!("another command")
    };
    let model = Some("model-7".into());
    let source = work;
    assert_eq!((job, to), (Job::Replies, Some(Choice { source, model })));
    assert!(!page.probe.offers("Model 7"));
}

/// `/models` can come before the list of the accounts.
#[test]
fn the_models_of_the_chat_open_once_the_accounts_are_known() {
    let rows = || vec![key("work", "Work", Service::Claude)];
    let work = Source::Connection("work".into());
    let asks = |accounts: &mut Connections| {
        accounts.again = None;
        accounts.waiting = false;
        matches!(accounts.take_request(), Some(Command::Models { source, .. }) if source == work)
    };
    let mut accounts = Connections::default();
    accounts.chat_models();
    assert!(accounts.form.is_none());
    accounts.receive(view(rows()));
    assert!(matches!(accounts.form, Some(Form::Models(_))) && asks(&mut accounts));

    // A name that someone types stays.
    accounts.form = Some(Form::Plan("Second plan".into()));
    accounts.chat_models();
    assert!(matches!(&accounts.form, Some(Form::Plan(name)) if name == "Second plan"));
}

#[test]
fn a_live_meeting_uses_the_key_of_openai_and_can_let_go_of_it() {
    let rows = vec![
        plan("main", "Personal", State::Connected),
        key("work", "Work", Service::Claude),
        key("talks", "Talks", Service::OpenAi),
        key("more", "More", Service::OpenAi),
    ];
    let mut page = Page::new(view(rows.clone()));
    assert_eq!(page.accounts.live().unwrap().name, "Talks");
    assert!(page.accounts.disconnecting(|step| step).is_none());
    let source = Source::Connection("talks".into());
    page.accounts.act(Step::Disconnect(source));
    assert!(page.accounts.disconnecting(|step| step).is_some());
    page.accounts.act(Step::Removal);
    assert!(matches!(page.sent(), Command::Remove { id, then: None, .. } if id == "talks"));

    // Geni's own key goes first.
    let mut rows = rows;
    rows.swap(0, 3);
    let page = Page::new(view(rows));
    assert_eq!(page.accounts.live().unwrap().name, "More");

    let mut page = Page::new(view(vec![plan("main", "Personal", State::Connected)]));
    assert!(page.accounts.live().is_none());
    page.accounts.act(Step::AddKey(KeyUse::Live));
    page.draw();
    assert!(page.probe.says("Connect live meeting AI") && !page.probe.offers("Connect"));
    page.write("Key", "typed-private-key");
    page.press("Connect");
    let sent = page.sent();
    assert!(
        matches!(sent, Command::Add { service: Service::OpenAi, name, default: false, .. }
        if name == "OpenAI")
    );
}

#[test]
fn a_problem_with_the_account_in_use_stands_below_it() {
    let mut row = key("work", "Work", Service::Kimi);
    row.state = State::KeyRefused;
    let page = Page::new(view(vec![row]));
    assert!(
        page.probe
            .says("Kimi did not take this key. Use a different key.")
    );
}
