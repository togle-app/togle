//! The paired session in front, for Geni beside it.
use super::PairedSessions;

impl PairedSessions {
    /// Its computer and its name there.
    pub(crate) fn opened(&self) -> Option<(&str, &str)> {
        Some((self.device.as_deref()?, self.selected.as_ref()?.0.as_str()))
    }
}
