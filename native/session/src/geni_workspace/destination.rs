//! A name from a user's question is a filter on the available choices.
//! A write must still use the identity and offer in the selected report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPreference(String);

impl HostPreference {
    pub(crate) fn new(value: &str) -> Option<Self> {
        let name = value.trim().trim_matches(['"', '“', '”']).trim();
        if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            return None;
        }
        Some(Self(name.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

    pub fn label(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, name: &str, server: bool, running_geni: bool) -> bool {
        match self.0.to_lowercase().as_str() {
            "vps" | "a vps" | "the vps" | "my vps" | "server" | "the server" | "my server" => {
                server
            }
            "this computer" | "this device" | "this host" | "this desktop" | "the geni host" => {
                running_geni
            }
            other => {
                name.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
                    == other
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_name_or_matching_role_can_offer_a_review() {
        let vps = HostPreference::new("my VPS").unwrap();
        assert!(vps.matches("TSOL", true, false));
        assert!(!vps.matches("my VPS", false, true));
        let here = HostPreference::new("This computer").unwrap();
        assert!(here.matches("TSOL", true, true));
        assert!(!here.matches("This computer", false, false));
        let work = HostPreference::new("“Work PC”").unwrap();
        assert_eq!(work.label(), "Work PC");
        assert!(work.matches("work   pc", false, false));
        assert!(!work.matches("#1 · Work PC", true, true));
        assert!(!work.matches("Work PC 2", false, true));
        assert!(HostPreference::new("a\nb").is_none());
    }
}
