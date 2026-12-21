use super::*;

const ED25519_PKCS8: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];
const X25519_PKCS8: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20,
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpoIdentity<'a> {
    #[serde(flatten)]
    keys: DeviceKeys,
    sign_key: &'a str,
    agree_key: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpoBook<'a> {
    standing: &'a str,
    removed_device: Option<&'a str>,
    book: BookData,
    #[serde(borrow)]
    relay_pass: ExpoRelayPass<'a>,
}

#[derive(Deserialize)]
struct ExpoRelayPass<'a> {
    account: &'a str,
    pass: &'a str,
}

fn private_seed(encoded: &str, prefix: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>> {
    // The Expo crypto adapter emits this fixed-length PKCS#8 envelope.
    ensure!(encoded.len() == 64, "Invalid Expo device private key");
    let mut der = Zeroizing::new([0; 48]);
    let len = URL_SAFE_NO_PAD
        .decode_slice(encoded, &mut *der)
        .map_err(|_| anyhow!("Invalid Expo device private key"))?;
    ensure!(
        len == der.len() && der.starts_with(prefix),
        "Invalid Expo device private key"
    );
    let mut seed = Zeroizing::new([0; 32]);
    seed.copy_from_slice(&der[prefix.len()..]);
    Ok(seed)
}

// Expo's stored book pins the manager but omits the channel and endpoints.
pub(super) fn convert_membership(
    identity_record: &str,
    book_record: &str,
    account: &str,
    source_scope: &str,
    target_scope: &str,
    now: u64,
) -> Result<Zeroizing<String>> {
    ensure!(
        source_scope == target_scope && !target_scope.is_empty() && target_scope.len() <= 256,
        "The Expo pairing belongs to a different channel or relay"
    );
    ensure!(
        identity_record.len() <= 1024 && book_record.len() <= 256 * 1024,
        "The Expo pairing records are too large"
    );
    let saved_identity: ExpoIdentity = serde_json::from_str(identity_record)
        .map_err(|_| anyhow!("Could not read the Expo device identity"))?;
    let identity = {
        let signing = private_seed(saved_identity.sign_key, &ED25519_PKCS8)?;
        let agreement = private_seed(saved_identity.agree_key, &X25519_PKCS8)?;
        Identity::from_secret(&signing, &agreement)
    };
    ensure!(
        identity.public_keys() == saved_identity.keys,
        "The Expo device identity does not match its private keys"
    );
    let saved: ExpoBook = serde_json::from_str(book_record)
        .map_err(|_| anyhow!("Could not read the Expo device book"))?;
    ensure!(
        saved.standing == "member" && saved.removed_device.is_none(),
        "The Expo phone has no current membership"
    );
    ensure!(
        saved.relay_pass.account == account,
        "The Expo pairing belongs to a different account"
    );
    let manager_id = saved
        .book
        .owner
        .as_ref()
        .context("The manager is not pinned")?;
    let manager = saved
        .book
        .members
        .iter()
        .find(|pass| &pass.keys.device == manager_id)
        .context("The pinned manager is missing")?
        .keys
        .clone();
    let roster = Roster::open(manager.clone(), saved.book, now)?;
    let member = roster
        .trusted(&saved_identity.keys.device, now)
        .context("The Expo phone's signed membership is unavailable")?;
    ensure!(
        member.role == DeviceKind::Phone,
        "The Expo member is not a phone"
    );
    let relay_pass = MemberPass::verify(
        manager,
        account.to_owned(),
        saved.relay_pass.pass.to_owned(),
        &identity,
        DeviceKind::Phone,
        now,
    )?;
    JoinedDevice {
        roster,
        relay_pass,
        acknowledgement: String::new(),
    }
    .store_payload(&identity, target_scope, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        now: u64,
        scope: String,
        account: String,
        identity: serde_json::Value,
        membership: serde_json::Value,
        wrong_role: serde_json::Value,
        removed: String,
        revoked: serde_json::Value,
        mismatched_relay_pass: serde_json::Value,
    }

    impl Fixture {
        fn load() -> Result<Self> {
            Ok(serde_json::from_str(include_str!(
                "../../tests/legacy-phone-fixture.json"
            ))?)
        }

        fn convert(
            &self,
            identity: &serde_json::Value,
            book: &serde_json::Value,
        ) -> Result<Zeroizing<String>> {
            JoinedDevice::migrate_legacy_phone(
                &identity.to_string(),
                &book.to_string(),
                &self.account,
                &self.scope,
                &self.scope,
                self.now,
            )
        }
    }

    #[test]
    fn reopens_the_signed_expo_phone_with_its_existing_device_id() -> Result<()> {
        let fixture = Fixture::load()?;
        let migrated = fixture.convert(&fixture.identity, &fixture.membership)?;
        let (identity, joined) = JoinedDevice::restore(&migrated, &fixture.scope, fixture.now)?;
        let expected: DeviceKeys = serde_json::from_value(fixture.identity)?;
        assert_eq!(identity.public_keys(), expected);
        assert_eq!(joined.relay_pass.account_id(), fixture.account);
        assert!(joined.roster.was_removed(&fixture.removed));
        assert_eq!(
            joined.roster.owner().device,
            fixture.membership["book"]["owner"]
        );
        assert_eq!(
            joined.relay_pass.credentials().1,
            fixture.membership["relayPass"]["pass"]
        );
        Ok(())
    }

    #[test]
    fn rejects_a_different_account_scope_or_expired_lease() -> Result<()> {
        let fixture = Fixture::load()?;
        let identity = fixture.identity.to_string();
        let book = fixture.membership.to_string();
        for (account, scope, now) in [
            ("other-account", fixture.scope.as_str(), fixture.now),
            (
                fixture.account.as_str(),
                "native-dev|https://account.example.invalid|wss://other.example.invalid/v1",
                fixture.now,
            ),
            (
                fixture.account.as_str(),
                fixture.scope.as_str(),
                fixture.now + 7 * 86_400_000,
            ),
        ] {
            assert!(
                JoinedDevice::migrate_legacy_phone(
                    &identity,
                    &book,
                    account,
                    &fixture.scope,
                    scope,
                    now
                )
                .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn rejects_wrong_keys_unpinned_manager_and_invalid_membership() -> Result<()> {
        let fixture = Fixture::load()?;
        for (field, other) in [
            ("signKey", "agreeKey"),
            ("agreeKey", "signKey"),
            ("device", "sign"),
        ] {
            let mut identity = fixture.identity.clone();
            identity[field] = fixture.identity[other].clone();
            assert!(fixture.convert(&identity, &fixture.membership).is_err());
        }
        assert!(
            fixture
                .convert(&fixture.identity, &fixture.wrong_role)
                .is_err()
        );
        let mut book = fixture.membership.clone();
        book["standing"] = "removed".into();
        assert!(fixture.convert(&fixture.identity, &book).is_err());
        let mut book = fixture.membership.clone();
        book["book"]["removed"]
            .as_array_mut()
            .unwrap()
            .push(fixture.revoked.clone());
        assert!(fixture.convert(&fixture.identity, &book).is_err());
        let mut book = fixture.membership.clone();
        book["book"].as_object_mut().unwrap().remove("owner");
        assert!(fixture.convert(&fixture.identity, &book).is_err());
        let mut book = fixture.membership.clone();
        book["book"]["members"][1]["name"] = "Changed without the manager's signature".into();
        assert!(fixture.convert(&fixture.identity, &book).is_err());
        let mut book = fixture.membership.clone();
        book["relayPass"] = fixture.mismatched_relay_pass.clone();
        assert!(fixture.convert(&fixture.identity, &book).is_err());
        Ok(())
    }
}
