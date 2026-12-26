use super::*;
use choices::{Choices, Provider};
use serde_json::json;

fn connection(context: &str) -> GeniConnection {
    GeniConnection {
        available: true,
        memory: true,
        history: true,
        model: Some("account-default".into()),
        profile: None,
        chat_model: None,
        assistant: None,
        context: Some(context.into()),
        storage: None,
        unavailable: false,
    }
}

#[test]
fn only_public_chat_choices_leave_the_provider() -> Result<()> {
    let mut list = Choices::default();
    list.extend(&json!({"data":[
        {"id":"record-id","model":"reasoning","displayName":"First choice","inputModalities":["text","image"],"description":"private"},
        {"id":"other","model":"reasoning","displayName":"Duplicate"},
        {"model":"internal","hidden":true},
        {"model":"voice","inputModalities":["audio"]},
        {"model":"sk-not-a-real-key-123456789"},
        {"model":"path/choice","displayName":"sk-not-a-real-key-123456789"},
        {"model":"has\nnewline"},{"model":"image-only"},{"model":"/invalid"},
        {"model":"plain","displayName":"See \u{202E}me"}
    ]}),Provider::Codex)?;
    assert_eq!(
        serde_json::to_value(list.finish())?,
        json!([
            {"id":"reasoning","label":"First choice"},
            {"id":"path/choice","label":"path/choice"},
            {"id":"plain","label":"plain"}
        ])
    );
    let mut list = Choices::default();
    list.extend(&json!({"data":[{"id":"text-embedding-small"},{"id":"gpt-image-1"},{"id":"dall-e-3"},
        {"id":"gpt-audio"},{"id":"tts-1"},{"id":"gpt-test","owned_by":"private","displayName":"private"}]}),Provider::Api)?;
    assert_eq!(
        serde_json::to_value(list.finish())?,
        json!([{"id":"gpt-test","label":"gpt-test"}])
    );
    Ok(())
}

#[test]
fn catalog_is_bounded_and_never_accepts_malformed_pages() -> Result<()> {
    for repeat in [1, 224] {
        let mut list = Choices::default();
        assert!(
            list.extend(&json!({"data":"error"}), Provider::Api)
                .is_err()
        );
        let records: Vec<_> = (0..600)
            .map(|i| json!({"id":format!("{}-{i}","a".repeat(repeat))}))
            .collect();
        list.extend(&json!({"data":records}), Provider::Api)?;
        let rows = list.finish();
        assert!(rows.len() <= 500 && !rows.is_empty());
        assert!(serde_json::to_vec(&rows)?.len() < 100 * 1024);
    }
    Ok(())
}

#[test]
fn choices_are_versioned_account_scoped_and_reset_works_offline() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let first = connection("first");
    let second = connection("second");
    let mut settings = Settings::read(root, &first)?;
    let at = settings.at()?;
    let mut list = Catalog {
        scope: settings.scope.clone(),
        ..Catalog::default()
    };
    let choice = Some("choice".to_owned());
    list.finish(Ok(vec![ModelOption {
        id: "choice".into(),
        label: "Friendly".into(),
    }]));
    assert!(settings.save(&at, Some("unlisted".into()), &list).is_err());
    let mut other = Settings::read(root, &second)?;
    assert!(other.save(&other.at()?, choice.clone(), &list).is_err());
    list.expires = Some(Instant::now());
    assert!(settings.save(&at, choice.clone(), &list).is_err());
    list.expires = Some(Instant::now() + LIFETIME);
    settings.save(&at, choice.clone(), &list)?;
    assert_eq!(current(root, &first)?.id, choice);
    assert_eq!(current(root, &second)?.id, None);
    assert_eq!(first.display_model(), Some("account-default"));
    let mut loaded = Settings::read(root, &first)?;
    assert!(loaded.save(&at, None, &list).is_err());
    loaded.save(&loaded.at()?, None, &Catalog::default())?;
    assert!(loaded.save(&at, choice, &list).is_err());
    assert_eq!(current(root, &first)?.id, None);
    loaded.record.write(&json!({}))?;
    assert!(current(root, &first).is_err());
    Ok(())
}
