//! A folder on another device, inside the one that it shares. The host lists
//! them page by page and can make a new one. Paths have "/" between the names
//! and begin inside the shared folder.
use super::{Action, Call, DeviceAgentRequest, DeviceAgentResult, Remote, Reply, Request};
use crate::quick_task::naming::Naming;
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    MenuItem, menu_heading,
    task_box::{Pick, PickMark, Reach, context, trouble},
};
use togle_session::SharedFolders;

/// What the box wants from the host.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::quick_task) enum FolderAsk {
    /// The folders inside this one, from this place in the list.
    Open(String, usize),
    /// The new folder that has its name now.
    Create,
}

#[derive(Default)]
pub(super) struct Places {
    /// Where a new agent starts. None is the shared folder itself.
    pub chosen: Option<String>,
    /// The folder that the open list shows.
    list: Option<Listing>,
    new: Option<NewFolder>,
}

#[derive(Default)]
struct Listing {
    path: String,
    names: Vec<String>,
    next: Option<usize>,
    ready: bool,
    problem: Option<String>,
}

#[derive(Default)]
struct NewFolder {
    parent: String,
    name: String,
    waits: bool,
    problem: Option<String>,
}

enum Row {
    Take(Option<String>),
    Open(String, usize),
    New(String),
}

fn inside(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}/{name}")
    }
}

impl Places {
    /// The rows of the list, and what a press on one of them means.
    fn rows(&self, ui: &mut Ui, root: &str) -> Option<Row> {
        let mut pressed = None;
        let item = |label| MenuItem::new(label);
        let Some(list) = &self.list else {
            let at_root = self.chosen.is_none();
            if item(root).checked(at_root).show(ui, true) {
                pressed = Some(Row::Take(None));
            }
            if let Some(chosen) = &self.chosen {
                let name = chosen.rsplit('/').next().unwrap_or(chosen);
                let place = inside(root, chosen);
                if item(name).detail(&place).checked(true).show(ui, true) {
                    pressed = Some(Row::Take(Some(chosen.clone())));
                }
            }
            let start = self.chosen.clone().unwrap_or_default();
            if item("Choose…").stays().show(ui, true) {
                pressed = Some(Row::Open(start.clone(), 0));
            }
            if item("New folder…").show(ui, true) {
                pressed = Some(Row::New(start));
            }
            return pressed;
        };
        let path = &list.path;
        menu_heading(ui, &inside(root, path));
        if item("Choose this folder").show(ui, list.ready) {
            pressed = Some(Row::Take(
                Some(path.clone()).filter(|path| !path.is_empty()),
            ));
        }
        if list.ready && item("New folder…").show(ui, true) {
            pressed = Some(Row::New(path.clone()));
        }
        if !path.is_empty() && item("Up one folder").stays().show(ui, true) {
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            pressed = Some(Row::Open(parent.to_owned(), 0));
        }
        for name in &list.names {
            if item(name).stays().show(ui, true) {
                pressed = Some(Row::Open(inside(path, name), 0));
            }
        }
        if let Some(problem) = &list.problem {
            item(problem).show(ui, false);
        } else if !list.ready {
            item("Reading folders…").show(ui, false);
        }
        if let Some(next) = list.next
            && item("More folders").stays().show(ui, true)
        {
            pressed = Some(Row::Open(path.clone(), next));
        }
        pressed
    }

    fn take(&mut self, folders: SharedFolders) {
        let Some(list) = &mut self.list else {
            return;
        };
        if folders.path != list.path {
            return;
        }
        list.names.extend(folders.names);
        list.next = folders.next;
        list.ready = true;
    }
}

impl Remote {
    fn browses(&self) -> bool {
        self.target.is_none()
            && self
                .setup
                .as_ref()
                .is_some_and(|setup| setup.browse_folders)
    }

    /// A new folder is on its way. An agent could not start in it yet.
    pub fn creating(&self) -> bool {
        self.places.new.as_ref().is_some_and(|new| new.waits)
    }

