//! The page of the devices: every computer and phone of the group, what they
//! may do on this computer, and how they join and leave.
use super::*;
use crate::devices::{
    invitation,
    settings_roster::{Lock, switches},
};
use eframe::egui::Ui;
use togle_native_terminal::{
    pages::{
        computers::Computer,
        settings::{More, Page, Part, Seg, Tile, rights::guests},
    },
    view::{block, flow},
};

/// A device that waits for a yes.
#[derive(Clone, Copy)]
struct Joiner<'a> {
    device: &'a str,
    name: &'a str,
    phone: bool,
}

const PAUSED: &str = "Access paused";
/// How this computer gets back into a group that it was part of. The managing
/// computer lists it until someone removes it there.
const PAIR_AGAIN: &str = "Use this when access to this computer ended or another computer manages the group now. On the managing computer, remove this computer if it’s still listed, choose Add device, then paste the new invitation here.";
const ADD_MORE: &str = "Add a computer for more sessions or pair a phone for remote access.";

impl Devices {
    /// The page of the devices. `computers` starts with this one, and `pinned`
    /// names the folders that someone keeps at hand on one of them.
    pub fn page(
        &mut self,
        computers: &[Computer],
        pinned: &dyn Fn(Option<&str>) -> Vec<String>,
    ) -> Page<'_, Press> {
        if self.adds_first && self.status.is_some() {
            self.adds_first = false;
            self.form = self.can_add().then(Form::add);
        }
        let error = self.error.clone().map(Part::Problem);
        let available = self.status.as_ref().is_some_and(|status| status.available);
        if available && self.form.is_some() {
            return self.editor(error);
        }
        let Some(status) = &self.status else {
            let reads = || Part::About("Reading the devices…".into());
            return vec![error.unwrap_or_else(reads)];
        };
        if !status.available {
            let words = "This build of Togle can’t sign in or connect devices.";
            return vec![Part::About(words.into())];
        }
        let here = computer_name(status);
        let signed_in = status.email.is_some();
        let member = status.paired || status.membership_saved;
        let manager = status.manager.as_ref();
        let pending = manager.and_then(|manager| manager.invite.as_ref());
        let online = manager.is_some_and(|manager| manager.online);
        let busy = self.busy();
        // The device that answered an invitation and waits for a yes.
        let joiner = match pending {
            Some(DeviceInvitation::Review {
                device, name, role, ..
            }) => Some(Joiner {
                device,
                name,
                phone: role.eq_ignore_ascii_case("phone"),
            }),
            _ => None,
        };
        let count = computers.len() + status.phones.len() + usize::from(joiner.is_some());
        let (adds, paused) = (self.offers_adding(), self.blocked());
        let note = match manager {
            _ if paused && count > 1 => {
                "Remote access is paused. Work stays on each computer.".to_owned()
            }
            Some(_) if !online && !paused => format!("Reconnecting {here} to manage devices."),
            None if member => {
                "Add and remove devices on the computer that manages this group.".to_owned()
            }
            None if signed_in => {
                "Add a device here or use an invitation below to join another computer’s group."
                    .to_owned()
            }
            _ => ADD_MORE.to_owned(),
        };
        let chosen = self.chosen.as_deref();
        let renames = self.can_rename(chosen);
        let untouched = self.pending_operation() || !self.has_local_fields();
        let copied = self.recovery_copied;
        let ask = self.ask.as_ref();

