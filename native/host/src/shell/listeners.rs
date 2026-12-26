//! Which programs of this computer listen on which TCP port, and which port
//! is free.
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, Ipv6Addr, TcpListener},
};

/// How many ports after the taken one Togle tries.
const TRIES: u16 = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Listener {
    pub port: u16,
    /// Absent when the computer doesn't show it to this user.
    pub pid: Option<u32>,
}

/// Every port that some program listens on. Nothing when the computer
/// doesn't say.
pub(super) fn all() -> Option<Vec<Listener>> {
    system::all()
}

/// The file name of a program.
pub(super) fn name(pid: u32) -> Option<String> {
    let path = crate::commands::program(pid)?;
    let name = path.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The next port after `busy` that nobody listens on and that a program can
/// take. Only addresses of this computer are tried, so a firewall never asks.
pub(super) fn next_free(busy: u16, all: &[Listener]) -> Option<u16> {
    let last = busy.saturating_add(TRIES);
    let taken = |port: &u16| all.iter().any(|listener| listener.port == *port);
    (busy.checked_add(1)?..=last).find(|port| !taken(port) && opens(*port))
}

fn opens(port: u16) -> bool {
    let here = TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    let six = TcpListener::bind((Ipv6Addr::LOCALHOST, port));
    // A computer can do without IPv6.
    let taken = |error: &std::io::Error| {
        matches!(
            error.kind(),
            ErrorKind::AddrInUse | ErrorKind::PermissionDenied
        )
    };
    here.is_ok() && six.err().is_none_or(|error| !taken(&error))
}

#[cfg(windows)]
mod system {
    use super::Listener;
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
            TCP_TABLE_OWNER_PID_LISTENER,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
    };

    /// The table starts with the number of its rows.
    fn table<Row: Copy>(family: u16) -> Option<Vec<Row>> {
        let mut size = 16 * 1024;
        for _ in 0..5 {
            // Rows hold numbers of four bytes and less.
            let mut table = vec![0_u32; (size as usize).div_ceil(4)];
            let code = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    family.into(),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            match code {
                NO_ERROR => {
                    let count = table[0] as usize;
                    let room = (table.len() - 1) * 4 / size_of::<Row>();
                    let first = unsafe { table.as_ptr().add(1) }.cast::<Row>();
                    let row = |at| unsafe { first.add(at).read_unaligned() };
                    return Some((0..count.min(room)).map(row).collect());
                }
                // It grew meanwhile.
                ERROR_INSUFFICIENT_BUFFER => size += 4 * 1024,
                _ => return None,
            }
        }
        None
    }

    pub fn all() -> Option<Vec<Listener>> {
        // The number stands in network order.
        let listener = |port: u32, pid| Listener {
            port: u16::from_be(port as u16),
            pid: (pid != 0).then_some(pid),
        };
        let four = table::<MIB_TCPROW_OWNER_PID>(AF_INET);
        let six = table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6);
        if four.is_none() && six.is_none() {
            return None;
        }
        let four = four.into_iter().flatten();
        let six = six.into_iter().flatten();
        let four = four.map(|row| listener(row.dwLocalPort, row.dwOwningPid));
        let six = six.map(|row| listener(row.dwLocalPort, row.dwOwningPid));
        Some(four.chain(six).collect())
    }
}

/// The rows of `/proc/net/tcp`: the port and the number of its socket.
#[cfg(any(target_os = "linux", test))]
fn listening(table: &str) -> Vec<(u16, u64)> {
    let row = |line: &str| {
        let words: Vec<_> = line.split_whitespace().collect();
        let (_, port) = words.get(1)?.rsplit_once(':')?;
        let listens = *words.get(3)? == "0A";
        let port = u16::from_str_radix(port, 16).ok().filter(|_| listens)?;
        Some((port, words.get(9)?.parse().ok()?))
    };
    table.lines().skip(1).filter_map(row).collect()
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Listener, listening};
    use std::{collections::BTreeMap, fs};

    /// The sockets of the programs that this user may look into.
    fn sockets() -> BTreeMap<u64, u32> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
            else {
                continue;
            };
            let files = fs::read_dir(entry.path().join("fd"));
            for file in files.into_iter().flatten().flatten() {
                let Ok(target) = fs::read_link(file.path()) else {
                    continue;
                };
                let socket = target.to_str().and_then(|target| {
                    let number = target.strip_prefix("socket:[")?.strip_suffix(']')?;
                    number.parse().ok()
                });
                if let Some(socket) = socket {
                    found.entry(socket).or_insert(pid);
                }
            }
        }
        found
    }

    pub fn all() -> Option<Vec<Listener>> {
        let four = fs::read_to_string("/proc/net/tcp").ok();
        let six = fs::read_to_string("/proc/net/tcp6").ok();
        if four.is_none() && six.is_none() {
            return None;
        }
        let rows = [four, six].into_iter().flatten();
        let rows: Vec<_> = rows.flat_map(|table| listening(&table)).collect();
        let sockets = sockets();
        let listener = |(port, socket): (u16, u64)| Listener {
            port,
            pid: sockets.get(&socket).copied(),
        };
        Some(rows.into_iter().map(listener).collect())
    }
}

/// What `lsof -Fpn` says: a line `p` with the process, then a line `n` with
/// each address it listens on.
#[cfg(any(target_os = "macos", test))]
fn reported(text: &str) -> Vec<Listener> {
    let mut pid = None;
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse().ok();
        } else if let Some(address) = line.strip_prefix('n')
            && let Some((_, port)) = address.rsplit_once(':')
            && let Ok(port) = port.parse()
        {
            found.push(Listener { port, pid });
        }
    }
    found
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Listener, reported};
    use std::process::Command;

    pub fn all() -> Option<Vec<Listener>> {
        let mut lsof = Command::new("/usr/sbin/lsof");
        lsof.args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"]);
        // It fails when it finds nothing, and also when it can't look.
        let output = lsof.output().ok()?;
        let found = reported(&String::from_utf8_lossy(&output.stdout));
        (output.status.success() || !found.is_empty()).then_some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_of_this_process_is_found_and_its_port_is_not_offered() {
        let (server, busy) = loop {
            let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = server.local_addr().unwrap().port();
            if port < u16::MAX - TRIES {
                break (server, port);
            }
        };
        let found = all().unwrap();
        let mine = found.iter().find(|listener| listener.port == busy);
        assert_eq!(mine.unwrap().pid, Some(std::process::id()));
        assert!(name(std::process::id()).unwrap().starts_with("togle"));
        assert!(!opens(busy));
        let free = next_free(busy, &found).unwrap();
        assert!(free > busy && !found.iter().any(|listener| listener.port == free));
        // The next one is taken too, and the list doesn't know it yet.
        let next = TcpListener::bind((Ipv4Addr::LOCALHOST, free));
        if next.is_ok() {
            assert!(next_free(busy, &found).unwrap() > free);
        }
        drop(server);
        assert_eq!(next_free(u16::MAX, &[]), None);
    }

    #[test]
    fn the_tables_of_linux_and_macos_are_read() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41327 1 0 100 0 0 10 0\n   1: 0100007F:0BB9 0100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 41328 1 0 20 4 30 10 -1\n";
        assert_eq!(listening(table), [(3000, 41327)]);
        assert_eq!(
            reported("p612\nf23\nn*:3000\nn[::1]:5173\np700\nf9\nn127.0.0.1:8080\n"),
            [(3000, 612), (5173, 612), (8080, 700)].map(|(port, pid)| Listener {
                port,
                pid: Some(pid)
            })
        );
    }
}