    /// Whether the box says where an agent starts there. A project of the
    /// host has its own folder.
    pub fn has_folder(&self) -> bool {
        self.target.is_none() && self.setup.is_some()
    }

    pub fn folder_pick(&mut self, ui: &mut Ui, on: bool, reach: &mut Reach) -> Option<FolderAsk> {
        if !self.has_folder() {
            return None;
        }
        let root = self.setup.as_ref()?.folder.clone();
        let browses = self.browses();
        if !browses {
            self.places.chosen = None;
        }
        let place = inside(&root, self.places.chosen.as_deref().unwrap_or_default());
        let place = place.trim_end_matches('/');
        let pick = Pick {
            name: "Folder",
            text: place.rsplit('/').next().unwrap_or(place),
            hint: if browses { place } else { "" },
            mark: PickMark::Folder,
            arrow: browses,
            paths: true,
        };
        let Some(pressed) = pick.show(ui, on, reach, |ui| self.places.rows(ui, &root)) else {
            // The list starts at the top again when it opens.
            self.places.list = None;
            return None;
        };
        match pressed? {
            Row::Take(chosen) => {
                self.places.chosen = chosen;
                self.places.list = None;
                self.error = None;
            }
            Row::New(parent) => {
                self.places.list = None;
                self.places.new = Some(NewFolder {
                    parent,
                    ..NewFolder::default()
                });
            }
            Row::Open(path, offset) => return Some(FolderAsk::Open(path, offset)),
        }
        None
    }

    /// The name of a new folder, while someone writes it.
    pub fn folder_form(&mut self, ui: &mut Ui) -> Option<FolderAsk> {
        if !self.browses() {
            if self.places.new.take().is_some() {
                self.error = Some("Folder sharing changed. Choose a folder again.".into());
            }
            return None;
        }
        let root = self.setup.as_ref()?.folder.clone();
        let new = self.places.new.as_mut()?;
        context(ui, &format!("New folder in {}", inside(&root, &new.parent)));
        let naming = Naming {
            title: "Folder name",
            hint: "Folder name",
            limit: 255,
            save: if new.waits {
                "Creating…"
            } else {
                "Create folder"
            },
            ready: !new.waits,
            starts: true,
        };
        let answer = naming.show(ui, &mut new.name);
        if let Some(problem) = &new.problem {
            trouble(ui, problem);
        }
        if answer == Some(false) {
            self.places.new = None;
        }
        (answer == Some(true)).then_some(FolderAsk::Create)
    }

    pub fn ask_folder(&mut self, call: &mut Call<'_>, ask: FolderAsk) {
        if self.sending() || self.creating() {
            return;
        }
        let (request, waits) = match ask {
            FolderAsk::Open(path, offset) => {
                // The next page goes below the rows that are there.
                let more = |list: &Listing| offset > 0 && list.path == path;
                let list = self.places.list.take().filter(more);
                let mut list = list.unwrap_or_else(|| Listing {
                    path: path.clone(),
                    ..Listing::default()
                });
                list.ready = false;
                (list.next, list.problem) = (None, None);
                self.places.list = Some(list);
                let folder = path;
                let request = DeviceAgentRequest::Folders { folder, offset };
                (request, Request::Folders)
            }
            FolderAsk::Create => {
                let Some(new) = &mut self.places.new else {
                    return;
                };
                (new.waits, new.problem) = (true, None);
                let request = DeviceAgentRequest::CreateFolder {
                    parent: new.parent.clone(),
                    name: new.name.trim().to_owned(),
                };
                (request, Request::NewFolder)
            }
        };
        // Another list that is under way comes later.
        self.pending = None;
        if let Err(problem) = self.issue(call, self.agent(request), waits) {
            self.folder_problem(problem);
        }
    }

