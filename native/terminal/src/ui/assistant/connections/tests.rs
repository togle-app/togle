use super::*;
use crate::ui::probe::Probe;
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
    wish: Option<Wish>,
}

impl Page {
    fn new(view: View) -> Self {
        let mut accounts = Connections::default();
        assert!(matches!(accounts.take_request(), Some(Command::List)));
        assert!(!accounts.receive(view));
        let mut page = Self {
            probe: Probe::new(D),
            accounts,
            wish: None,
        };
        page.draw();
        page
    }

    fn draw(&mut self) {
        self.probe.show(|ui| {
            let wish = self.accounts.show(ui);
            self.wish = self.wish.take().or(wish);
        });
    }

    fn press(&mut self, label: &str) {
        self.probe.press(label, |ui| {
            let wish = self.accounts.show(ui);
            self.wish = self.wish.take().or(wish);
        });
    }

    fn write(&mut self, label: &str, text: &str) {
        self.probe.write(label, text, |ui| {
            self.accounts.show(ui);
        });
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
    assert_eq!(page.probe.about("Manage the AI plan"), "Claude · key");
    assert_eq!(page.probe.about("Model"), "model-one");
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
    assert_eq!(
        page.probe.about("Manage the AI plan"),
        "Personal · signed in"
    );
    assert!(!page.probe.says("Used by Clients"));
    page.press("Manage AI connections");
    assert!(page.probe.says("Personal · Default"));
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
    page.press("Manage the AI plan");
    page.press("Remove the key");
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
    let same = "Same as Chat & planning";
    assert_eq!(page.probe.about("Screenshots"), same);
    page.press("Replies & recaps");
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
