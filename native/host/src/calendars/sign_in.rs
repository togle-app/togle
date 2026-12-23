//! Signing in with the person's own browser. The answer comes back to a port on this computer that is open only meanwhile,
//! and it is worth nothing without the proof that stays here.
use super::service::Endpoints;
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use togle_session::planner::Keeper;
use zeroize::Zeroizing;

const LONGEST_REQUEST: usize = 16 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(10);
/// Browsers open connections in advance. More than this many are not a browser.
const MOST_WAITING: usize = 24;

pub(super) struct SignIn {
    /// The page that the browser opens.
    pub url: String,
    listener: TcpListener,
    state: String,
    verifier: Zeroizing<String>,
    host: String,
}

pub(super) struct Grant {
    pub code: Zeroizing<String>,
    pub verifier: Zeroizing<String>,
    pub redirect: String,
}

fn random<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Couldn’t start the calendar sign-in."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            b'+' => b' ',
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

pub(super) fn query(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn parameter(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| decode(value))
}

impl SignIn {
    pub fn begin(endpoints: &Endpoints, keeper: Keeper, client: &str) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .context("Couldn’t start the calendar sign-in window.")?;
        listener.set_nonblocking(true)?;
        let host = format!("{}:{}", endpoints.callback, listener.local_addr()?.port());
        let verifier = Zeroizing::new(random::<48>()?);
        let state = random::<32>()?;
        let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let redirect = format!("http://{host}");
        let mut pairs = vec![
            ("client_id", client),
            ("response_type", "code"),
            ("scope", endpoints.scope),
            ("state", &state),
            ("redirect_uri", &redirect),
            ("code_challenge", &proof),
            ("code_challenge_method", "S256"),
        ];
        pairs.extend(if keeper == Keeper::Google {
            [("access_type", "offline"), ("prompt", "consent")]
        } else {
            [("response_mode", "query"), ("prompt", "select_account")]
        });
        Ok(Self {
            url: format!("{}?{}", endpoints.authorize, query(&pairs)),
            listener,
            state,
            verifier,
            host,
        })
    }

    /// Waits for the browser to come back with the right state. Other requests get an error and change nothing.
    pub fn wait(self, stop: &AtomicBool, limit: Duration) -> Result<Grant> {
        struct Waiting {
            stream: TcpStream,
            read: Vec<u8>,
            since: Instant,
        }
        let end = Instant::now() + limit;
        let mut waiting: Vec<Waiting> = Vec::new();
        loop {
            if stop.load(Ordering::Acquire) {
                bail!("Calendar sign-in was cancelled.");
            }
            if Instant::now() >= end {
                bail!("Calendar sign-in timed out. Try again.");
            }
            while let Ok((stream, _)) = self.listener.accept() {
                if waiting.len() < MOST_WAITING && stream.set_nonblocking(true).is_ok() {
                    waiting.push(Waiting {
                        stream,
                        read: Vec::new(),
                        since: Instant::now(),
                    });
                }
            }
            let mut index = 0;
            while index < waiting.len() {
                let row = &mut waiting[index];
                let mut open = row.since.elapsed() < REQUEST_TIME;
                let mut buffer = [0; 4_096];
                match row.stream.read(&mut buffer) {
                    Ok(0) => open = false,
                    Ok(count) => row.read.extend_from_slice(&buffer[..count]),
                    Err(error)
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                    Err(_) => open = false,
                }
                if row.read.windows(4).any(|end| end == b"\r\n\r\n") {
                    let row = waiting.remove(index);
                    let head = String::from_utf8_lossy(&row.read).into_owned();
                    if let Some(code) = self.answer(row.stream, &head)? {
                        return Ok(Grant {
                            code,
                            verifier: self.verifier,
                            redirect: format!("http://{}", self.host),
                        });
                    }
                    continue;
                }
                if !open || row.read.len() > LONGEST_REQUEST {
                    waiting.remove(index);
                    continue;
                }
                index += 1;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn answer(&self, stream: TcpStream, head: &str) -> Result<Option<Zeroizing<String>>> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or_default().split(' ');
        let method = first.next().unwrap_or_default();
        let target = first.next().unwrap_or_default();
        let host = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        });
        let query = target.strip_prefix("/?");
        let state = query.and_then(|query| parameter(query, "state"));
        if method != "GET"
            || host != Some(self.host.as_str())
            || state.as_deref() != Some(self.state.as_str())
        {
            say(stream, 400, "Use the sign-in link opened by Togle.");
            return Ok(None);
        }
        let query = query.unwrap_or_default();
        let code = parameter(query, "code").filter(|code| !code.is_empty());
        let Some(code) = code.filter(|_| parameter(query, "error").is_none()) else {
            let text = "Sign-in was not completed. You can return to Togle.";
            say(stream, 400, text);
            bail!("Calendar sign-in was cancelled.");
        };
        let text = "Return to Togle to finish connecting your calendar.";
        say(stream, 200, text);
        Ok(Some(Zeroizing::new(code)))
    }
}

