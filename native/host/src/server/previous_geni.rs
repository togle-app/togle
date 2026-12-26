//! A local desktop transfer, never a paired-device operation.
use super::table::Mutex;
use super::{Host, gate_closed};
use anyhow::{Result, ensure};
use togle_session::{Reply, geni_history::Previous};

fn check(host: &Host) -> Result<()> {
    ensure!(
        cfg!(debug_assertions) && std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
        "Conversation transfer is available only on Togle Native Dev desktops."
    );
    ensure!(
        !host.shutting_down
            && !gate_closed(host.update_gate.as_deref())
            && !host.geni.busy()
            && !host.assistant_phone_busy()?,
        "Wait for the current Geni request or app update to finish."
    );
    Ok(())
}

pub(super) fn read(host: &Mutex<Host>, request: Previous) -> Result<Reply> {
    let (scope, profile) = {
        let mut host = host.lock().unwrap();
        check(&host)?;
        let (id, scope) = host.geni.previous_target(&request.source)?;
        let profile = host.profiles.geni(&id)?;
        (scope, profile)
    };
    // A local account lookup may take a few seconds. No terminal or other
    // conversation waits for it. Reject a profile switch before committing.
    let identity = profile.previous_identity().map_err(|_| {
        anyhow::anyhow!(
            "Could not verify the selected ChatGPT subscription. No messages were copied."
        )
    })?;
    let host = host.lock().unwrap();
    check(&host)?;
    let result = host.geni.previous_history(&scope, identity, request)?;
    Ok(Reply::PreviousGeniHistory(result))
}
