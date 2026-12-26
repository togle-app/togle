//! The name of the system that this window runs on.
use std::sync::OnceLock;

/// Such as "Windows 11". It doesn't change while the window is open.
pub(super) fn name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| read().unwrap_or_else(|| fallback().to_owned()))
}

const fn fallback() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

/// Windows 11 still calls itself 10 in most places. Only the build tells.
#[cfg(windows)]
fn read() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let value = wide("CurrentBuildNumber");
    let mut words = [0_u16; 16];
    let mut size = std::mem::size_of_val(&words) as u32;
    // SAFETY: both names end with a zero, and `size` is the room in `words`.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            words.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 {
        return None;
    }
    let build = String::from_utf16_lossy(&words);
    release(build.trim_matches('\0').parse().ok()?)
}

#[cfg(any(windows, test))]
fn release(build: u32) -> Option<String> {
    let number = match build {
        22_000.. => 11,
        10_240.. => 10,
        _ => return None,
    };
    Some(format!("Windows {number}"))
}

#[cfg(target_os = "macos")]
fn read() -> Option<String> {
    let file = "/System/Library/CoreServices/SystemVersion.plist";
    let text = std::fs::read_to_string(file).ok()?;
    let (_, rest) = text.split_once("<key>ProductVersion</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (version, _) = rest.split_once("</string>")?;
    Some(format!("macOS {version}"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read() -> Option<String> {
    distribution(&std::fs::read_to_string("/etc/os-release").ok()?)
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn distribution(text: &str) -> Option<String> {
    let field = |name: &str| {
        let mut lines = text.lines();
        let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
        let value = value.trim().trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.to_owned())
    };
    field("PRETTY_NAME").or_else(|| field("NAME"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_tells_windows_11_from_10() {
        assert_eq!(release(26_100).as_deref(), Some("Windows 11"));
        assert_eq!(release(22_000).as_deref(), Some("Windows 11"));
        assert_eq!(release(19_045).as_deref(), Some("Windows 10"));
        assert_eq!(release(9_600), None);
    }

    #[test]
    fn a_distribution_has_its_own_name() {
        let ubuntu = "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n";
        assert_eq!(distribution(ubuntu).as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(distribution("NAME=Alpine\n").as_deref(), Some("Alpine"));
        assert_eq!(distribution("PRETTY_NAME=\"\"\n"), None);
    }

    #[test]
    fn this_system_has_a_name() {
        assert!(name().starts_with(fallback()) || !cfg!(windows));
        assert!(!name().is_empty());
    }
}
