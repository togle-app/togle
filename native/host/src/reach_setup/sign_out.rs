//! Leaves the Togle account on this computer. The group and the keys of the
//! computer stay, so the same account can come back to them.
use super::{
    SIGN_IN, Signal,
    vault::{Record, Vault},
};
use anyhow::{Context, Result, ensure};
use togle_native_reach::Account;

pub(super) fn run(vault: &Vault, account: &Account, signal: &Signal) -> Result<String> {
    ensure!(
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
        "A server stays in the group until its managing computer removes it"
    );
    let one = SIGN_IN.lock().unwrap_or_else(|error| error.into_inner());
    let saved = vault
        .read(Record::Account)?
        .context("This computer is signed out already")?;
    vault.clear(Record::Account)?;
    drop(one);
    signal.leave();
    // The computer has left the account, also when the service can't be told.
    let told = account
        .restore(&saved)
        .and_then(|session| account.sign_out(&session));
    Ok(match told {
        Ok(()) => "Signed out of your Togle account",
        Err(_) => "Signed out here. The account service could not be reached.",
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_out_ends_the_connection_and_keeps_the_group() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        // The saved session belongs to another service, so the account can't
        // be told and nothing goes to the network.
        let account = Account::new("https://fixture.togle.app", "test-public")?;
        let session = serde_json::json!({"access": "access", "refresh": "refresh",
            "expires_at": 61_001, "email": "fixture@example.com", "user": "test-id",
            "origin": "https://gone.togle.app"});
        vault.save(Record::Account, &session.to_string())?;
        vault.save(Record::Membership, "group")?;
        let signal = Signal::default();
        assert!(!signal.take_left());
        let said = run(&vault, &account, &signal)?;
        assert!(said.starts_with("Signed out here"));
        assert!(vault.read(Record::Account)?.is_none());
        let group = vault.read(Record::Membership)?;
        assert_eq!(group.as_deref().map(String::as_str), Some("group"));
        assert!(signal.take_left() && !signal.take_left());
        assert!(run(&vault, &account, &signal).is_err());
        vault.remove_test_key()
    }
}