        let devices = tiles(status, computers, chosen, joiner, paused);
        let needs = self.needs_access();
        let mut page: Page<'_, Press> = vec![header(&devices, &mut self.search, note, adds, needs)];
        if let Some(invite) = pending {
            let shared = status
                .project_sharing
                .as_ref()
                .map_or(status.shared_project, |choice| choice.folder.is_some());
            page.push(Part::Line(invited(
                invite,
                (online, paused),
                here,
                shared,
                self.adding.as_ref(),
                &mut self.qr,
            )));
        }
        let news = if busy {
            Some("Working on device setup…".to_owned())
        } else {
            status.notice.clone()
        };
        page.extend(news.map(|words| Part::Line(Line::Small(words))));
        page.extend(kept_elsewhere(status).map(|words| Part::Line(Line::Small(words))));
        page.extend(error);
        if count > 1 {
            page.push(Part::Tiles(devices));
        }
        if let Some(joiner) = joiner
            && chosen == Some(joiner.device)
        {
            let kind = if joiner.phone { "Phone" } else { "Computer" };
            let row = Row::new(joiner.name.to_owned()).note(kind);
            page.push(Block::default().line(row).into());
        }
        let editable = !busy && !self.folder.waits();
        let lock = match (signed_in, paused) {
            (false, _) => Lock::Shut,
            (true, true) => Lock::Paused,
            (true, false) => Lock::Open,
        };
        if status.paired && !status.headless && status.project_sharing.is_none() {
            page.push(Part::About(
                "The running host needs an update to manage project sharing. Finish open terminals and apply the update on this computer.".into(),
            ));
        }
        // Show the direction of sharing on either device tile. A peer may
        // still be online and available to configure with no projects shared.
        if status.paired
            && let Some(choices) = status.device_sharing.as_ref()
            && !choices.is_empty()
        {
            page.extend(rights(
                status,
                here,
                (chosen, self.guest.as_deref()),
                lock,
                ask,
                editable,
            ));
        }
        let own = part(status);
        page.extend(selected(
            status,
            computers,
            (chosen, own),
            (renames, paused),
            pinned,
        ));
        if member && chosen.is_none() {
            if status.paired
                && let Some(current) = &status.project_sharing
            {
                let mixed = status
                    .device_sharing
                    .as_ref()
                    .is_some_and(|devices| devices.values().any(|choice| choice != current));
                page.push(sharing(current, None, ask, editable, lock, mixed));
            }
            if status.device_sharing.is_none()
                && (status.shared_project || status.project_sharing.is_none())
            {
                page.extend(rights(
                    status,
                    here,
                    (None, self.guest.as_deref()),
                    lock,
                    ask,
                    editable,
                ));
            }
        }
        if !signed_in {
            return page;
        }
        // The name shown as a hint is also the name sent when the field is empty.
        let joins = !self.invitation.trim().is_empty() && !busy;
        let hint = computer_name(status).to_owned();
        if !member {
            let recovers =
                !self.name.trim().is_empty() && !self.recovery.trim().is_empty() && !busy;
            let field = name_field(&mut self.name, &mut self.name_edited, hint);
            let invitation = Field::new(INVITATION, &mut self.invitation).secret();
            let invitation = invitation.hint("From your managing computer").limit(1200);
            let replaces = "To replace a lost managing computer, use your recovery key. Pair your other devices again from here.";
            let recovery = Field::new(RECOVERY, &mut self.recovery).secret().limit(128);
            let join = More::new(
                "Use this computer in an existing group",
                vec![
                    Line::Small(format!(
                        "This computer will join as “{here}” unless you choose another name. Paste the invitation from your managing computer below."
                    )),
                    Line::Field(field),
                    Line::Field(invitation),
                    Line::Buttons(vec![
                        Button::new(Look::Soft, "Join device group", Press::Join).when(joins),
                    ]),
                    Line::Small(replaces.into()),
                    Line::Field(recovery),
                    Line::Buttons(vec![
                        Button::new(Look::Soft, "Replace managing computer", Press::Recover)
                            .when(recovers),
                    ]),
                ],
            );
            let block = Block::default().line(join).lines(clear(untouched, ask));
            page.push(block.into());
            return page;
        }
        match manager.filter(|_| !self.moved) {
            // A request is answered before anything else changes.
            Some(_) if pending.is_some() => {}
            Some(_) => {
                let press = Press::Ask(Some(Ask::Recovery));
                let open = Button::new(Look::Text, "Recovery options", press);
                let mut block = Block::default().line(Row::new("Device recovery").button(open));
                let mut peers = Peer::all(status);
                if let Some(peer) = peers.find(|peer| Some(peer.id()) == chosen) {
                    let press = Press::Ask(Some(Ask::Remove(peer.id().into())));
                    let review = Button::new(Look::Text, "Review", press)
                        .label(format!("Review the removal of {}", peer.name()))
                        .when(!busy);
                    block = block.line(Row::new(format!("Remove {}", peer.name())).button(review));
                }
                let block = block.lines(step(status, ask, (online && !busy, !busy), copied));
                page.push(block.lines(clear(untouched, ask)).into());
            }
            None => {
                let field = name_field(&mut self.name, &mut self.name_edited, hint);
                let invitation = Field::new(INVITATION, &mut self.invitation).secret();
                let invitation = invitation.hint("From the managing computer").limit(1200);
                let form = vec![
                    Line::Small(PAIR_AGAIN.into()),
                    Line::Field(field),
                    Line::Field(invitation),
                    Line::Buttons(vec![
                        Button::new(Look::Soft, "Pair again", Press::Replace).when(joins),
                    ]),
                ];
                let more = More::new("Pair this computer again", form);
                let block = Block::default().line(more).lines(clear(untouched, ask));
                page.push(block.into());
            }
        }
        page
    }

    /// The form that adds or renames a device, in place of the page.
    fn editor(&mut self, error: Option<Part<'static, Press>>) -> Page<'_, Press> {
        let problem = self.form_problem();
        let taken = problem == Some(ONE_PHONE);
        let busy = self.busy();
        let (Some(form), Some(status)) = (&mut self.form, &self.status) else {
            return Vec::new();
        };
        let rename = form.rename.is_some();
        let phone = !rename && form.phone;
        let title = if rename {
            "Rename device"
        } else {
            "Add device"
        };
        let mut page = vec![Part::Title(title.into(), String::new())];
        if !rename {
            page.push(Part::Seg(Seg {
                label: "Device type".into(),
                chosen: usize::from(phone),
                options: vec![
                    ("Computer".into(), Some(Symbol::Monitor), Press::Kind(false)),
                    ("Phone".into(), Some(Symbol::Phone), Press::Kind(true)),
                ],
            }));
        }
        let about = if rename {
            "This changes the label everywhere. Sessions and tasks stay on the same device."
                .to_owned()
        } else {
            let here = computer_name(status);
            if taken {
                format!("You’re on “{here}”. Select your paired phone to manage its access.")
            } else {
                let kind = if phone { "phone" } else { "computer" };
                format!(
                    "You’re on “{here}”. Choose a {kind} signed in to this account. You can also leave the name blank and send an invitation."
                )
            }
        };
        page.push(Part::Lead(about));
        let ready = problem.is_none() && !busy;
        let shows = problem.filter(|_| taken || !form.name.is_empty());
        if rename || self.renames {
            let field = if rename {
                Field::new(DEVICE_NAME, &mut form.name).hint("Enter a unique name")
            } else {
                let choices = device_choices(status, phone);
                let hint = if taken {
                    "Open paired phone settings"
                } else if phone {
                    "Find a phone or enter a name"
                } else {
                    "Find a computer or enter a name"
                };
                let empty = match status.account_directory {
                    Some(togle_session::DeviceDirectory::Loading) => {
                        "Looking for devices signed in to this account…"
                    }
                    Some(togle_session::DeviceDirectory::Ready) => {
                        "No matching device. Sign in to Togle on the other device or use an invitation."
                    }
                    _ => "Can’t load signed-in devices. You can still use an invitation.",
                };
                // Selecting a row fills the field without reopening the menu over the button.
                let chosen = form.selected_name.as_ref() == Some(&form.name);
                Field::new(NICKNAME, &mut form.name).hint(hint).suggest(
                    "Show devices",
                    choices,
                    (!chosen).then_some(empty),
                )
            };
            let field = field
                .limit(togle_session::DEVICE_NAME)
                .start()
                .enter(ready.then_some(Press::Submit));
            page.push(Part::Line(Line::Field(field)));
        }
        page.extend(shows.map(|words| Part::Line(Line::Warning(words.into()))));
        page.extend(error);
        let label = if rename {
            "Save name"
        } else if phone {
            "Review pairing"
        } else {
            "Add computer"
        };
        page.push(Part::Actions(vec![
            Button::new(Look::Plain, "Cancel", Press::CloseForm),
            Button::new(Look::Primary, label, Press::Submit).when(ready),
        ]));
        page
    }
}

