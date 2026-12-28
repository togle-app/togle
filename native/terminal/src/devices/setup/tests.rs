use super::*;
use togle_session::Elsewhere;

#[test]
fn finishing_a_background_device_request_unblocks_reload_without_clearing_drafts() {
    let mut devices = Devices::default();
    assert!(!devices.pending_operation());
    devices.status = Some(DeviceSetup {
        busy: true,
        ..Default::default()
    });
    assert!(devices.pending_operation() && devices.has_unfinished_input());
    devices.status = Some(DeviceSetup {
        paired: true,
        ..Default::default()
    });
    assert!(!devices.pending_operation() && !devices.has_unfinished_input());
    devices.invitation = "unfinished".into();
    assert!(!devices.pending_operation() && devices.has_unfinished_input());
}

#[test]
fn an_empty_code_prompt_is_not_an_edit_but_replacement_names_are() {
    let mut devices = Devices {
        code_sent: true,
        ..Default::default()
    };
    assert!(!devices.has_unfinished_input());
    devices.code = "pending".into();
    assert!(devices.has_unfinished_input());
    devices.clear_fields();
    devices.status = Some(DeviceSetup {
        paired: true,
        ..Default::default()
    });
    devices.name = "Old computer".into();
    assert!(!devices.has_unfinished_input());
    devices.name_edited = true;
    assert!(devices.has_unfinished_input());
    devices.name.clear();
    assert!(!devices.has_unfinished_input());
}

