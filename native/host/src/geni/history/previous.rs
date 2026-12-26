//! One-time transfer of the ordinary Ask Geni thread of a single ChatGPT
//! subscription. The previous app's API connections and mixed routes have
//! no equivalent proof here and cannot be inferred from a label.
use super::*;
use anyhow::Context;
use std::collections::BTreeSet;
use togle_session::geni_history::{Previous, PreviousResult};

fn valid_source(source: &str) -> bool {
    source == "chatgpt-default"
        || source.len() == 36
            && source.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
}

/// The earlier app named the owner of a thread with two digests, first of the
/// subscription and then of the account. Each takes an array of arguments.
fn owner(source: &str, user: &str, email: &str) -> Result<String> {
    ensure!(
        valid_source(source) && !user.is_empty() && !email.is_empty(),
        "Choose the original ChatGPT subscription."
    );
    let identity = serde_json::to_string(&(user, email))?;
    let manager = digest([(source, identity)])?;
    Ok(digest([&manager[..32]])?[..32].to_owned())
}

impl Geni {
    pub(crate) fn previous_target(&self, source: &str) -> Result<(String, String)> {
        ensure!(
            valid_source(source),
            "Choose the original ChatGPT subscription."
        );
        let connection = self.connection()?;
        let id = connection
            .profile
            .as_deref()
            .context("Select a signed-in Codex profile for Ask Geni.")?;
        let account = super::super::account::profile(&self.root, id)?;
        let stamp = crate::codex::allowance_key(&account, id)
            .context("Could not verify the selected profile.")?;
        let scope = digest((
            "previous-geni-target",
            &connection.context,
            super::super::account::account(&self.root, &connection)?,
            stamp,
        ))?;
        Ok((id.to_owned(), scope))
    }

    pub(crate) fn previous_history(
        &self,
        expected: &str,
        (user, email, workspace): (String, String, String),
        request: Previous,
    ) -> Result<PreviousResult> {
        let (_, scope) = self.previous_target(&request.source)?;
        ensure!(scope == expected && !workspace.is_empty(), "{CHANGED}");
        let owner = owner(&request.source, &user, &email)?;
        let context = self.connection()?.context.context(CHANGED)?;
        let (mut store, _) = Store::open(self, &context, None)?;
        let source = digest(("previous-geni-owner", &owner, &workspace))?;
        if let Some(saved) = &store.book.previous {
            ensure!(
                saved == &source,
                "A different conversation was already copied here."
            );
            return Ok(PreviousResult::AlreadyImported);
        }
        let Some(copy) = request.copy else {
            ensure!(request.review.is_none(), "{CHANGED}");
            return Ok(PreviousResult::Match { owner });
        };
        ensure!(
            copy.owner == owner,
            "The previous conversation belongs to another account."
        );
        let review = digest((
            "previous-geni-v1",
            expected,
            &source,
            store.revision(&context)?,
            &copy.turns,
        ))?;
        if let Some(confirmed) = &request.review {
            ensure!(confirmed == &review, "{CHANGED}");
        }
        let total = copy.turns.len();
        let keep = store.book.turns.len();
        let add = store.book.prepend_previous(source, copy.turns)?;
        if request.review.is_none() {
            return Ok(PreviousResult::Preview {
                add,
                keep,
                omitted: total - add,
                review,
            });
        }
        ensure!(
            self.previous_target(&request.source)?.1 == expected,
            "{CHANGED}"
        );
        store.save()?;
        Ok(PreviousResult::Imported { added: add })
    }
}