/// The part of this computer in the group, as the person reads it below its
/// name.
pub(super) fn part(status: &DeviceSetup) -> &'static str {
    let member = status.paired || status.membership_saved;
    if status.manager.is_some() || !member {
        "Managing computer"
    } else {
        "Linked computer"
    }
}

/// Search the same devices that are shown in the tiles, including a request
/// waiting for approval. Selecting a result only opens its settings.
fn header<'a>(
    devices: &[Tile<Press>],
    search: &'a mut String,
    note: String,
    adds: bool,
    needs: bool,
) -> Part<'a, Press> {
    let title = match devices.len() {
        1 => "One computer".to_owned(),
        count => format!("{count} devices"),
    };
    let mut row = Row::new(title).note(note);
    if devices.len() > 1 {
        let choices = devices
            .iter()
            .map(|tile| {
                let kind = match tile.press {
                    Press::Choose(None) => "This computer",
                    _ if tile.symbol == Symbol::Phone => "Phone",
                    _ if tile.symbol == Symbol::Server => "Server",
                    _ => "Computer",
                };
                (
                    tile.name.clone(),
                    format!("{kind} · {}", tile.state),
                    tile.press.clone(),
                )
            })
            .collect();
        let find = Field::new(FIND_DEVICE, search)
            .hint(FIND_DEVICE)
            .limit(60)
            .suggest(
                "Show devices",
                choices,
                Some("No matching devices in this group"),
            );
        row = row.end(End::Field(find));
    }
    let press = if needs {
        Press::Go(Wish::Remote)
    } else {
        Press::Add
    };
    let add = Button::new(Look::Soft, "Add device", press)
        .symbol(Symbol::Plus)
        .when(adds);
    Part::Line(row.button(add).into())
}

