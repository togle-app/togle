use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::time::Instant;

fn fixture(
    replies: &[&str],
) -> (
    Result<()>,
    Vec<String>,
    Vec<u8>,
    togle_session::InstallProgress,
) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("archive");
    let release = Package {
        url: format!("http://{}/agent.tgz", server.local_addr().unwrap()),
        version: String::new(),
        digest: STANDARD.encode(Sha512::digest(b"abcdef")),
        binary: "agent".into(),
    };
    let progress = Progress::default();
    let (result, requests) = std::thread::scope(|scope| {
        let task = scope.spawn(|| download(&release, &path, &progress));
        let mut requests = Vec::new();
        let until = Instant::now() + Duration::from_secs(10);
        while !task.is_finished() {
            let Ok((mut connection, _)) = server.accept() else {
                assert!(
                    Instant::now() < until,
                    "timed out waiting for fixture request"
                );
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            connection.set_nonblocking(false).unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut headers = String::new();
            let mut request = BufReader::new(&connection);
            while !headers.ends_with("\r\n\r\n") {
                assert!(request.read_line(&mut headers).unwrap() > 0);
            }
            let reply = replies[requests.len()];
            requests.push(headers.to_ascii_lowercase());
            write!(connection, "HTTP/1.1 {reply}").unwrap();
        }
        (task.join().unwrap(), requests)
    });
    (
        result,
        requests,
        std::fs::read(path).unwrap(),
        progress.snapshot(),
    )
}

const CUT: &str = "206 Partial Content\r\nContent-Range: bytes 0-5/6\r\nContent-Length: 6\r\nETag: \"fixture\"\r\nConnection: close\r\n\r\nabc";
const OK: &str = "200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef";

#[test]
fn keeps_only_complete_verified_bytes_after_a_network_interruption() {
    let (result, requests, bytes, progress) = fixture(&[
        CUT,
        "503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nETag: \"fixture\"\r\nConnection: close\r\n\r\ndef",
    ]);
    result.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].contains("range: bytes=0-\r\n"));
    for headers in &requests[1..] {
        assert!(headers.contains("range: bytes=3-\r\n"));
        assert!(headers.contains("if-range: \"fixture\"\r\n"));
    }
    assert_eq!(&bytes, b"abcdef");
    assert_eq!(progress.received, 6);
    assert_eq!(progress.total, Some(6));
}

#[test]
fn whole_archive_is_only_accepted_for_an_empty_file() {
    fixture(&[OK]).0.unwrap();
    for invalid in [
        OK,
        "206 Partial Content\r\nContent-Range: bytes 2-5/6\r\nContent-Length: 4\r\nConnection: close\r\n\r\ncdef",
        "206 Partial Content\r\nContent-Range: bytes 3-6/7\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndefg",
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 2\r\nConnection: close\r\n\r\nde",
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nETag: \"different\"\r\nConnection: close\r\n\r\ndef",
    ] {
        let (result, _, bytes, _) = fixture(&[CUT, invalid]);
        assert_eq!(result.unwrap_err().to_string(), INVALID);
        assert_eq!(bytes, b"abc");
    }
}

#[test]
fn digest_mismatch_or_oversize_fails_without_retry_and_temporary_failures_are_bounded() {
    let (result, _, _, _) = fixture(&[
        CUT,
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndeg",
    ]);
    assert!(result.unwrap_err().to_string().contains("verification"));
    let (result, _, bytes, _) = fixture(&[
        "206 Partial Content\r\nContent-Range: bytes 0-335544320/335544321\r\nConnection: close\r\n\r\nx",
    ]);
    assert_eq!(result.unwrap_err().to_string(), OVERSIZE);
    assert!(bytes.is_empty());
    let (result, requests, _, _) = fixture(
        &["503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"; ATTEMPTS as usize],
    );
    assert_eq!(result.unwrap_err().to_string(), STOPPED);
    assert_eq!(requests.len(), ATTEMPTS as usize);
}
