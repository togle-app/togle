//! Presentation only. Number a full roster before any search or filtering.
//! Actions, saved preferences and drafts always carry their original keys.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct DisplayNames {
    titles: BTreeMap<String, String>,
}

impl DisplayNames {
    pub fn devices<K: ToString, T: AsRef<str>>(rows: impl IntoIterator<Item = (K, T)>) -> Self {
        Self::build(rows, true)
    }
    pub fn sessions<K: ToString, T: AsRef<str>>(rows: impl IntoIterator<Item = (K, T)>) -> Self {
        Self::build(rows, false)
    }

    fn build<K: ToString, T: AsRef<str>>(
        rows: impl IntoIterator<Item = (K, T)>,
        devices: bool,
    ) -> Self {
        let mut titles = BTreeMap::new();
        for (key, title) in rows {
            let key = key.to_string();
            let title = title.as_ref().trim();
            if !key.is_empty() && !title.is_empty() {
                titles.insert(key, title.to_owned());
            }
        }
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (key, title) in &titles {
            groups
                .entry(title.to_lowercase())
                .or_default()
                .push(key.clone());
        }
        // A named device or session might already be called "#1 · Work".
        // Reserve the real names before choosing any display numbers.
        let mut taken: BTreeSet<_> = groups.keys().cloned().collect();
        for (name, keys) in groups {
            let reserved = devices
                && matches!(
                    name.as_str(),
                    "this computer"
                        | "this phone"
                        | "this device"
                        | "this desktop"
                        | "this host"
                        | "all devices"
                );
            if keys.len() == 1 && !reserved {
                continue;
            }
            let short = if devices { None } else { suffixes(&keys) };
            let mut ordinal = 1u64;
            for (index, key) in keys.into_iter().enumerate() {
                let Some(title) = titles.get_mut(&key) else {
                    continue;
                };
                let mut number = short.as_ref().map_or(ordinal, |ids| ids[index]);
                while !taken.insert(format!("#{number} · {name}")) {
                    number += 1;
                }
                ordinal = number + 1;
                title.insert_str(0, &format!("#{number} · "));
            }
        }
        Self { titles }
    }

    pub fn display<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.titles.get(key).map_or(fallback, String::as_str)
    }
}

// A new CLI has a 16-digit host ID. Use a short numeric suffix if it is
// unique within this group, extending it on collision. Legacy opaque keys
// and groups without a unique short suffix get report-local ordinals.
fn suffixes(keys: &[String]) -> Option<Vec<u64>> {
    let ids: Vec<u64> = keys
        .iter()
        .map(|key| key.parse::<u64>().ok().filter(|id| id.to_string() == *key))
        .collect::<Option<_>>()?;
    for modulus in [10_000, 100_000, 1_000_000] {
        let mut seen = BTreeSet::new();
        let numbers: Vec<_> = ids.iter().map(|id| id % modulus).collect();
        if numbers.iter().all(|n| *n != 0 && seen.insert(*n)) {
            return Some(numbers);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_names_are_consistent_across_filters_and_never_reuse_a_literal_name() {
        let rows = [
            ("z-opaque", "Work"),
            ("a-opaque", "work "),
            ("third", "#1 · Work"),
            ("last", "THIS COMPUTER"),
            ("", "This computer"),
            ("solo", "Cloud"),
        ];
        for roster in [
            DisplayNames::devices(rows),
            DisplayNames::devices(rows.into_iter().rev()),
        ] {
            assert_eq!(roster.display("a-opaque", ""), "#2 · work");
            assert_eq!(roster.display("z-opaque", ""), "#3 · Work");
            assert_eq!(roster.display("third", ""), "#1 · Work");
            assert_eq!(roster.display("last", ""), "#1 · THIS COMPUTER");
            assert_eq!(roster.display("", "This computer"), "This computer");
            assert_eq!(roster.display("solo", ""), "Cloud");
        }
    }

    #[test]
    fn only_sessions_use_numeric_short_ids() {
        let rows = [("5025", "Desk"), ("3111", "Desk")];
        assert_eq!(
            DisplayNames::sessions(rows).display("5025", ""),
            "#5025 · Desk"
        );
        assert_eq!(DisplayNames::devices(rows).display("5025", ""), "#2 · Desk");
    }
}