#[test]
fn clearing_only_resets_local_fields_and_waits_for_setup_to_finish() {
    let mut devices = Devices {
        code_sent: true,
        ask: Some(Ask::Clear),
        code: "pending".into(),
        email: "form".into(),
        recovery: "entered".into(),
        invitation: "entered".into(),
        status: Some(DeviceSetup {
            busy: true,
            paired: true,
            membership_saved: true,
            email: Some("signed-in".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    devices.clear_fields();
    assert!(devices.has_local_fields());
    devices.status.as_mut().unwrap().busy = false;
    let sent = devices.plan(Press::Clear, &Context::default());
    assert!(sent.is_empty() && devices.ask.is_none());
    assert!(
        devices.code.is_empty()
            && devices.email.is_empty()
            && devices.invitation.is_empty()
            && devices.recovery.is_empty()
    );
    assert!(!devices.code_sent && !devices.has_unfinished_input());
    let status = devices.status.unwrap();
    assert!(status.paired && status.membership_saved);
    assert_eq!(status.email.as_deref(), Some("signed-in"));
}

#[test]
fn a_face_shows_the_letters_of_the_name() {
    let letters = [
        ("alex.morgan@northstar.example", "AM"),
        ("sam@northstar.example", "S"),
        ("a_b-c@northstar.example", "AB"),
    ];
    for (email, letters) in letters {
        assert_eq!(initials(email), letters);
    }
}

/// Signed in on a computer that is in no group yet.
fn solo() -> Devices {
    Devices {
        status: Some(DeviceSetup {
            available: true,
            name: Some("My computer".into()),
            email: Some("alex@northstar.example".into()),
            ..Default::default()
        }),
        renames: true,
        ..Default::default()
    }
}

/// The same computer once it manages a group.
fn manager(invite: Option<DeviceInvitation>) -> DeviceSetup {
    DeviceSetup {
        paired: true,
        membership_saved: true,
        shared_project: true,
        manager: Some(DeviceManager {
            online: true,
            invite,
        }),
        ..solo().status.unwrap()
    }
}

fn laptop(name: &str) -> togle_session::PairedHost {
    serde_json::from_value(serde_json::json!({ "device": "laptop", "name": name })).unwrap()
}

#[test]
fn only_confirmation_changes_what_this_computer_shares() {
    let mut devices = solo();
    let ctx = Context::default();
    let mut status = manager(None);
    status.hosts.push(laptop("Other computer"));
    status.project_sharing = Some(ProjectSharing::default());
    devices.receive(status);
    for choice in [
        ProjectSharing {
            folder: Some("work".into()),
            all_projects: false,
        },
        ProjectSharing {
            folder: Some("start".into()),
            all_projects: true,
        },
        ProjectSharing::default(),
    ] {
        assert!(devices.plan(Press::ApplySharing, &ctx).is_empty());
        let ask = Press::Ask(Some(Ask::Sharing(None, choice.clone())));
        assert!(devices.plan(ask.clone(), &ctx).is_empty());
        devices.plan(Press::Ask(None), &ctx);
        assert!(devices.plan(Press::ApplySharing, &ctx).is_empty());
        devices.plan(ask, &ctx);
        assert!(matches!(devices.plan(Press::ApplySharing, &ctx).as_slice(),
            [Action::SetProjectSharing { sharing }] if sharing == &choice));
    }
}

#[test]
fn a_folder_review_cannot_switch_to_another_device_or_the_entire_group() {
    let ctx = Context::default();
    let mut devices = solo();
    let mut status = manager(None);
    let one = ProjectSharing {
        folder: Some("repos".into()),
        all_projects: false,
    };
    status.project_sharing = Some(ProjectSharing::default());
    status.hosts.push(laptop("DESKTOP-LAB01"));
    status.phones.push(phone("Ari’s phone"));
    status.device_sharing = Some(
        [
            ("phone".into(), ProjectSharing::default()),
            ("laptop".into(), one.clone()),
        ]
        .into_iter()
        .collect(),
    );
    devices.receive(status.clone());
    let laptop = Some("laptop".to_owned());
    devices.choose(laptop.clone());
    // Reuse this device’s start folder when switching to all projects.
    devices.plan(
        Press::PickFolder {
            device: laptop.clone(),
            all_projects: true,
        },
        &ctx,
    );
    let all = ProjectSharing {
        all_projects: true,
        ..one.clone()
    };
    assert_eq!(devices.ask, Some(Ask::Sharing(laptop.clone(), all.clone())));
    assert!(matches!(devices.plan(Press::ApplySharing, &ctx).as_slice(),
        [Action::SetDeviceSharing { device, sharing }] if device == "laptop" && sharing == &all));
    devices.choose(Some("phone".into()));
    devices.ask = Some(Ask::Sharing(laptop.clone(), all.clone()));
    assert!(devices.plan(Press::ApplySharing, &ctx).is_empty());
    devices.ask = Some(Ask::Sharing(Some("phone".into()), one.clone()));
    assert!(matches!(devices.plan(Press::ApplySharing, &ctx).as_slice(),
        [Action::SetDeviceSharing { device, sharing }] if device == "phone" && sharing == &one));
    devices.choose(laptop.clone());
    devices.ask = Some(Ask::Sharing(laptop, all));
    status.hosts.clear();
    status.device_sharing.as_mut().unwrap().remove("laptop");
    devices.receive(status);
    assert!(devices.plan(Press::ApplySharing, &ctx).is_empty());
}

fn phone(name: &str) -> togle_session::PairedPhone {
    let fields = serde_json::json!({ "device": "phone", "name": name, "chat": false });
    serde_json::from_value(fields).unwrap()
}

fn named(devices: &mut Devices, name: &str) {
    devices.form.as_mut().unwrap().name = name.into();
}

#[test]
fn join_uses_the_detected_name_and_preserves_edits_across_refreshes() {
    let ctx = Context::default();
    let mut devices = Devices::default();
    let state = solo().status.unwrap();
    devices.receive(state.clone());
    assert_eq!(devices.name, "My computer");
    let _ = devices.page(&[], &|_| Vec::new());
    assert!(!devices.has_unfinished_input());
    devices.invitation = "fixture".into();
    let actions = devices.plan(Press::Join, &ctx);
    assert!(matches!(actions.as_slice(),
        [Action::JoinDeviceGroup { name, replace: false, .. }] if name == "My computer"
    ));
    devices.name = "Office Mac".into();
    devices.receive(state);
    let _ = devices.page(&[], &|_| Vec::new());
    assert_eq!(devices.name, "Office Mac");
    assert!(devices.has_unfinished_input());
    devices.clear_fields();
    assert_eq!(devices.name, "My computer");
    assert!(!devices.has_unfinished_input());
}

#[test]
fn joining_with_only_an_invitation_uses_the_name_in_the_placeholder() {
    let ctx = Context::default();
    for (press, replace) in [(Press::Join, false), (Press::Replace, true)] {
        let mut devices = solo();
        devices.name = "  ".into();
        assert!(devices.plan(press.clone(), &ctx).is_empty());
        devices.invitation = "fixture invitation".into();
        devices.status.as_mut().unwrap().busy = true;
        assert!(devices.plan(press.clone(), &ctx).is_empty());
        devices.status.as_mut().unwrap().busy = false;
        assert!(matches!(devices.plan(press, &ctx).as_slice(),
            [Action::JoinDeviceGroup { name, invitation, replace: replacing }]
                if name == "My computer" && invitation.0 == "fixture invitation" && *replacing == replace
        ));
        assert!(devices.invitation.is_empty());
    }
}

#[test]
fn an_unknown_computer_starts_with_the_same_suggestion_for_joining_and_inviting() {
    let mut devices = Devices::default();
    let mut status = solo().status.unwrap();
    status.name = None;
    devices.receive(status);
    let default = devices.name.clone();
    assert!(!default.is_empty());
    let ctx = Context::default();
    devices.plan(Press::Add, &ctx);
    assert!(matches!(devices.plan(Press::Submit, &ctx).as_slice(),
        [Action::CreateDeviceGroup { name }] if name == &default
    ));
}

#[test]
fn the_dropdown_lists_actual_devices_and_never_invites_an_existing_member() {
    let mut status = manager(None);
    status.name = Some("Studio-Mac".into());
    status.hosts = vec![laptop("DESKTOP-LAB01")];
    status.phones = vec![phone("Ari’s phone")];
    status.account_devices = ["Studio-Mac", "desktop-lab01", "Studio Mini", "studio mini"]
        .map(|name| togle_session::AccountDevice {
            name: name.into(),
            phone: false,
        })
        .into();
    let choices = page::device_choices(&status, false);
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0].0, "DESKTOP-LAB01");
    assert_eq!(choices[0].2, Press::Choose(Some("laptop".into())));
    assert_eq!(choices[1].2, Press::AccountDevice("Studio Mini".into()));
    let phones = page::device_choices(&status, true);
    assert_eq!(phones.len(), 1);
    assert_eq!(phones[0].0, "Ari’s phone");
    assert_eq!(phones[0].2, Press::Choose(Some("phone".into())));
    assert!(page::device_choices(&manager(None), false).is_empty());
    let mut devices = solo();
    let ctx = Context::default();
    devices.receive(status);
    devices.plan(Press::Add, &ctx);
    assert!(devices.plan(choices[0].2.clone(), &ctx).is_empty());
    assert!(devices.form.is_none() && devices.adding.is_none());
    assert_eq!(devices.chosen.as_deref(), Some("laptop"));
}

#[test]
fn an_account_name_never_renames_or_approves_a_different_device() {
    let mut devices = solo();
    let ctx = Context::default();
    devices.receive(manager(None));
    devices.plan(Press::Add, &ctx);
    assert!(
        devices
            .plan(Press::AccountDevice("Studio Mini".into()), &ctx)
            .is_empty()
    );
    devices.plan(Press::Submit, &ctx);
    assert!(devices.adding.as_ref().unwrap().name.is_none());
    devices.receive(manager(Some(DeviceInvitation::Review {
        device: "other".into(),
        name: "Different computer".into(),
        role: "Computer".into(),
        expires_at: 1,
    })));
    assert!(
        devices
            .plan(Press::Approve("other".into()), &ctx)
            .is_empty()
    );
    assert!(devices.joins.is_none());
}

#[test]
fn choosing_a_phone_fills_the_name_and_still_requires_the_matching_review() {
    let (mut devices, ctx) = (solo(), Context::default());
    let mut status = manager(None);
    status.account_directory = Some(togle_session::DeviceDirectory::Ready);
    status.account_devices.push(togle_session::AccountDevice {
        name: "Studio Phone".into(),
        phone: true,
    });
    let options = page::device_choices(&status, true);
    assert_eq!(options.len(), 1);
    assert!(page::device_choices(&status, false).is_empty());
    devices.receive(status);
    devices.plan(Press::Add, &ctx);
    devices.plan(Press::Kind(true), &ctx);
    assert!(devices.plan(options[0].2.clone(), &ctx).is_empty());
    assert_eq!(devices.form.as_ref().unwrap().name, "Studio Phone");
    assert!(matches!(
        devices.plan(Press::Submit, &ctx).as_slice(),
        [Action::ManageDevices {
            request: ManageDevices::Invite
        }]
    ));
    let review = |role: &str| {
        manager(Some(DeviceInvitation::Review {
            device: "new".into(),
            name: "Studio Phone".into(),
            role: role.into(),
            expires_at: 1,
        }))
    };
    devices.receive(review("Computer"));
    assert!(devices.plan(Press::Approve("new".into()), &ctx).is_empty());
    devices.receive(review("Phone"));
    assert!(devices.follow().is_empty());
    assert!(devices.joins.is_none());
    assert!(matches!(
        devices.plan(Press::Approve("new".into()), &ctx).as_slice(),
        [Action::ManageDevices { request: ManageDevices::Approve { device } }] if device == "new"
    ));
}

#[test]
fn a_blank_nickname_keeps_the_name_confirmed_on_both_devices() {
    for (phone_kind, role, name) in [(false, "Computer", "Studio Mac"), (true, "Phone", "iPhone")] {
        let (mut devices, ctx) = (solo(), Context::default());
        devices.receive(manager(None));
        devices.plan(Press::Add, &ctx);
        devices.plan(Press::Kind(phone_kind), &ctx);
        assert_eq!(devices.form_problem(), None);
        assert!(matches!(
            devices.plan(Press::Submit, &ctx).as_slice(),
            [Action::ManageDevices {
                request: ManageDevices::Invite
            }]
        ));
        devices.receive(manager(Some(DeviceInvitation::Review {
            device: if phone_kind { "phone" } else { "laptop" }.into(),
            name: name.into(),
            role: role.into(),
            expires_at: 1,
        })));
        assert!(devices.follow().is_empty());
        let id = devices.chosen.clone().unwrap();
        devices.plan(Press::Approve(id), &ctx);
        let mut joined = manager(None);
        if phone_kind {
            joined.phones.push(phone(name));
        } else {
            joined.hosts.push(laptop(name));
        }
        devices.receive(joined);
        assert_eq!(devices.ask, Some(Ask::Paired(name.into(), phone_kind)));
        assert!(devices.follow().is_empty() && devices.adding.is_none());
    }
}

#[test]
fn choosing_a_nickname_never_invites_or_renames_a_device() {
    let (mut devices, ctx) = (solo(), Context::default());
    devices.plan(Press::Add, &ctx);
    assert!(
        devices
            .plan(Press::AccountDevice("Work laptop".into()), &ctx)
            .is_empty()
    );
    assert_eq!(devices.form.as_ref().unwrap().name, "Work laptop");
    assert!(devices.adding.is_none());
    devices.plan(Press::Kind(true), &ctx);
    assert!(devices.form.as_ref().unwrap().name.is_empty());
    devices.plan(Press::Rename(None), &ctx);
    named(&mut devices, "  ");
    assert!(devices.form_problem().is_some());
    assert!(devices.plan(Press::Submit, &ctx).is_empty());
}

#[test]
fn a_new_computer_gets_a_group_an_invitation_and_its_name() {
    let (mut devices, ctx) = (solo(), Context::default());
    assert!(devices.plan(Press::Add, &ctx).is_empty());
    // Two devices can't share a name.
    named(&mut devices, "my computer");
    assert!(devices.form_problem().is_some());
    assert!(devices.plan(Press::Submit, &ctx).is_empty());
    named(&mut devices, " Work laptop ");
    let sent = devices.plan(Press::Submit, &ctx);
    assert!(matches!(
        sent.as_slice(),
        [Action::CreateDeviceGroup { name }] if name == "My computer"
    ));
    devices.receive(manager(None));
    assert!(matches!(
        devices.follow().as_slice(),
        [Action::ManageDevices {
            request: ManageDevices::Invite
        }]
    ));
    let code = SecretText("togle-pair:fixture".into());
    devices.receive(manager(Some(DeviceInvitation::Share {
        code,
        expires_at: 1,
    })));
    assert!(devices.follow().is_empty());
    devices.receive(manager(Some(DeviceInvitation::Review {
        device: "laptop".into(),
        name: "DESKTOP-4".into(),
        role: "Computer".into(),
        expires_at: 1,
    })));
    devices.plan(Press::Approve("laptop".into()), &ctx);
    let mut joined = manager(None);
    joined.hosts = vec![laptop("DESKTOP-4")];
    devices.receive(joined);
    assert_eq!(devices.ask, Some(Ask::Paired("Work laptop".into(), false)));
    assert!(matches!(
        devices.follow().as_slice(),
        [Action::ManageDevices {
            request: ManageDevices::Rename { device: Some(device), name },
        }] if device == "laptop" && name == "Work laptop"
    ));
    assert!(devices.follow().is_empty());
}

#[test]
fn an_invitation_that_ends_forgets_the_name() {
    let (mut devices, ctx) = (solo(), Context::default());
    devices.receive(manager(None));
    devices.plan(Press::Add, &ctx);
    named(&mut devices, "Work laptop");
    assert!(matches!(
        devices.plan(Press::Submit, &ctx).as_slice(),
        [Action::ManageDevices {
            request: ManageDevices::Invite
        }]
    ));
    let code = SecretText("togle-pair:fixture".into());
    devices.receive(manager(Some(DeviceInvitation::Share {
        code,
        expires_at: 1,
    })));
    assert!(devices.adding.is_some());
    devices.receive(manager(None));
    assert!(devices.adding.is_none());
}

#[test]
fn renaming_this_computer_needs_no_group() {
    let (mut devices, ctx) = (solo(), Context::default());
    assert!(devices.can_rename(None));
    devices.plan(Press::Rename(None), &ctx);
    assert_eq!(devices.form.as_ref().unwrap().name, "My computer");
    assert!(devices.form_problem().is_none() && !devices.has_local_fields());
    named(&mut devices, "Desk");
    assert!(matches!(
        devices.plan(Press::Submit, &ctx).as_slice(),
        [Action::ManageDevices {
            request: ManageDevices::Rename { device: None, name },
        }] if name == "Desk"
    ));
    // A member that does not manage the group can't sign a new name.
    let status = devices.status.as_mut().unwrap();
    (status.paired, status.membership_saved) = (true, true);
    assert!(!devices.can_rename(None));
    // An older host can't keep one.
    let mut away = manager(None);
    away.manager.as_mut().unwrap().online = false;
    for status in [manager(None), away] {
        devices.status = Some(status);
        assert!(devices.can_rename(None) && devices.can_rename(Some("phone")));
    }
    devices.renames = false;
    assert!(!devices.can_rename(None));
}

#[test]
fn a_group_takes_one_phone() {
    let (mut devices, ctx) = (solo(), Context::default());
    let mut status = manager(None);
    status.phones = vec![phone("Pixel 9")];
    devices.receive(status);
    devices.plan(Press::Add, &ctx);
    devices.plan(Press::Kind(true), &ctx);
    assert_eq!(devices.form_problem(), Some(ONE_PHONE));
    named(&mut devices, "Tablet");
    assert_eq!(devices.form_problem(), Some(ONE_PHONE));
    assert!(devices.plan(Press::Submit, &ctx).is_empty());
    // A computer can still join.
    devices.plan(Press::Kind(false), &ctx);
    named(&mut devices, "Work laptop");
    assert_eq!(devices.form_problem(), None);
}

#[test]
fn the_page_turns_to_a_device_that_waits_for_a_yes() {
    let mut devices = solo();
    devices.receive(manager(None));
    let review = DeviceInvitation::Review {
        device: "phone".into(),
        name: "Personal phone".into(),
        role: "Phone".into(),
        expires_at: 1,
    };
    devices.receive(manager(Some(review.clone())));
    assert_eq!(devices.chosen.as_deref(), Some("phone"));
    // Someone looks at this computer while the request stays.
    devices.choose(None);
    devices.receive(manager(Some(review.clone())));
    assert_eq!(devices.chosen, None);
    devices.choose(Some("phone".into()));
    // Once it is answered, the page is back at this computer.
    let mut approved = manager(None);
    approved.phones = vec![phone("Personal phone")];
    devices.receive(approved);
    assert_eq!(devices.chosen, None);
}

#[test]
fn another_device_asks_for_access_and_nothing_else_does() {
    let mut devices = solo();
    assert!(devices.can_add() && !devices.needs_access());
    // The account doesn't include it, and the relay said nothing yet.
    devices.allow(false, false);
    assert!(devices.needs_access() && !devices.blocked() && !devices.can_add());
    // The button stays, because it tells what is missing.
    assert!(devices.offers_adding());
    devices.allow(true, true);
    assert!(devices.blocked() && devices.offers_adding());
    devices.allow(false, true);
    assert!(devices.can_add());
    devices.status.as_mut().unwrap().email = None;
    assert!(devices.blocked() && devices.offers_adding());
}

#[test]
fn a_refused_first_group_opens_the_offer_once() {
    let mut devices = solo();
    devices.failed = Some(Instant::now());
    // Something else went wrong, so no offer opens.
    assert!(!devices.refused());
    devices.allow(true, true);
    assert!(devices.refused());
    assert!(!devices.refused());
}

/// PLN cancel: the end of Pro pauses the access, and this computer still takes
/// a device out of its group. When that fails, nothing says that it is gone.
#[test]
fn a_device_leaves_the_group_while_the_access_is_paused() {
    let mut status = manager(None);
    status.manager.as_mut().unwrap().online = false;
    status.phones = vec![phone("Pixel")];
    let mut devices = solo();
    devices.receive(status);
    devices.allow(true, false);
    devices.choose(Some("phone".into()));
    devices.ask = Some(Ask::Remove("phone".into()));
    let sent = devices.plan(Press::Remove("phone".into()), &Context::default());
    assert!(matches!(sent[..], [Action::ManageDevices { .. }]));
    assert_eq!(devices.ask, Some(Ask::Removed("Pixel".into(), true)));
    devices.failed_with("Togle did not answer. Try again.".into());
    assert_eq!(devices.ask, None);
}

/// The words between the parts of the page.
fn said(devices: &mut Devices) -> Vec<String> {
    use togle_native_terminal::pages::settings::Part;
    let page = devices.page(&[], &|_| Vec::new());
    let words = page.into_iter().filter_map(|part| match part {
        Part::Line(Line::Small(words)) => Some(words),
        _ => None,
    });
    words.collect()
}

/// The new address of a service must not look like a lost group. The page says
/// what is kept, and the steps for this service stay open.
#[test]
fn the_page_says_that_the_pairing_of_another_service_is_kept() {
    let kept = "This computer is paired through another Togle service. That pairing is kept. After more than a day without it, devices of that group may have to pair again.";
    let mut devices = solo();
    assert!(said(&mut devices).is_empty());
    let status = devices.status.as_mut().unwrap();
    status.elsewhere = Some(Elsewhere::Pairing);
    assert_eq!(said(&mut devices), [format!("{kept} {START_HERE}")]);
    assert!(devices.can_add());
    devices.status.as_mut().unwrap().email = None;
    assert_eq!(said(&mut devices), [format!("{kept} {USE_THIS_ONE}")]);
    // A sign-in alone is no group.
    let status = devices.status.as_mut().unwrap();
    status.elsewhere = Some(Elsewhere::SignIn);
    let words = said(&mut devices);
    assert!(words[0].contains("That sign-in is kept.") && !words[0].contains("paired"));
}
