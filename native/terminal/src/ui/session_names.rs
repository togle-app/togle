//! Device-local labels for agent sessions. Build from the complete report
//! before filtering. Only the original host and key can select a session.
use togle_session::{AgentGroups, DisplayNames, Session, SharedSession};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct SessionNames {
    titles: DisplayNames,
}
impl SessionNames {
    pub fn new<K: ToString, T: AsRef<str>>(rows: impl IntoIterator<Item = (K, T)>) -> Self {
        Self {
            titles: DisplayNames::sessions(rows),
        }
    }

    pub fn local(rows: &[Session], groups: &AgentGroups) -> Self {
        Self::new(
            rows.iter()
                .filter(|row| row.agent_item())
                .map(|row| (row.id, groups.title(row))),
        )
    }

    pub fn paired(rows: &[SharedSession]) -> Self {
        Self::new(
            rows.iter()
                .filter(|row| super::is_agent_report(&row.agent, row.can_read))
                .map(|row| (&row.key, &row.title)),
        )
    }

    pub fn display<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.titles.display(key, fallback)
    }

    pub fn session<'a>(&'a self, row: &'a Session) -> &'a str {
        self.display(
            &row.id.to_string(),
            row.label.as_deref().unwrap_or("Agent session"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn long_keys_are_short_without_truncating_the_agent_title_or_merging_collisions() {
        let keys = ["1125899906842625", "1125899906852625", "1125899906852626"];
        let names = SessionNames::new(keys.map(|key| (key, "Pairing")));
        let labels: BTreeSet<_> = keys
            .iter()
            .map(|key| names.display(key, "Pairing"))
            .collect();
        assert_eq!(labels.len(), 3);
        for label in labels {
            let (number, title) = label.split_once(" · ").unwrap();
            assert_eq!(title, "Pairing");
            assert!(number.len() <= 7);
        }
        let collision = SessionNames::new([("1000001", "One"), ("2000001", "One")]);
        assert_eq!(collision.display("1000001", ""), "#1 · One");
        assert_eq!(collision.display("2000001", ""), "#2 · One");
    }

    #[test]
    fn same_names_are_distinct_in_any_order_without_exposing_opaque_keys() {
        let rows = [
            ("8", "Work"),
            ("12", "work "),
            ("private-a", "Notes"),
            ("private-b", "Notes"),
            ("17", "Only"),
        ];
        for names in [
            SessionNames::new(rows),
            SessionNames::new(rows.into_iter().rev()),
        ] {
            assert_eq!(names.display("8", "Work"), "#8 · Work");
            assert_eq!(names.display("12", "work"), "#12 · work");
            assert_eq!(names.display("private-b", "Notes"), "#2 · Notes");
            assert_eq!(names.display("private-a", "Notes"), "#1 · Notes");
            assert_eq!(names.display("17", "Only"), "Only");
        }
    }
}
