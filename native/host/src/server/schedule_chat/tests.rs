use super::*;
use std::path::Path;

fn scope(client: u64, account: &str) -> Scope {
    Scope {
        actor: Actor::Desktop(client),
        folder: Path::new("Work").into(),
        account: Some(account.into()),
        #[cfg(feature = "reach-setup")]
        phone: None,
    }
}
fn request(pending: &mut Pending) -> Result<String> {
    let Reply::Choose { ticket, .. } = pending.prepare(
        scope(7, "one"),
        Intent::Remove {
            title: "Test".into(),
        },
        Step::Choose(Vec::new()),
    )?
    else {
        unreachable!()
    };
    Ok(ticket)
}
#[test]
fn hold_expires_once_and_cannot_follow_a_client_or_account_change() -> Result<()> {
    let mut holds = Pending::default();
    let ticket = request(&mut holds)?;
    assert!(holds.take(&scope(8, "one"), &ticket).is_err());
    assert!(holds.take(&scope(7, "two"), &ticket).is_err());
    assert!(holds.take(&scope(7, "one"), &ticket).is_err());
    let old = request(&mut holds)?;
    let ticket = request(&mut holds)?;
    assert!(holds.take(&scope(7, "one"), &old).is_err());
    assert!(holds.take(&scope(7, "one"), &ticket).is_ok());
    assert!(holds.take(&scope(7, "one"), &ticket).is_err());
    let ticket = request(&mut holds)?;
    holds.0.get_mut(&Actor::Desktop(7)).unwrap().since -= LIFETIME;
    assert!(holds.take(&scope(7, "one"), &ticket).is_err());
    Ok(())
}
