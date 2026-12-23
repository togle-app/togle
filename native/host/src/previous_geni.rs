//! Dev-only helper. Message text must not appear in arguments or diagnostics.
use anyhow::{Result, ensure};
use std::io::{self, IsTerminal, Read};
use togle_native_host::Client;
use togle_session::{Action, Reply, SecretText};

pub(super) fn handle(client: &mut Client) -> Result<()> {
    ensure!(
        cfg!(debug_assertions) && !io::stdin().is_terminal(),
        "Use the Dev transfer helper."
    );
    let mut input = SecretText(String::new());
    io::stdin()
        .lock()
        .take(1_500_001)
        .read_to_string(&mut input.0)?;
    ensure!(
        input.0.len() <= 1_500_000,
        "The previous chat is too large."
    );
    let request = serde_json::from_str(&input.0)
        .map_err(|_| anyhow::anyhow!("Invalid previous conversation."))?;
    drop(input);
    match client.call(Action::PreviousGeniHistory { request })? {
        Reply::PreviousGeniHistory(report) => println!("{}", serde_json::to_string(&report)?),
        Reply::Error(message) => anyhow::bail!(message),
        _ => anyhow::bail!("Update Togle Native Dev to import the previous conversation."),
    }
    Ok(())
}