    fn folder_problem(&mut self, problem: String) {
        if let Some(new) = &mut self.places.new {
            (new.waits, new.problem) = (false, Some(problem));
        } else if let Some(list) = &mut self.places.list {
            list.problem = Some(problem);
        }
    }

    /// Looks whether the host answered about a folder. The rest of the box
    /// stays as it is, also when it did not.
    pub(super) fn poll_folder(&mut self, call: &mut Call<'_>) -> bool {
        let Some((ticket, Request::Folders | Request::NewFolder)) = self.pending else {
            return false;
        };
        let creates = matches!(self.pending, Some((_, Request::NewFolder)));
        let reply = call(Action::DeviceRead { ticket });
        if matches!(reply, Ok(Reply::DeviceReadPending)) {
            return true;
        }
        self.pending = None;
        match reply {
            Ok(Reply::DeviceAgentResult(DeviceAgentResult::Folders(folders))) => {
                self.places.take(folders);
            }
            Ok(Reply::DeviceAgentResult(DeviceAgentResult::FolderCreated(folder))) => {
                // Unless someone changed their mind meanwhile.
                if self.places.new.take().is_some() {
                    self.places.chosen = Some(folder);
                    self.error = None;
                }
            }
            Ok(
                Reply::DeviceAgentResult(DeviceAgentResult::Error(problem)) | Reply::Error(problem),
            ) => self.folder_problem(problem),
            _ if creates => self.folder_problem(
                "The other computer did not confirm the folder. Check the list before you try again."
                    .into(),
            ),
            _ => {
                self.folder_problem("The other computer did not return its shared folders.".into())
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{remote, setup};
    use super::*;
    use crate::look::Look;
    use crate::quick_task::{Choice, Draft};
    use std::cell::RefCell;
    use togle_session::Provider;

    /// The box beside a host with these folders, and all it was asked.
    struct Desk {
        look: Look,
        remote: RefCell<Remote>,
        asked: Vec<String>,
        answers: Vec<Reply>,
    }

    impl Desk {
        fn new(browses: bool) -> Self {
            let mut remote = remote();
            remote.setup = Some(togle_session::DeviceAgentSetup {
                browse_folders: browses,
                ..setup()
            });
            (remote.loaded, remote.checked) = (true, Some(std::time::Instant::now()));
            let mut desk = Self {
                look: Look::new(600.),
                remote: RefCell::new(remote),
                asked: Vec::new(),
                answers: Vec::new(),
            };
            desk.look();
            desk
        }

        /// Draws the parts while someone does this, and gives the host what the
        /// box asks for.
        fn draw(&mut self, act: impl FnOnce(&mut Look, &mut dyn FnMut(&mut Ui))) {
            let mut asks = Vec::new();
            let remote = &self.remote;
            let mut parts = |ui: &mut Ui| {
                let mut remote = remote.borrow_mut();
                asks.extend(remote.folder_pick(ui, true, &mut Reach::default()));
                asks.extend(remote.folder_form(ui));
            };
            act(&mut self.look, &mut parts);
            let asked = &mut self.asked;
            let mut call = |action| {
                let Action::StartDeviceAgentRequest { request, .. } = action else {
                    panic!("{action:?}")
                };
                asked.push(serde_json::to_string(&request).unwrap());
                Ok(Reply::DeviceReadTicket(4))
            };
            let any = !asks.is_empty();
            for ask in asks {
                self.remote.borrow_mut().ask_folder(&mut call, ask);
            }
            if any {
                self.look();
            }
        }

        fn look(&mut self) {
            self.draw(|look, parts| look.show(parts));
        }

        #[track_caller]
        fn press(&mut self, name: &str) {
            self.draw(|look, parts| look.press(name, parts));
        }

        fn answer(&mut self, answer: DeviceAgentResult) {
            self.answers.push(Reply::DeviceAgentResult(answer));
            let answers = &mut self.answers;
            let mut call = |action| {
                assert!(matches!(action, Action::DeviceRead { ticket: 4 }));
                Ok(answers.pop().unwrap())
            };
            let sent = self
                .remote
                .borrow_mut()
                .poll(&mut call, &Draft::default(), &mut None);
            assert!(sent.is_none());
            self.look();
        }

        fn page(&mut self, path: &str, names: &[&str], next: Option<usize>) {
            self.answer(DeviceAgentResult::Folders(SharedFolders {
                path: path.into(),
                names: names.iter().map(|name| name.to_string()).collect(),
                next,
            }));
        }
    }

    #[test]
    fn a_folder_on_another_device_is_found_step_by_step() {
        let mut desk = Desk::new(true);
        desk.press("Folder: Project");
        desk.press("Choose…");
        assert_eq!(
            desk.asked,
            [r#"{"operation":"folders","folder":"","offset":0}"#]
        );
        assert!(desk.look.says("Reading folders…") && !desk.look.offers("Choose this folder"));
        desk.page("", &["api", "web"], Some(32));
        desk.press("More folders");
        desk.page("", &["zoo"], None);
        assert!(desk.look.offers("api") && desk.look.offers("zoo"));
        assert!(!desk.look.offers("Up one folder") && !desk.look.offers("More folders"));
        desk.press("web");
        // An answer about a folder that nobody looks at any more.
        desk.remote.borrow_mut().places.take(SharedFolders {
            path: String::new(),
            names: vec!["late".into()],
            next: None,
        });
        assert!(!desk.look.says("late"));
        desk.page("web", &["site"], None);
        assert!(desk.look.says("Project/web") && desk.look.offers("Up one folder"));
        desk.press("site");
        desk.page("web/site", &[], None);
        desk.press("Choose this folder");
        assert!(desk.look.offers("Folder: site"));
        let asked = r#"{"operation":"folders","folder":"web/site","offset":0}"#;
        assert_eq!(desk.asked.last().unwrap(), asked);

        // The agent starts there.
        let mut remote = desk.remote.borrow_mut();
        let start = Choice::Profile(Provider::Claude, "one".into());
        let mut call = |action| {
            let Action::StartDeviceAgentRequest {
                request: DeviceAgentRequest::Start { folder, .. },
                ..
            } = action
            else {
                panic!("{action:?}")
            };
            assert_eq!(folder, "web/site");
            Ok(Reply::DeviceReadTicket(9))
        };
        remote.submit(&mut call, &start).unwrap();
    }

    #[test]
    fn a_new_folder_is_chosen_once_the_host_made_it() {
        let mut desk = Desk::new(true);
        desk.press("Folder: Project");
        desk.press("New folder…");
        assert!(desk.look.says("New folder in Project") && !desk.look.offers("Create folder"));
        desk.draw(|look, parts| look.write("Folder name", "Landing", parts));
        desk.press("Create folder");
        let asked = r#"{"operation":"create_folder","parent":"","name":"Landing"}"#;
        assert_eq!(desk.asked, [asked]);
        assert!(desk.remote.borrow().creating());
        let problem = "Togle could not create a folder here.";
        desk.answer(DeviceAgentResult::Error(problem.into()));
        assert!(desk.look.says(problem) && desk.look.offers("Create folder"));
        assert!(desk.remote.borrow().error.is_none(), "the box goes on");
        desk.press("Create folder");
        desk.answer(DeviceAgentResult::FolderCreated("Landing".into()));
        assert!(desk.look.offers("Folder: Landing") && !desk.look.says("New folder in"));
    }

    #[test]
    fn a_host_that_lists_no_folders_shows_where_work_starts() {
        let mut desk = Desk::new(false);
        assert!(desk.look.says("Folder: Project"));
        desk.remote.borrow_mut().places.chosen = Some("web".into());
        desk.look();
        assert!(!desk.look.offers("Folder: Project") && desk.look.says("Folder: Project"));
        assert_eq!(desk.remote.borrow().places.chosen, None);
    }
}
