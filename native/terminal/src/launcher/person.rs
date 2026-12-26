//! The person at this computer, for the row that opens the settings.
use std::sync::{Arc, OnceLock};
use togle_native_terminal::{
    pages::frame::Person,
    view::{face_of, initials},
};

/// Who is signed in to the system.
pub(super) struct Someone {
    account: String,
    /// The full name. The system can ask a server for it, so it comes later.
    name: Arc<OnceLock<String>>,
}

impl Someone {
    pub fn signed_in() -> Self {
        let account = ["USERNAME", "USER", "LOGNAME"]
            .into_iter()
            .filter_map(|key| tidy(&std::env::var(key).ok()?))
            .next()
            .unwrap_or_else(|| "Settings".into());
        let name = Arc::<OnceLock<String>>::default();
        let (user, known) = (account.clone(), Arc::clone(&name));
        let ask = move || {
            if let Some(full) = full_name(&user).and_then(|name| tidy(&name)) {
                let _ = known.set(full);
            }
        };
        let _ = std::thread::Builder::new()
            .name("full-name".into())
            .spawn(ask);
        Self { account, name }
    }

    #[cfg(test)]
    pub fn named(name: &str) -> Self {
        Self {
            account: name.to_owned(),
            name: Arc::default(),
        }
    }

    pub fn row(&self) -> Person {
        let name = self.name.get().unwrap_or(&self.account);
        Person {
            letters: initials(name),
            tone: face_of(name),
            name: name.clone(),
        }
    }
}

fn tidy(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name from the directory of a company, or the one that this computer
/// keeps with the account.
#[cfg(windows)]
fn full_name(account: &str) -> Option<String> {
    shown_name().or_else(|| kept_name(account))
}

#[cfg(windows)]
fn shown_name() -> Option<String> {
    use windows_sys::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
    let mut name = [0_u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: Windows writes at most `length` units into the buffer.
    let found = unsafe { GetUserNameExW(NameDisplay, name.as_mut_ptr(), &mut length) };
    let name = name.get(..length as usize).filter(|_| found)?;
    Some(String::from_utf16_lossy(name))
}

#[cfg(windows)]
fn kept_name(account: &str) -> Option<String> {
    use windows_sys::Win32::NetworkManagement::NetManagement::{
        NetApiBufferFree, NetUserGetInfo, USER_INFO_10,
    };
    let account: Vec<u16> = account.encode_utf16().chain([0]).collect();
    let mut found: *mut u8 = std::ptr::null_mut();
    // SAFETY: the name ends with a zero, and Windows gives a record of level 10
    // that is ours until we free it.
    unsafe {
        let failed = NetUserGetInfo(std::ptr::null(), account.as_ptr(), 10, &mut found) != 0;
        if failed || found.is_null() {
            return None;
        }
        let name = (*found.cast::<USER_INFO_10>()).usri10_full_name;
        let units = (0..256)
            .map(|at| name.add(at).read())
            .take_while(|unit| *unit != 0)
            .collect::<Vec<_>>();
        NetApiBufferFree(found.cast());
        Some(String::from_utf16_lossy(&units))
    }
}

#[cfg(target_os = "macos")]
fn full_name(_: &str) -> Option<String> {
    let said = std::process::Command::new("id").arg("-F").output().ok()?;
    let name = said.status.success().then_some(said.stdout)?;
    String::from_utf8(name).ok()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn full_name(account: &str) -> Option<String> {
    listed(&std::fs::read_to_string("/etc/passwd").ok()?, account)
}

/// The full name in the list of accounts of a Linux computer.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn listed(accounts: &str, account: &str) -> Option<String> {
    let mut rows = accounts.lines().map(|row| row.split(':'));
    let mut row = rows.find_map(|mut row| (row.next() == Some(account)).then_some(row))?;
    let about = row.nth(3)?;
    about.split(',').next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_has_the_full_name_as_soon_as_it_is_known() {
        let someone = Someone::named("alex");
        assert_eq!(someone.row().name, "alex");
        assert_eq!(someone.row().letters, "A");
        someone.name.set("Alex Morgan".into()).unwrap();
        let row = someone.row();
        assert_eq!(
            (row.name.as_str(), row.letters.as_str()),
            ("Alex Morgan", "AM")
        );
        assert_eq!(tidy("  "), None);
    }

    #[test]
    fn a_linux_computer_lists_the_name_with_the_account() {
        let accounts = "root:x:0:0:root:/root:/bin/bash\n\
            alexa:x:1001:1001:Someone Else,,,:/home/alexa:/bin/bash\n\
            alex:x:1000:1000:Alex Morgan,,,:/home/alex:/bin/bash\n\
            job:x:33:33::/nonexistent:/usr/sbin/nologin\n";
        assert_eq!(listed(accounts, "alex").as_deref(), Some("Alex Morgan"));
        assert_eq!(listed(accounts, "job").as_deref(), Some(""));
        assert_eq!(listed(accounts, "nobody"), None);
    }
}