fn name_field<'a>(name: &'a mut String, edited: &'a mut bool, hint: String) -> Field<'a, Press> {
    // A name that someone typed is unfinished work, also after a reload of
    // the page.
    *edited = !name.trim().is_empty() && name.trim() != hint;
    Field::new(NAME, name).hint(hint).limit(60)
}

/// Existing members go to access settings. Other signed-in devices can
/// be selected by name, but still have to answer the invitation.
pub(super) fn device_choices(status: &DeviceSetup, phone: bool) -> Vec<(String, String, Press)> {
    let mut choices: Vec<_> = Peer::all(status)
        .filter(|peer| peer.phone() == phone && !matches!(peer, Peer::Host(host) if host.server))
        .map(|peer| {
            (
                peer.name().trim().into(),
                "Paired · Manage access".into(),
                Press::Choose(Some(peer.id().to_owned())),
            )
        })
        .collect();
    let names = status
        .account_devices
        .iter()
        .filter(|device| device.phone == phone);
    for name in names.map(|device| device.name.trim()) {
        if device_name_problem(name, Devices::other_names(status, None)).is_some()
            || choices.iter().any(|(old, _, _): &(String, String, Press)| {
                old.to_lowercase() == name.to_lowercase()
            })
        {
            continue;
        }
        let label = if phone {
            "Phone · Signed in"
        } else {
            "Computer · Signed in"
        };
        choices.push((name.into(), label.into(), Press::AccountDevice(name.into())));
    }
    choices
}

fn clear(nothing: bool, ask: Option<&Ask>) -> Vec<Line<'static, Press>> {
    if nothing {
        return Vec::new();
    }
    if ask != Some(&Ask::Clear) {
        let press = Press::Ask(Some(Ask::Clear));
        let clear = Button::new(Look::Text, "Clear setup form", press);
        return vec![Line::Buttons(vec![clear])];
    }
    let words = "Your account and paired devices stay connected.";
    vec![Line::Review(vec![
        Line::Strong("Clear the unfinished fields on this computer?".into()),
        Line::Text(words.into()),
        Line::Buttons(vec![
            Button::new(Look::Outline, "Keep editing", Press::Ask(None)),
            Button::new(Look::Soft, "Clear fields", Press::Clear),
        ]),
    ])]
}

