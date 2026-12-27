//! Which program has a lock file open. Windows looks through the open files
//! of every program for one answer, so each question takes tens of
//! milliseconds. `holders` remembers the answers.
use super::{Program, taken};
use std::{
    fs::OpenOptions,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr::null,
};
use windows_sys::{
    Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile},
    Win32::{
        Foundation::{
            STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_INFO_CLASS, STATUS_NOT_IMPLEMENTED,
            STATUS_NOT_SUPPORTED,
        },
        Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        },
        System::{
            IO::IO_STATUS_BLOCK,
            RestartManager::{
                CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
                RmStartSession,
            },
        },
    },
};

/// Who has a lock file open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    One(Program),
    /// Several have it open, or Windows doesn't let us look at the only one.
    /// Each of them can be the one that holds the lock.
    Unclear(Vec<u32>),
    /// Windows gave no answer, so it can be anybody.
    Unknown,
}

/// `None` when the lock is free by now.
pub(super) fn holder(path: &Path) -> Option<Holder> {
    let mut pids = match direct(path) {
        Direct::Told(pids) => pids,
        Direct::Missing => restart_manager(path).unwrap_or_default(),
        Direct::Failed => Vec::new(),
    };
    pids.sort_unstable();
    pids.dedup();
    // Another thread of this host can probe the file at the same moment. The
    // host never keeps a lock of Codex.
    if pids.len() > 1 {
        pids.retain(|pid| *pid != std::process::id());
    }
    let holder = match pids[..] {
        [] => Holder::Unknown,
        [pid] => Program::running(pid).map_or(Holder::Unclear(pids), Holder::One),
        _ => Holder::Unclear(pids),
    };
    // A program that ended since the question left its number to anybody. It
    // left its lock as well.
    taken(path).then_some(holder)
}

pub(super) enum Direct {
    Told(Vec<u32>),
    Failed,
    /// This Windows or this disk doesn't know the question.
    Missing,
}

/// The numbers of the programs that have the file open. Asking for its
/// attributes only neither waits for a lock nor counts as such a program.
pub(super) fn direct(path: &Path) -> Direct {
    const MOST: usize = 32;
    #[repr(C)]
    struct Users {
        count: u32,
        pids: [usize; MOST],
    }
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    let Ok(file) = file else {
        return Direct::Failed;
    };
    let mut users = Users {
        count: 0,
        pids: [0; MOST],
    };
    let mut state = IO_STATUS_BLOCK::default();
    // SAFETY: The file is open and synchronous. Both outputs live through the
    // call, and the length is the size of the first.
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut state,
            (&raw mut users).cast(),
            size_of::<Users>() as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    match status {
        0 => {
            let pids = users.pids.iter().take(users.count as usize);
            let pids: Option<Vec<_>> = pids.map(|pid| u32::try_from(*pid).ok()).collect();
            pids.filter(|pids| pids.len() == users.count as usize)
                .map_or(Direct::Failed, Direct::Told)
        }
        STATUS_INVALID_INFO_CLASS
        | STATUS_NOT_IMPLEMENTED
        | STATUS_NOT_SUPPORTED
        | STATUS_INVALID_DEVICE_REQUEST => Direct::Missing,
        _ => Direct::Failed,
    }
}

/// The same from the Restart Manager. It takes twice as long and leaves two
/// entries in the event log each time.
pub(super) fn restart_manager(path: &Path) -> Option<Vec<u32>> {
    struct Query(u32);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: Query owns a successfully created Restart Manager session.
            unsafe {
                RmEndSession(self.0);
            }
        }
    }
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let mut session = 0;
    // SAFETY: The fixed-size key buffer and session handle are writable.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != 0 {
        return None;
    }
    let query = Query(session);
    let file: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let files = [file.as_ptr()];
    // SAFETY: We register one NUL-terminated filename, no apps or services.
    if unsafe { RmRegisterResources(query.0, 1, files.as_ptr(), 0, null(), 0, null()) } != 0 {
        return None;
    }
    let mut users = [RM_PROCESS_INFO::default(); 4];
    let mut count = users.len() as u32;
    let (mut needed, mut reasons) = (0, 0);
    // SAFETY: count is the actual capacity, and the three out parameters
    // remain valid for the call. No process is stopped or restarted.
    let status = unsafe {
        RmGetList(
            query.0,
            &mut needed,
            &mut count,
            users.as_mut_ptr(),
            &mut reasons,
        )
    };
    let users = users.get(..count as usize).filter(|_| status == 0)?;
    Some(users.iter().map(|user| user.Process.dwProcessId).collect())
}