impl Book {
    fn prepend_previous(&mut self, source: String, mut turns: Vec<Entry>) -> Result<usize> {
        let mut ids: BTreeSet<_> = self.turns.iter().map(|t| t.id.as_str()).collect();
        ensure!(
            self.previous.is_none()
                && (1..=TURN_LIMIT).contains(&turns.len())
                && turns.iter().all(|turn| {
                    turn.id.len() == 32
                        && turn.id.bytes().all(|b| b.is_ascii_hexdigit())
                        && ids.insert(&turn.id)
                        && turn.at > 0
                        && !turn.question.trim().is_empty()
                        && !turn.answer.trim().is_empty()
                        && turn.question.len() <= 16_000
                        && turn.answer.len() <= 1_000_000
                        && turn.model.as_ref().is_none_or(|name| {
                            !name.trim().is_empty()
                                && name.len() <= 256
                                && !name.chars().any(char::is_control)
                        })
                }),
            "The copied conversation is invalid or incomplete."
        );
        // A new generation also rejects any delayed reply to a pre-import view.
        self.generation = new_context()?;
        self.previous = Some(source);
        let keep = self.turns.len();
        let available = TURN_LIMIT.saturating_sub(keep);
        turns.drain(..turns.len().saturating_sub(available));
        self.turns.splice(..0, turns);
        // The usual save path drops oldest turns. During import only the
        // incoming turns can be dropped, and preview reports exactly how many.
        while self.turns.len() > keep {
            if Zeroizing::new(serde_json::to_vec(&self)?).len() <= LIMIT {
                return Ok(self.turns.len() - keep);
            }
            self.turns.remove(0);
        }
        anyhow::bail!("The saved conversation has no room for additional complete turns.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::geni_history::PreviousCopy;

    const SOURCE: &str = "chatgpt-default";
    const OWNER: &str = "31680a35edfa7ed2e7eb6e8fe528db31";

    fn identity() -> (String, String, String) {
        (
            "user-demo".into(),
            "person@example.invalid".into(),
            "demo-workspace".into(),
        )
    }

    fn turn(n: u64) -> Entry {
        Entry {
            id: format!("{n:032x}"),
            at: n,
            question: format!("Test question {n}"),
            answer: "TEST-ANSWER".into(),
            model: Some("Model-X".into()),
        }
    }

    #[test]
    fn exact_source_identity_uses_the_earlier_apps_two_digests() {
        let (user, email, _) = identity();
        assert_eq!(owner(SOURCE, &user, &email).unwrap(), OWNER);
        assert_ne!(owner(SOURCE, "another", &email).unwrap(), OWNER);
        assert_ne!(
            owner(SOURCE, &user, "other@example.invalid").unwrap(),
            OWNER
        );
        assert_ne!(
            owner("12345678-1111-2222-3333-123456789abc", &user, &email).unwrap(),
            OWNER
        );
        assert!(owner("api:compat", &user, &email).is_err());
    }

    #[test]
    fn only_newest_complete_turns_fit_without_dropping_native_ones() {
        let mut book = Book {
            owner: "x".into(),
            generation: "old".into(),
            previous: None,
            turns: vec![turn(99)],
        };
        assert_eq!(
            book.prepend_previous("first".into(), (1..=30).map(turn).collect())
                .unwrap(),
            29
        );
        assert_eq!(book.turns[0].at, 2);
        assert_eq!(book.turns[29].at, 99);
        let mut large = turn(1);
        large.answer = "x".repeat(LIMIT);
        let mut book = Book {
            owner: "x".into(),
            generation: "old".into(),
            previous: None,
            turns: vec![turn(99)],
        };
        assert_eq!(
            book.prepend_previous("first".into(), vec![large, turn(2)])
                .unwrap(),
            1
        );
        assert_eq!(book.turns[1].at, 99);
    }

    #[test]
    fn preview_is_read_only_and_confirm_checks_account_workspace_copy_and_revision() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let profile = root.join("codex").join("work");
        std::fs::create_dir_all(&profile)?;
        std::fs::write(
            profile.join("togle-profile.json"),
            br#"{"provider":"codex","id":"work","name":"Work"}"#,
        )?;
        std::fs::write(
            profile.join("togle-account.json"),
            br#"{"kind":"chatgpt","user":"user-demo","workspace":"demo-workspace"}"#,
        )?;
        let vault = Vault::new(root)?;
        let result = (|| -> Result<()> {
            let geni = Geni::new(root.into());
            let context = geni.use_profile("work".into())?.context.unwrap();
            let (_, scope) = geni.previous_target(SOURCE)?;
            let read = || geni.history(&context, Command::Open { known: None });
            let original = read()?;
            let request = |review: Option<String>, n| Previous {
                source: SOURCE.into(),
                copy: Some(PreviousCopy {
                    owner: OWNER.into(),
                    turns: vec![turn(n)],
                }),
                review,
            };
            let preview = || -> Result<String> {
                let PreviousResult::Preview { review, add: 1, .. } =
                    geni.previous_history(&scope, identity(), request(None, 1))?
                else {
                    panic!()
                };
                Ok(review)
            };
            let key = preview()?;
            assert_eq!(read()?.at, original.at);
            assert!(read()?.turns.unwrap().is_empty());
            let mut wrong = identity();
            wrong.0 = "different".into();
            assert!(
                geni.previous_history(&scope, wrong, request(Some(key.clone()), 1))
                    .is_err()
            );
            let mut changed = identity();
            changed.2 = "other".into();
            assert!(
                geni.previous_history(&scope, changed, request(Some(key.clone()), 1))
                    .is_err()
            );
            assert!(
                geni.previous_history(&scope, identity(), request(Some(key.clone()), 2))
                    .is_err()
            );
            geni.history(&context, Command::Clear { at: original.at })?;
            assert!(
                geni.previous_history(&scope, identity(), request(Some(key), 1))
                    .is_err()
            );
            let key = preview()?;
            assert!(matches!(
                geni.previous_history(&scope, identity(), request(Some(key), 1))?,
                PreviousResult::Imported { added: 1 }
            ));
            assert!(matches!(
                geni.previous_history(&scope, identity(), request(None, 1))?,
                PreviousResult::AlreadyImported
            ));
            let saved = read()?;
            let turns = saved.turns.unwrap();
            assert_eq!(turns.len(), 1);
            assert_eq!(turns[0].question, "Test question 1");
            assert_eq!(turns[0].answer, "TEST-ANSWER");
            assert_eq!(turns[0].model.as_deref(), Some("Model-X"));
            geni.history(&context, Command::Clear { at: saved.at })?;
            assert!(matches!(
                geni.previous_history(&scope, identity(), request(None, 1))?,
                PreviousResult::AlreadyImported
            ));
            assert!(read()?.turns.unwrap().is_empty());
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }
}