fn tiles(
    status: &DeviceSetup,
    computers: &[Computer],
    chosen: Option<&str>,
    joiner: Option<Joiner<'_>>,
    paused: bool,
) -> Vec<Tile<Press>> {
    let mut tiles: Vec<_> = computers
        .iter()
        .map(|one| Tile {
            symbol: one.symbol(),
            name: one.name.clone(),
            state: match (one.online, one.connects) {
                (true, false) => "Online",
                _ if paused && one.device.is_some() => PAUSED,
                (_, true) => "Connecting",
                _ => "Offline",
            }
            .into(),
            online: one.online && !one.connects,
            chosen: one.device.as_deref() == chosen,
            press: Press::Choose(one.device.clone()),
        })
        .collect();
    tiles.extend(status.phones.iter().map(|phone| {
        Tile {
            symbol: Symbol::Phone,
            name: phone.name.clone(),
            state: match phone.online {
                Some(true) => "Online",
                _ if paused => PAUSED,
                Some(false) => "Offline",
                None => "Paired",
            }
            .into(),
            online: phone.online == Some(true),
            chosen: Some(phone.device.as_str()) == chosen,
            press: Press::Choose(Some(phone.device.clone())),
        }
    }));
    // It is not one of the devices yet.
    tiles.extend(joiner.map(|joiner| Tile {
        symbol: if joiner.phone {
            Symbol::Phone
        } else {
            Symbol::Monitor
        },
        name: joiner.name.to_owned(),
        state: "Pending".into(),
        online: false,
        chosen: chosen == Some(joiner.device),
        press: Press::Choose(Some(joiner.device.to_owned())),
    }));
    tiles
}

/// The device in the chosen tile.
fn selected(
    status: &DeviceSetup,
    computers: &[Computer],
    (chosen, own): (Option<&str>, &str),
    (renames, paused): (bool, bool),
    pinned: &dyn Fn(Option<&str>) -> Vec<String>,
) -> Vec<Part<'static, Press>> {
    let named = |name: &str, about: &str| {
        let press = Press::Rename(chosen.map(str::to_owned));
        let rename = Button::new(Look::Text, "Rename", press);
        let remote = Button::new(Look::Outline, "Remote access", Press::Go(Wish::Remote));
        let ends = renames.then_some(rename).into_iter();
        let ends = ends.chain((paused && chosen.is_some()).then_some(remote));
        let ends: Vec<_> = ends.map(End::Button).collect();
        let row = Row::new(name.to_owned()).note(about.to_owned());
        if ends.is_empty() {
            row
        } else {
            row.end(End::Group(ends))
        }
    };
    if let Some(one) = computers.iter().find(|one| one.device.as_deref() == chosen) {
        let part = match (&one.device, one.server) {
            (None, _) => own,
            (Some(_), false) => "Linked computer",
            (Some(_), true) => &one.system,
        };
        let mut block = Block::default().line(named(&one.name, part));
        if !one.server {
            let folders = pinned(one.device.as_deref()).join(", ");
            let folders = if folders.is_empty() {
                "None pinned".to_owned()
            } else {
                folders
            };
            let manage = Press::Go(Wish::Folders(one.device.clone()));
            let row = Row::new("Pinned folders").note(folders).button(Button::new(
                Look::Text,
                "Manage",
                manage,
            ));
            block = block.line(row);
        }
        let sessions = Press::Go(Wish::Sessions(one.device.clone()));
        let row = Row::new("Terminal groups")
            .note("Open sessions stay on this computer.")
            .button(Button::new(Look::Text, "View sessions", sessions));
        block = block.line(row);
        if one.server && !status.server_recipients.is_empty() {
            let review = Button::new(Look::Text, "Review access", Press::Go(Wish::Server));
            block = block.line(
                Row::new("Access to this server")
                    .note("Its project, its agents and Ask Geni on your phone.")
                    .button(review),
            );
        }
        let mut parts: Vec<Part<'static, Press>> = vec![block.into()];
        if chosen.is_some() && !one.server {
            let words = format!(
                "To see sessions from {}, open Devices & access there and share a folder with {}.",
                one.name,
                computer_name(status)
            );
            parts.push(Part::About(words));
        }
        return parts;
    }
    let Some(phone) = status
        .phones
        .iter()
        .find(|phone| Some(phone.device.as_str()) == chosen)
    else {
        return Vec::new();
    };
    let mut rows = Block::default();
    for one in computers {
        let row = Row::new(one.name.clone());
        rows = rows.line(match (&one.device, one.server) {
            (None, _) => {
                let manage = Button::new(Look::Text, "Manage", Press::Guest(phone.device.clone()));
                let off = status
                    .device_sharing
                    .as_ref()
                    .and_then(|devices| devices.get(&phone.device))
                    .is_some_and(|sharing| sharing.folder.is_none());
                row.note(if off {
                    "No projects shared"
                } else {
                    Peer::Phone(phone).summary()
                })
                .button(manage.label(format!("Manage access on {}", one.name)))
            }
            (Some(_), true) if !status.server_recipients.is_empty() => {
                let review = Button::new(Look::Text, "Review", Press::Go(Wish::Server));
                row.note("The server keeps its own permissions.")
                    .button(review.label(format!("Review access on {}", one.name)))
            }
            _ => row.note("Change phone access on that computer."),
        });
    }
    vec![
        Block::default().line(named(&phone.name, "Phone")).into(),
        Part::Title("Shared computers".into(), String::new()),
        rows.into(),
    ]
}

