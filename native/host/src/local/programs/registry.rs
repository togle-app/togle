//! The PATH that Windows saves for this computer and for this person.
//! Installers change it there, and only a new terminal sees the change.
use std::path::PathBuf;
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ, RegGetValueW,
    },
};

pub(super) fn folders() -> Vec<PathBuf> {
    let computer = read(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    );
    let person = read(HKEY_CURRENT_USER, "Environment");
    [computer, person]
        .into_iter()
        .flatten()
        .flat_map(|saved| split(&saved, |name| std::env::var(name).ok()))
        .collect()
}

/// The folders of a saved PATH with its %NAMES% filled in. A folder with a
/// name this process does not know is left out.
fn split(saved: &str, known: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    saved
        .split(';')
        .filter_map(|part| {
            let mut folder = String::new();
            let mut rest = part.trim();
            while let Some((before, after)) = rest.split_once('%') {
                let (name, after) = after.split_once('%')?;
                folder.push_str(before);
                folder.push_str(&known(name)?);
                rest = after;
            }
            folder.push_str(rest);
            (!folder.is_empty()).then(|| folder.into())
        })
        .collect()
}

fn read(key: HKEY, name: &str) -> Option<String> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (name, value) = (wide(name), wide("Path"));
    let mut data = vec![0u16; 32 * 1024];
    let mut bytes = u32::try_from(data.len() * 2).ok()?;
    let status = unsafe {
        RegGetValueW(
            key,
            name.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    data.truncate(bytes as usize / 2);
    let end = data
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(data.len());
    String::from_utf16(&data[..end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_known_names_and_leaves_out_the_rest() {
        let saved = r"%SystemRoot%\system32; C:\Tools ;%Missing%\bin;;D:\%A%\%A%;C:\100%";
        let folders = split(saved, |name| match name {
            "SystemRoot" => Some(r"C:\Windows".into()),
            "A" => Some("twice".into()),
            _ => None,
        });
        assert_eq!(
            folders,
            [r"C:\Windows\system32", r"C:\Tools", r"D:\twice\twice"].map(PathBuf::from)
        );
    }

    #[test]
    fn this_computer_has_a_saved_path() {
        assert!(folders().iter().any(|folder| folder.is_dir()));
    }
}
