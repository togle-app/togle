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
        let here = computers.first().map_or("This computer", |one| &one.name);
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
            _ => ADD_MORE.to_owned(),
        };
        let chosen = self.chosen.as_deref();
        let renames = self.can_rename(chosen);
        let untouched = self.pending_operation() || !self.has_local_fields();
        let copied = self.recovery_copied;
        let ask = self.ask.as_ref();

        let mut page: Page<'_, Press> = vec![header(count, note, adds, self.needs_access())];
        if let Some(invite) = pending {
            let shared = status.shared_project;
            page.push(Part::Line(invited(
                invite,
                (online, paused),
                here,
                shared,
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
            page.push(Part::Tiles(tiles(
                status, computers, chosen, joiner, paused,
            )));
        }
        if let Some(joiner) = joiner
            && chosen == Some(joiner.device)
        {
            let kind = if joiner.phone { "Phone" } else { "Computer" };
            let row = Row::new(joiner.name.to_owned()).note(kind);
            page.push(Block::default().line(row).into());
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
            let guest = self.guest.as_deref();
            let lock = match (signed_in, paused) {
                (false, _) => Lock::Shut,
                (true, true) => Lock::Paused,
                (true, false) => Lock::Open,
            };
            page.extend(rights(status, here, guest, lock, ask));
        }
        if !signed_in {
            return page;
        }
        let name = !self.name.trim().is_empty();
        let hint = status.name.clone().unwrap_or_default();
        if !member {
            let joins = name && !self.invitation.trim().is_empty() && !busy;
            let recovers = name && !self.recovery.trim().is_empty() && !busy;
            let field = name_field(&mut self.name, &mut self.name_edited, hint);
            let invitation = Field::new(INVITATION, &mut self.invitation).secret();
            let invitation = invitation.hint("From your managing computer").limit(1200);
            let replaces = "To replace a lost managing computer, use your recovery key. Pair your other devices again from here.";
            let recovery = Field::new(RECOVERY, &mut self.recovery).secret().limit(128);
            let join = More::new(
                "Use this computer in an existing group",
                vec![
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
                let ready = name && !self.invitation.trim().is_empty() && !busy;
                let field = name_field(&mut self.name, &mut self.name_edited, hint);
                let invitation = Field::new(INVITATION, &mut self.invitation).secret();
                let invitation = invitation.hint("From the managing computer").limit(1200);
                let form = vec![
                    Line::Small(PAIR_AGAIN.into()),
                    Line::Field(field),
                    Line::Field(invitation),
                    Line::Buttons(vec![
                        Button::new(Look::Soft, "Pair again", Press::Replace).when(ready),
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
        let Some(form) = &mut self.form else {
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
        } else if phone {
            "Review the phone on both screens. You choose what to share after pairing."
        } else {
            "Give the computer a name. It starts with its own projects and sessions. Your current work stays here."
        };
        page.push(Part::Lead(about.into()));
        let ready = problem.is_none() && !busy;
        let shows = problem.filter(|_| taken || !form.name.is_empty());
        let hint = if phone {
            "For example, Personal phone"
        } else {
            "For example, Work laptop"
        };
        let field = Field::new(DEVICE_NAME, &mut form.name)
            .hint(hint)
            .limit(togle_session::DEVICE_NAME)
            .start()
            .enter(ready.then_some(Press::Submit));
        page.push(Part::Line(Line::Field(field)));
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

/// How many devices there are, with the way to add one.
fn header(count: usize, note: String, adds: bool, needs: bool) -> Part<'static, Press> {
    let title = match count {
        1 => "One computer".to_owned(),
        count => format!("{count} devices"),
    };
    let press = if needs {
        Press::Go(Wish::Remote)
    } else {
        Press::Add
    };
    let add = Button::new(Look::Soft, "Add device", press)
        .symbol(Symbol::Plus)
        .when(adds);
    Part::Line(Row::new(title).note(note).button(add).into())
}

fn name_field<'a>(name: &'a mut String, edited: &'a mut bool, hint: String) -> Field<'a, Press> {
    // A name that someone typed is unfinished work, also after a reload of
    // the page.
    *edited |= !name.is_empty();
    Field::new(NAME, name).hint(hint).limit(60)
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
            let words = format!("Change what other devices may do there on {}.", one.name);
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
                row.note(Peer::Phone(phone).summary())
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

/// What the other devices may do on this computer.
fn rights(
    status: &DeviceSetup,
    here: &str,
    guest: Option<&str>,
    lock: Lock,
    ask: Option<&Ask>,
) -> Vec<Part<'static, Press>> {
    let guests: Vec<_> = guests(status).collect();
    let at = guests.iter().position(|peer| Some(peer.id()) == guest);
    let Some(peer) = guests.get(at.unwrap_or_default()) else {
        let none = status.phones.is_empty() && status.hosts.is_empty();
        if none || status.shared_project {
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
    let title = format!("Access for {}", peer.name());
    parts.push(Part::Title(title, locked.into()));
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
    qr: &'a mut invitation::InvitationQr,
) -> Line<'a, Press> {
    let cancel = |words: &str| Button::new(Look::Outline, words, Press::CancelInvitation);
    Line::Review(match invite {
        DeviceInvitation::Share { code, .. } => vec![
            Line::Strong("Pairing invitation".into()),
            Line::Text(
                "Sign in to the same account on the other device and check the invitation.".into(),
            ),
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
            let mut lines = vec![
                Line::Strong(format!("{name} · {role}")),
                Line::Text(format!(
                    "Confirm this name on the {kind} before granting access. {access}"
                )),
                Line::Buttons(vec![
                    Button::new(Look::Outline, "Doesn’t match", Press::Reject),
                    Button::new(Look::Primary, format!("Approve {kind}"), approve)
                        .when(online && !paused),
                ]),
            ];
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
        Ask::SignOut | Ask::Clear | Ask::Right(..) => return None,
    };
    Some(Line::Review(vec![
        Line::Strong(title),
        Line::Text(words.into()),
        Line::Buttons(buttons),
    ]))
}