fn sharing(
    current: &ProjectSharing,
    peer: Option<&Peer<'_>>,
    ask: Option<&Ask>,
    enabled: bool,
    lock: Lock,
    mixed: bool,
) -> Part<'static, Press> {
    let device = peer.map(|p| p.id().to_owned());
    let who = peer.map(|p| p.name()).unwrap_or("All paired devices");
    let title = if peer.is_some() {
        "Shared sessions"
    } else {
        "Sharing for all devices"
    };
    let summary = match &current.folder {
        _ if mixed => {
            "Devices have individual settings. Applying a choice here replaces them all.".to_owned()
        }
        None => "Off. This computer stays online without sharing any sessions.".to_owned(),
        Some(folder) if current.all_projects => {
            format!("All projects. New sessions start in {}.", folder.display())
        }
        Some(folder) => format!("Only {} and its subfolders.", folder.display()),
    };
    let mut block = Block::default().line(Row::new(title).note(summary));
    let may_share = enabled && lock == Lock::Open;
    let may_stop = enabled && lock != Lock::Shut;
    if let Some(Ask::Sharing(target, next)) = ask
        && target == &device
    {
        let (title, detail, apply) = match &next.folder {
            None => (
                "Stop sharing projects?",
                format!("{who} will lose access to sessions on this computer."),
                "Stop sharing",
            ),
            Some(folder) if next.all_projects => (
                "Share all projects?",
                format!(
                    "{who} will see sessions and chats in every project on this computer. New sessions start in {}.",
                    folder.display()
                ),
                "Share all projects",
            ),
            Some(folder) => (
                "Share this folder?",
                format!(
                    "{who} will see sessions and chats in {} and its subfolders.",
                    folder.display()
                ),
                "Share folder",
            ),
        };
        let mut lines = vec![Line::Strong(title.into()), Line::Text(detail)];
        if mixed || current.folder.is_some() {
            let warning = if device.is_some() {
                "Changing this selection resets permissions for this device only."
            } else {
                "This replaces individual sharing choices and resets permissions for all paired devices."
            };
            lines.push(Line::Warning(warning.into()));
        }
        let allowed = if next.folder.is_some() {
            may_share
        } else {
            may_stop
        };
        lines.push(Line::Buttons(vec![
            Button::new(Look::Outline, "Cancel", Press::Ask(None)),
            Button::new(Look::Soft, apply, Press::ApplySharing)
                .when(allowed && (mixed || next != current)),
        ]));
        return block.line(Line::Review(lines)).into();
    }
    let pick = |all_projects| Press::PickFolder {
        device: device.clone(),
        all_projects,
    };
    let mut buttons = vec![
        Button::new(Look::Outline, "One folder", pick(false)).when(may_share),
        Button::new(Look::Outline, "All projects", pick(true)).when(may_share),
    ];
    if mixed || current.folder.is_some() {
        buttons.push(
            Button::new(
                Look::Text,
                "Stop sharing",
                Press::Ask(Some(Ask::Sharing(device, ProjectSharing::default()))),
            )
            .when(may_stop),
        );
    }
    block = block.line(Line::Buttons(buttons));
    let note = if peer.is_none() {
        "Apply to every paired phone and computer, including future devices."
    } else if current.folder.is_some() {
        "Remote control requires separate permissions below."
    } else {
        "Choose one folder or all Togle projects. For all projects, select where new sessions start. Typing stays off until you allow it."
    };
    block.line(Line::Small(note.into())).into()
}

