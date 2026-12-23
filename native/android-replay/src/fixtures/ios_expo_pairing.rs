#[cfg(all(target_os = "ios", debug_assertions))]
#[allow(dead_code)] // Exercise the shipped vault without the rest of the workspace.
#[path = "../phone/vault_ios.rs"]
mod vault;

#[cfg(all(target_os = "ios", debug_assertions))]
const EXPO_BETA_SCOPE: &str =
    "native-beta|https://ipqnsfzjepjhdbbpwjfu.supabase.co|wss://togle-courier.togle.app/v1";

#[cfg(all(target_os = "ios", debug_assertions))]
fn device_channel() -> &'static str {
    "beta"
}

#[cfg(all(target_os = "ios", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    struct Fixture;
    impl eframe::App for Fixture {
        fn update(&mut self, context: &eframe::egui::Context, _frame: &mut eframe::Frame) {
            eframe::egui::CentralPanel::default().show(context, |ui| {
                ui.label("Expo pairing fixture");
            });
        }
    }
    eframe::run_native(
        "Expo pairing fixture",
        eframe::NativeOptions::default(),
        Box::new(|_| {
            // Launch through the usual iOS UIKit lifecycle. This executable is
            // separate from the distributable and its checks compile only in debug.
            recover_pairing()?;
            eprintln!("Same-app Expo Keychain recovery passed");
            Ok(Box::new(Fixture))
        }),
    )?;
    Ok(())
}

#[cfg(all(target_os = "ios", debug_assertions))]
fn recover_pairing() -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use togle_native_reach::{Account, DeviceKeys, JoinedDevice};
    use vault::{Record, Vault};

    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../reach/tests/legacy-phone-fixture.json"
    ))?;
    let at = fixture["now"].as_u64().context("Missing fixture time")?;
    let user = fixture["account"]
        .as_str()
        .context("Missing fixture user")?;
    let expected: DeviceKeys = serde_json::from_value(fixture["identity"].clone())?;
    let origin = "https://ipqnsfzjepjhdbbpwjfu.supabase.co";
    let account = Account::new(origin, "sb_publishable_fixture_only")?;
    let restore_session = |user: &str| {
        // Use a synthetic session for the isolated Keychain fixture.
        account.restore(
            &serde_json::json!({
                "access": "fixture", "refresh": "fixture", "email": "test@example.invalid",
                "user": user, "origin": origin, "expires_at": at + 600_000,
            })
            .to_string(),
        )
    };
    let session = restore_session(user)?;
    let root = tempfile::tempdir()?;
    let vault = Vault::new(root.path().into());
    let record = Record::Membership;
    vault.recover_expo_pairing(&restore_session("different-user")?, EXPO_BETA_SCOPE, at)?;
    vault.recover_expo_pairing(&session, "native-production", at)?;
    ensure!(
        vault.read(record)?.is_none(),
        "Recovered another scope or account"
    );
    vault.recover_expo_pairing(&session, EXPO_BETA_SCOPE, at)?;
    let saved = vault.read(record)?.context("The pairing was not saved")?;
    let (identity, joined) = JoinedDevice::restore(&saved, EXPO_BETA_SCOPE, at)?;
    assert_eq!(identity.public_keys(), expected);
    assert_eq!(joined.relay_pass.account_id(), user);
    let path = root.path().join("paired-membership");
    let encrypted = std::fs::read(&path)?;
    vault.recover_expo_pairing(&session, EXPO_BETA_SCOPE, at)?;
    assert_eq!(
        std::fs::read(&path)?,
        encrypted,
        "Rewrote the saved Native pairing"
    );
    for (record, field) in [("reach-identity", "identity"), ("reach-book", "membership")] {
        let service = format!("app.togle.mobile.v1:account:{user}:{record}");
        let entry = keyring::Entry::new(&service, "Togle")?;
        let legacy = entry.get_secret()?;
        let parsed: serde_json::Value = serde_json::from_slice(&legacy)?;
        assert_eq!(parsed, fixture[field]);
    }
    Ok(())
}

#[cfg(not(all(target_os = "ios", debug_assertions)))]
fn main() {
    panic!("Build the Expo pairing fixture in debug mode for an iPhone simulator");
}
