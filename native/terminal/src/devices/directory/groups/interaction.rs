//! Drive real egui controls, including Shift+F10, without taking focus
//! or sending keystrokes to a user's terminal.
use super::*;
use eframe::egui::{
    self, Context, Event, Key, Modifiers, PlatformOutput,
    accesskit::{Action, ActionRequest, NodeId},
};
use togle_session::{GroupAccess, SharedAgentGroup};

fn sample(id: u64, kind: SharedGroupKind) -> SharedSession {
    let mut row = super::tests::sample(id);
    row.title = format!("Task {id}");
    row.group = Some(SharedAgentGroup {
        member: id,
        kind,
        name: "Release".into(),
    });
    row
}

fn control(output: &PlatformOutput, name: &str) -> Option<NodeId> {
    output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name) || node.value() == Some(name))
        .map(|(id, _)| *id)
}

fn action(id: NodeId, action: Action) -> Event {
    Event::AccessKitActionRequest(ActionRequest {
        target: id,
        action,
        data: None,
    })
}

struct Screen {
    ctx: Context,
    rows: Vec<SharedSession>,
    targets: Vec<Target>,
}

impl Screen {
    fn new() -> Self {
        let ctx = Context::default();
        togle_native_terminal::theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let rows = vec![
            sample(1, SharedGroupKind::Project),
            sample(2, SharedGroupKind::Custom),
        ];
        let access = GroupAccess {
            revision: "f".repeat(64),
            projects: vec![1],
            editable: vec![2],
        };
        assert!(access.valid(&rows));
        let targets = Target::collect("peer", "Server", &rows, &access);
        Self { ctx, rows, targets }
    }

    fn draw(&self, events: Vec<Event>) -> (PlatformOutput, Option<Intent>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(310., 660.),
            )),
            ..Default::default()
        };
        let mut intent = None;
        let frame = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let list = List {
                    host: "Server",
                    targets: &self.targets,
                    names: &SessionNames::paired(&self.rows),
                    folded: &BTreeSet::new(),
                    wall: 1000,
                    active: Some("2"),
                };
                let (selected, toggled) =
                    list.show(ui, &[&self.rows[0], &self.rows[1]], false, &mut intent);
                assert_eq!((selected, toggled), (None, None));
            });
        });
        (frame.platform_output, intent)
    }

    fn menu(&self, label: &str) -> PlatformOutput {
        let id = control(&self.draw(vec![]).0, label).unwrap();
        self.draw(vec![action(id, Action::Focus)]);
        self.draw(vec![Event::Key {
            key: Key::F10,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        }]);
        self.draw(vec![]).0
    }
}

#[test]
fn same_named_paired_groups_keep_authority_and_targets_separate() {
    let mut screen = Screen::new();
    let initial = screen.draw(vec![]).0;
    let label = "New task in Release · #1 on Server";
    let launch = control(&initial, label).unwrap();
    assert!(control(&initial, "New task in Release · #2 on Server").is_none());
    assert!(
        matches!(screen.draw(vec![action(launch,Action::Click)]).1,Some(Intent::Launch(t)) if t.device=="peer" && t.group.member==1 && t.start && !t.edit)
    );
    let menu = screen.menu("Release · #2 · 1 session on Server");
    assert!(control(&menu, "Rename group").is_some());
    let remove = control(&menu, "Remove group").unwrap();
    assert!(
        matches!(screen.draw(vec![action(remove,Action::Click)]).1,Some(Intent::Remove(t)) if t.group.member==2 && !t.start && t.edit)
    );
    screen.targets.clear();
    let offline = screen.draw(vec![]).0;
    assert!(control(&offline, label).is_none());
    assert!(control(&offline, "Remove group").is_none());
}

#[test]
fn move_menu_targets_one_agent_without_opening_or_folding_another() {
    let screen = Screen::new();
    let menu = screen.menu("Task 1 on Server");
    assert!(control(&menu, "Move to Release · #1").is_none());
    let target = control(&menu, "Move to Release · #2").unwrap();
    assert!(
        matches!(screen.draw(vec![action(target,Action::Click)]).1,Some(Intent::Move(t,1)) if t.device=="peer" && t.group.member==2 && t.revision=="f".repeat(64))
    );
}