/// What the other devices may do on this computer.
fn rights(
    status: &DeviceSetup,
    here: &str,
    (chosen, guest): (Option<&str>, Option<&str>),
    lock: Lock,
    ask: Option<&Ask>,
    editable: bool,
) -> Vec<Part<'static, Press>> {
    let guests: Vec<_> = match &status.device_sharing {
        Some(choices) => Peer::all(status)
            .filter(|peer| {
                choices.contains_key(peer.id()) && chosen.is_none_or(|id| id == peer.id())
            })
            .collect(),
        None => guests(status).collect(),
    };
    let at = guests.iter().position(|peer| Some(peer.id()) == guest);
    let Some(peer) = guests.get(at.unwrap_or_default()) else {
        let none = status.phones.is_empty() && status.hosts.is_empty();
        if none || status.shared_project || chosen.is_some() {
            return Vec::new();
        }
        let words = "This computer shares no project folder, so other devices get no access.";
        return vec![Part::About(words.into())];
    };
    let mut parts = Vec::new();
    if guests.len() > 1 {
        let options = guests.iter().map(|peer| {
            let symbol = if peer.phone() {
                Symbol::Phone
            } else {
                Symbol::Laptop
            };
            let press = Press::Guest(peer.id().to_owned());
            (peer.name().to_owned(), Some(symbol), press)
        });
        parts.push(Part::Seg(Seg {
            label: "Devices with access".into(),
            chosen: at.unwrap_or_default(),
            options: options.collect(),
        }));
    }
    let locked = match (lock, status.manager.is_some()) {
        (Lock::Open, _) => "",
        (Lock::Paused, true) if peer.phone() => {
            "Sharing is paused. You can still turn off permissions or remove the phone."
        }
        (Lock::Paused, true) => {
            "Sharing is paused. You can still turn off permissions or remove the computer."
        }
        (Lock::Paused, false) => "Sharing is paused. You can still turn off permissions.",
        (Lock::Shut, true) => "Sign in on the managing computer to change access.",
        (Lock::Shut, false) => "Sign in to change access.",
    };
    let title = format!("Share {here} with {}", peer.name());
    parts.push(Part::Title(title, locked.into()));
    if let Some(current) = status
        .device_sharing
        .as_ref()
        .and_then(|choices| choices.get(peer.id()))
    {
        parts.push(sharing(current, Some(peer), ask, editable, lock, false));
        if current.folder.is_none() {
            return parts;
        }
    }
    let block = Block::default().lines(switches(peer, here, lock, ask));
    parts.push(block.into());
    parts
}

