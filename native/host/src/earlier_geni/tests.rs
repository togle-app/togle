use super::*;
use serde_json::{Value, json};

fn fixture() -> Value {
    json!({
        "source": "a".repeat(64),
        "turns": [
            [{"id": "1".repeat(32), "at": 101, "question": "Private garden notes",
              "answer": "The flowers are ready.", "model": "Model A"}, "inbox"],
            [{"id": "2".repeat(32), "at": 102, "question": "When is the delivery?",
              "answer": "On Friday.", "model": null}, null]
        ]
    })
}

#[test]
fn preview_does_not_write_and_only_the_reviewed_copy_can_be_saved() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let store = Store::at(folder.path())?;
    let mut input = fixture();
    let preview = store.import(&input.to_string())?;
    assert_eq!(preview["status"], "preview");
    assert_eq!(preview["count"], 2);
    assert_eq!(preview["links"], 1);
    assert!(!preview.to_string().contains("garden"));
    assert!(store.read()?.is_none());
    assert_eq!(fs::read_dir(folder.path())?.count(), 0);
    input["review"] = preview["review"].clone();
    for field in ["source", "answer", "link", "count"] {
        let mut changed = input.clone();
        match field {
            "source" => changed["source"] = json!("b".repeat(64)),
            "answer" => changed["turns"][0][0]["answer"] = json!("Changed"),
            "link" => changed["turns"][0][1] = json!("tasks"),
            _ => {
                changed["turns"].as_array_mut().unwrap().pop();
            }
        }
        assert!(store.import(&changed.to_string()).is_err());
        assert!(store.read()?.is_none());
    }
    let other = tempfile::tempdir()?;
    assert!(Store::at(other.path())?.import(&input.to_string()).is_err());
    assert_eq!(store.import(&input.to_string())?["status"], "archived");
    let saved = store.read()?.unwrap();
    assert_eq!(saved.turns.len(), 2);
    assert_eq!(saved.turns[0].0.question, "Private garden notes");
    assert_eq!(saved.turns[0].0.model.as_deref(), Some("Model A"));
    assert_eq!(saved.turns[0].1, Some(GeniScreen::Inbox));
    assert_eq!(saved.turns[1].1, None);
    assert!(saved.review.is_none());
    let encrypted = fs::read(&store.path)?;
    assert_eq!(fs::read_dir(folder.path())?.count(), 1);
    assert!(!String::from_utf8_lossy(&encrypted).contains("garden"));
    assert_eq!(
        store.import(&input.to_string())?["status"],
        "already_archived"
    );
    assert!(
        store
            .import(&json!({"source":"b".repeat(64),"turns":input["turns"]}).to_string())
            .is_err()
    );
    assert_eq!(fs::read(&store.path)?, encrypted);
    fs::write(other.path().join(FILE), encrypted)?;
    assert!(Store::at(other.path())?.read().is_err());
    Ok(())
}

#[test]
fn damaged_files_are_never_overwritten_by_an_old_confirmation() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let store = Store::at(folder.path())?;
    let mut input = fixture();
    input["review"] = store.import(&input.to_string())?["review"].clone();
    fs::write(&store.path, b"unreadable")?;
    assert!(store.read().is_err());
    assert!(store.import(&input.to_string()).is_err());
    assert_eq!(fs::read(&store.path)?, b"unreadable");
    Ok(())
}

#[test]
fn parsing_on_read_and_write_allows_only_complete_text_and_plain_page_links() {
    for page in ["inbox", "meetings", "tasks", "agents"] {
        let mut input = fixture();
        input["turns"][0][1] = json!(page);
        assert!(Archive::parse(&input.to_string()).is_ok());
    }
    for value in [
        json!("profiles"),
        json!("scheduled"),
        json!("other"),
        json!({"action":"open","screen":"inbox","draft":"unsafe"}),
    ] {
        let mut input = fixture();
        input["turns"][0][1] = value;
        assert!(Archive::parse(&input.to_string()).is_err());
    }
    let mut input = fixture();
    input["turns"][0][0]["work"] = json!({"run":"never"});
    assert!(Archive::parse(&input.to_string()).is_err());
    let mut input = fixture();
    input["turns"][0][0]["id"] = json!("2".repeat(32));
    assert!(Archive::parse(&input.to_string()).is_err());
    let mut input = fixture();
    input["turns"] = json!([]);
    assert!(Archive::parse(&input.to_string()).is_err());
}
