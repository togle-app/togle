//! A service on this computer that answers with what a test wrote down.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::thread::JoinHandle;

/// Reads one line and keeps it.
fn next(line: &mut BufReader<TcpStream>, kept: &mut String) -> String {
    let start = kept.len();
    assert!(line.read_line(kept).unwrap() > 0);
    kept[start..].trim().to_ascii_lowercase()
}

/// The head of a request, and its body without the spaces.
fn request(line: &mut BufReader<TcpStream>) -> String {
    let (mut asked, mut length) = (String::new(), None);
    loop {
        let head = next(line, &mut asked);
        if let Some(bytes) = head.strip_prefix("content-length:") {
            length = Some(bytes.trim().parse().unwrap());
        }
        if head.is_empty() {
            break;
        }
    }
    let mut body = Vec::new();
    loop {
        let size = length.unwrap_or_else(|| {
            let size = next(line, &mut String::new());
            usize::from_str_radix(&size, 16).unwrap()
        });
        let start = body.len();
        body.resize(start + size, 0);
        line.read_exact(&mut body[start..]).unwrap();
        if length.is_some() || size == 0 {
            break;
        }
        line.read_line(&mut String::new()).unwrap();
    }
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    asked + &body.to_string()
}

/// Answers each call with the next reply, and keeps what was asked. Returns
/// where it listens.
pub(crate) fn serve(replies: Vec<(u16, String)>) -> (String, JoinHandle<Vec<String>>) {
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", door.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let answer = |(status, body): (u16, String)| {
            let (line, _) = door.accept().unwrap();
            let mut line = BufReader::new(line);
            let asked = request(&mut line);
            let size = body.len();
            write!(
                line.get_mut(),
                "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\ncontent-length: {size}\r\nconnection: close\r\n\r\n{body}"
            )
            .unwrap();
            asked
        };
        replies.into_iter().map(answer).collect()
    });
    (origin, served)
}