/// The invitation, and the device that answers it.
fn invited<'a>(
    invite: &'a DeviceInvitation,
    (online, paused): (bool, bool),
    here: &str,
    shared: bool,
    adding: Option<&Adding>,
    qr: &'a mut invitation::InvitationQr,
) -> Line<'a, Press> {
    let cancel = |words: &str| Button::new(Look::Outline, words, Press::CancelInvitation);
    Line::Review(match invite {
        DeviceInvitation::Share { code, .. } => vec![
            Line::Strong(adding.and_then(|a| a.expected.as_deref())
                .map(|name| format!("Pairing invitation for {name}"))
                .unwrap_or_else(|| "Pairing invitation".into())),
            Line::Text(match adding.map(|a| a.phone) {
                Some(true) => "Sign in to the same account on your phone. On “Pair this phone”, scan the QR code or choose Paste invitation.",
                Some(false) => "Sign in to the same account on the other computer. In Settings → Devices & access, open “Use this computer in an existing group”, paste this invitation and choose Join device group.",
                None => "Sign in to the same account on the other device and check the invitation.",
            }.into()),
            Line::Own(block().kid(flow("invitation", move |ui: &mut Ui| {
                qr.show(ui, &code.0);
            }))),
            Line::Buttons(vec![
                Button::new(Look::Soft, "Copy invitation", Press::CopyInvitation),
                cancel("Cancel invitation"),
            ]),
        ],
        DeviceInvitation::Review {
            device, name, role, ..
        } => {
            let kind = role.to_lowercase();
            let mut role = role.clone();
            if let Some(first) = role.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            // A new device can read the shared sessions without a switch.
            let access = if shared {
                "It can read the shared sessions. Every switch starts off."
            } else {
                "Sharing starts off."
            };
            let approve = Press::Approve(device.clone());
            let mismatch = adding.and_then(|a| a.mismatch(name, &kind));
            let nickname = adding
                .filter(|a| a.phone == kind.eq_ignore_ascii_case("phone"))
                .and_then(|a| a.name.as_ref())
                .filter(|nickname| *nickname != name)
                .map(|nickname| format!(" After approval, it will appear as “{nickname}”."))
                .unwrap_or_default();
            let mut lines = vec![
                Line::Strong(format!("{name} · {role}")),
                Line::Text(format!(
                    "Confirm this name on the {kind} before granting access.{nickname} {access}"
                )),
                Line::Buttons(vec![
                    Button::new(Look::Outline, "Doesn’t match", Press::Reject),
                    Button::new(Look::Primary, format!("Approve {kind}"), approve)
                        .when(online && !paused && mismatch.is_none()),
                ]),
            ];
            if let Some(expected) = mismatch {
                lines.insert(1, Line::Warning(format!("You selected “{expected}”. This request is from a different device. Cancel and check the names.")));
            }
            if !online && !paused {
                lines.push(Line::Small(format!("Reconnect {here} before approving.")));
            }
            lines
        }
        DeviceInvitation::Enrolling { name, .. } => vec![
            Line::Strong(format!("Waiting for {name} to finish pairing…")),
            Line::Buttons(vec![cancel("Close invitation")]),
        ],
    })
}

/// The box below the rows about recovery and removal. The recovery key needs
/// the connection to the relay. This computer takes a device out by itself.
fn step(
    status: &DeviceSetup,
    ask: Option<&Ask>,
    (ready, removes): (bool, bool),
    copied: bool,
) -> Option<Line<'static, Press>> {
    let done = || Button::new(Look::Soft, "Done", Press::Ask(None));
    let (title, words, buttons) = match ask? {
        Ask::Recovery => {
            let copy = Button::new(Look::Soft, "Copy recovery key", Press::CopyRecoveryKey);
            let words = if copied {
                "Recovery key copied. Save it somewhere private."
            } else {
                "On the replacement computer, sign in to the same account and use your saved recovery key. Pair the devices you trust again."
            };
            (
                "Recover your devices".to_owned(),
                words,
                vec![copy.when(ready), done()],
            )
        }
        Ask::Remove(device) => {
            let peer = Peer::all(status).find(|peer| peer.id() == device)?;
            let remove = format!("Remove {}", peer.role().to_lowercase());
            let words = if peer.phone() {
                "Removing the phone ends its shared access and that of devices it added. Files and running work stay on their computers."
            } else {
                "Removing a device ends its shared access and that of devices that joined through it. Files and running work stay on their computers."
            };
            (
                format!("Disconnect {}?", peer.name()),
                words,
                vec![
                    Button::new(Look::Outline, "Cancel", Press::Ask(None)),
                    Button::new(Look::Danger, remove, Press::Remove(device.clone())).when(removes),
                ],
            )
        }
        Ask::Removed(_, true) => (
            "Phone removed".to_owned(),
            "Use Add device to pair a phone again. Its old permissions cannot be reused.",
            vec![done()],
        ),
        Ask::Removed(name, false) => (
            format!("{name} removed"),
            "Use Add device to pair it again. Its old permissions cannot be reused.",
            vec![done()],
        ),
        Ask::Cancelled => (
            "Request cancelled".to_owned(),
            "No access was granted.",
            vec![done()],
        ),
        Ask::Paired(name, phone) => (
            if *phone {
                "Phone paired".to_owned()
            } else {
                format!("{name} paired")
            },
            "Choose what to share on each computer. Permissions start off.",
            vec![done()],
        ),
        Ask::SignOut | Ask::Clear | Ask::Right(..) | Ask::Sharing(..) => return None,
    };
    Some(Line::Review(vec![
        Line::Strong(title),
        Line::Text(words.into()),
        Line::Buttons(buttons),
    ]))
}
