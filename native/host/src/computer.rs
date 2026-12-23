//! The name people know this computer by. Geni shows it next to answers and
//! actions, including before the computer is paired.
use std::sync::OnceLock;

/// Absent when the system reports nothing that can be shown.
pub(crate) fn name() -> Option<String> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| shown(&reported()?)).clone()
}

/// For a sentence or a review, where some name has to stand.
#[cfg(feature = "geni-api")]
pub(crate) fn label() -> String {
    name().unwrap_or_else(|| "This computer".into())
}

#[cfg(windows)]
fn reported() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

#[cfg(unix)]
fn reported() -> Option<String> {
    let mut bytes = [0_u8; 256];
    // SAFETY: The buffer outlives the call, and its last byte stays zero.
    let result = unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len() - 1) };
    let end = bytes.iter().position(|byte| *byte == 0)?;
    (result == 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// Bonjour adds `.local` on a Mac. It isn't part of the name.
fn shown(name: &str) -> Option<String> {
    let name = name.trim();
    let name = name.strip_suffix(".local").unwrap_or(name);
    let valid = !name.is_empty() && !name.chars().any(char::is_control);
    valid.then(|| name.chars().take(60).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_name_is_shown_without_its_network_suffix() {
        assert_eq!(shown(" Studio-Mac.local "), Some("Studio-Mac".into()));
        assert_eq!(shown("TSOL"), Some("TSOL".into()));
        assert_eq!(shown(".local"), None);
        assert_eq!(shown("two\nlines"), None);
        assert_eq!(shown(&"x".repeat(200)).unwrap().len(), 60);
    }
}
