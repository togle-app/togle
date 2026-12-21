// Only built by the isolated Apple simulator rehearsal.
use super::{
    ACCOUNT, PUBLIC, Phone, RELAY, Record, Vault, device_channel, device_scope, now, task_list,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::path::Path;

fn scenario() -> Option<&'static str> {
    std::env::args().find_map(|arg| match arg.as_str() {
        "--rehearsal-pairing" => Some("pairing"),
        "--rehearsal-personal" => Some("personal"),
        "--rehearsal-other-account" => Some("other-account"),
        "--rehearsal-reopened" => Some("reopened"),
        _ => None,
    })
}

const PRIMARY: (&str, &str, &str) = (
    "fixture-primary",
    "primary@example.test",
    "Review the launch checklist",
);
const OTHER: (&str, &str, &str) = ("fixture-other", "other@example.test", "Plan the team lunch");

pub(super) fn seed(root: &Path) -> Result<()> {
    let Some(stage) = scenario() else {
        return Ok(());
    };
    ensure!(
        device_channel() == "dev"
            && ACCOUNT == Some("http://127.0.0.1:55431")
            && PUBLIC == Some("sb_publishable_native_ci_fixture_only"),
        "Use the isolated Dev simulator fixture"
    );
    let origin = ACCOUNT.context("Fixture account origin missing")?;
    let scoped = device_scope(origin, RELAY.context("Fixture relay missing")?);
    let vault = Vault::new(root.to_path_buf());
    for (id, _, title) in [PRIMARY, OTHER] {
        let mut tasks = task_list::PersonalTasks::new(scoped.clone(), id.into());
        let stored = vault.read(Record::PersonalTasks)?;
        tasks.load(stored.as_deref().map(String::as_str));
        if tasks.needs_import() {
            tasks.import_expo(
                &json!([{"id":"fixture-task","title":title,"done":false}]).to_string(),
                |value| vault.save(Record::PersonalTasks, value).is_ok(),
            );
        }
        ensure!(
            tasks.available() && !tasks.needs_import(),
            "Fixture tasks could not be stored"
        );
    }
    let (user, email, _) = if stage == "other-account" {
        OTHER
    } else {
        PRIMARY
    };
    vault.save(
        Record::Account,
        &json!({
            "access": "fixture-local", "refresh": "fixture-local", "expires_at": now()? + 3_600_000,
            "email": email, "user": user, "origin": origin,
        })
        .to_string(),
    )
}

pub(super) fn ready(phone: &mut Phone) {
    let Some(stage) = scenario() else { return };
    let (user, email, _) = if stage == "other-account" {
        OTHER
    } else {
        PRIMARY
    };
    assert_eq!(phone.account.as_deref(), Some(email));
    assert!(phone.devices.is_empty());
    assert!(phone.personal_tasks.as_ref().is_some_and(|tasks| {
        tasks.scope().1 == user && tasks.available() && !tasks.needs_import()
    }));
    if stage != "pairing" {
        phone.open_phone_tasks();
    }
    eprintln!("The Dev simulator reached {stage} with its scoped local account");
}