fn say(mut stream: TcpStream, status: u16, text: &str) {
    let reason = if status == 200 { "OK" } else { "Bad Request" };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        )
        .as_bytes(),
    );
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// What a browser does with the sign-in page: it comes back to the address that the page names.
    pub(crate) fn return_to(url: &str, state: Option<&str>, more: &str) -> String {
        let query = url.split_once('?').unwrap().1;
        let redirect = parameter(query, "redirect_uri").unwrap();
        let state = state.map_or_else(|| parameter(query, "state").unwrap(), str::to_owned);
        let host = redirect.strip_prefix("http://").unwrap();
        let port = host.rsplit(':').next().unwrap();
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(
            stream,
            "GET /?{more}&state={} HTTP/1.1\r\nHost: {host}\r\n\r\n",
            encode(&state)
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn only_the_browser_that_togle_opened_can_finish_a_sign_in() -> Result<()> {
        for keeper in Keeper::DIRECT {
            let sign_in = SignIn::begin(&Endpoints::of(keeper), keeper, "desktop")?;
            let url = sign_in.url.clone();
            let query = url.split_once('?').unwrap().1.to_owned();
            assert_eq!(parameter(&query, "code_challenge_method").unwrap(), "S256");
            let challenge = parameter(&query, "code_challenge").unwrap();
            let host = if keeper == Keeper::Google {
                "http://127.0.0.1:"
            } else {
                "http://localhost:"
            };
            assert!(parameter(&query, "redirect_uri").unwrap().starts_with(host));
            let browser = std::thread::spawn(move || {
                // A connection that a browser opens in advance must not hold up the answer.
                let port = parameter(&query, "redirect_uri").unwrap();
                let port = port.rsplit(':').next().unwrap().to_owned();
                let idle = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
                let wrong = return_to(&url, Some("wrong"), "code=stolen");
                assert!(wrong.starts_with("HTTP/1.1 400"), "{wrong}");
                let right = return_to(&url, None, "code=4%2F0fixture");
                assert!(right.starts_with("HTTP/1.1 200"), "{right}");
                drop(idle);
            });
            let grant = sign_in.wait(&AtomicBool::new(false), Duration::from_secs(20))?;
            browser.join().unwrap();
            assert_eq!(*grant.code, "4/0fixture");
            let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(grant.verifier.as_bytes()));
            assert_eq!(proof, challenge);
        }
        Ok(())
    }

    #[test]
    fn a_sign_in_ends_when_the_person_refuses_stops_or_forgets_it() -> Result<()> {
        let begin = || SignIn::begin(&Endpoints::of(Keeper::Google), Keeper::Google, "desktop");
        let sign_in = begin()?;
        let url = sign_in.url.clone();
        let browser = std::thread::spawn(move || return_to(&url, None, "error=access_denied"));
        let refused = sign_in.wait(&AtomicBool::new(false), Duration::from_secs(20));
        assert!(refused.err().unwrap().to_string().contains("cancelled"));
        assert!(browser.join().unwrap().starts_with("HTTP/1.1 400"));
        let stopped = begin()?.wait(&AtomicBool::new(true), Duration::from_secs(20));
        assert!(stopped.err().unwrap().to_string().contains("cancelled"));
        let late = begin()?.wait(&AtomicBool::new(false), Duration::from_millis(40));
        assert!(late.err().unwrap().to_string().contains("timed out"));
        Ok(())
    }

    #[test]
    fn text_survives_a_web_address() {
        let text = "a b&c=d/é+%";
        assert_eq!(decode(&encode(text)).as_deref(), Some(text));
        assert_eq!(encode("a b/é"), "a%20b%2F%C3%A9");
        assert_eq!(decode("%zz"), None);
    }
}
