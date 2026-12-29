//! The tools with which an agent works with other sessions. The CLI gets them
//! through the options of one start, so no settings file of the person
//! changes. A random key says which session asks. Only the environment of that
//! one program has the key, and this host keeps just its digest, so the key
//! ends with the program.
use anyhow::{Context, Result};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use togle_session::{Provider, SecretText};

/// The variable with the key.
pub(crate) const KEY: &str = "TOGLE_SESSION_KEY";
/// The name that Claude Code's file uses for it. A server that inherits the
/// first one needs no second.
pub(crate) const COPY: &str = "TOGLE_SESSION_KEY_COPY";
const DIRECTORY: &str = "tools";
const NAME: &str = "togle";

/// The program that serves the tools, and the host that it asks.
struct Place {
    program: String,
    endpoint: String,
}

#[cfg(feature = "geni-api")]
pub(super) fn hook_program() -> Option<(&'static str, &'static str)> {
    let place = PLACE.get()?;
    Some((&place.program, &place.endpoint))
}
static PLACE: OnceLock<Place> = OnceLock::new();
/// New agents start without the tools.
static OFF: AtomicBool = AtomicBool::new(false);

/// Whether the next agents get the tools. Off, they start as they would
/// without Togle's tools: no option, no key and no file.
#[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
pub(crate) fn turn(on: bool) {
    OFF.store(!on, Ordering::Relaxed);
}

/// From now on new agents get the tools. Before this, and in a program that
/// serves no host, they start without them.
#[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
pub(crate) fn offer(root: &Path, endpoint: &Path) -> Result<()> {
    let program = std::env::current_exe()?;
    let place = Place {
        program: program.to_str().context("Choose a Unicode path")?.into(),
        endpoint: endpoint.to_str().context("Choose a Unicode path")?.into(),
    };
    // A host that was ended at once leaves these files behind.
    let _ = fs::remove_dir_all(root.join(DIRECTORY));
    let _ = PLACE.set(place);
    Ok(())
}

/// What stays with the session while its agent runs.
pub(crate) struct Tools {
    #[cfg(feature = "geni-api")]
    pub(super) connected: AtomicBool,
    #[cfg(feature = "geni-api")]
    pub(super) checked: AtomicBool,
    #[cfg(feature = "geni-api")]
    pub(super) claude: Mutex<super::claude_mail::Listener>,
    #[cfg(feature = "geni-api")]
    pub(super) pickup: Mutex<Option<crate::codex::mail::Pickup>>,
    digest: [u8; 32],
    #[cfg(feature = "geni-api")]
    pub(super) hinted: Mutex<Option<String>>,
    file: Mutex<Option<PathBuf>>,
}

/// What the start of the agent needs once.
pub(super) struct Handed {
    pub tools: Tools,
    pub arguments: Vec<String>,
    pub key: SecretText,
}

fn digest(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}

/// The one source of truth for launch, resume and the messaging UI.
#[derive(Clone, Copy)]
pub(crate) enum Adapter {
    Codex,
    Claude,
}

pub(crate) fn adapter(provider: Provider) -> Option<Adapter> {
    match provider {
        Provider::Codex => Some(Adapter::Codex),
        Provider::Claude => Some(Adapter::Claude),
        Provider::Hermes | Provider::Grok | Provider::Antigravity => None,
    }
}

impl Tools {
    /// Attach tools to the scripted Claude without changing the process-wide
    /// settings used by other tests.
    #[cfg(all(test, feature = "geni-api"))]
    pub(super) fn scripted(root: &Path) -> Self {
        let place = Place {
            program: "fixture".into(),
            endpoint: "fixture".into(),
        };
        let tools = Self::at(&place, root, Provider::Claude)
            .unwrap()
            .unwrap()
            .tools;
        tools.connected.store(true, Ordering::Relaxed);
        tools
    }

    /// Nothing for a CLI that takes no tools for one start.
    pub(super) fn open(root: &Path, provider: Provider) -> Option<Handed> {
        if OFF.load(Ordering::Relaxed) {
            return None;
        }
        Self::at(PLACE.get()?, root, provider).ok().flatten()
    }

    fn at(place: &Place, root: &Path, provider: Provider) -> Result<Option<Handed>> {
        let Some(adapter) = adapter(provider) else {
            return Ok(None);
        };
        let mut bytes = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *bytes).map_err(|_| anyhow::anyhow!("Could not create a key"))?;
        let key = SecretText(bytes.iter().map(|byte| format!("{byte:02x}")).collect());
        let words = [place.endpoint.as_str(), NAME, "mcp"];
        let (arguments, file) = match adapter {
            Adapter::Claude => {
                let file = config(root, &place.program, &words)?;
                let path = file.to_str().context("Choose a Unicode path")?;
                // Both options take several values, so each has its own with
                // it. The host checks every call, so the CLI asks nobody.
                let arguments = vec![
                    format!("--mcp-config={path}"),
                    format!("--allowedTools=mcp__{NAME}"),
                ];
                (arguments, Some(file))
            }
            Adapter::Codex => (codex(&place.program, &words), None),
        };
        Ok(Some(Handed {
            tools: Self {
                #[cfg(feature = "geni-api")]
                claude: Mutex::default(),
                #[cfg(feature = "geni-api")]
                pickup: Mutex::default(),
                digest: digest(&key.0),
                #[cfg(feature = "geni-api")]
                connected: AtomicBool::new(false),
                #[cfg(feature = "geni-api")]
                checked: AtomicBool::new(false),
                #[cfg(feature = "geni-api")]
                hinted: Mutex::default(),
                file: Mutex::new(file),
            },
            arguments,
            key,
        }))
    }

    #[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
    pub(super) fn fits(&self, key: &str) -> bool {
        let given = digest(key);
        // The time says nothing about how much of it was right.
        let differs = self
            .digest
            .iter()
            .zip(given)
            .fold(0, |d, (a, b)| d | (a ^ b));
        differs == 0
    }

    /// The agent has ended. A new start gets a file of its own.
    pub(super) fn clear(&self) {
        #[cfg(feature = "geni-api")]
        self.pickup.lock().unwrap().take();
        if let Some(file) = self.file.lock().unwrap().take() {
            let _ = fs::remove_file(file);
        }
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Names the variable and never the key. Claude Code fills it in from its own
/// environment.
fn config(root: &Path, program: &str, words: &[&str]) -> Result<PathBuf> {
    let directory = root.join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    let server = json!({
        "type": "stdio",
        "command": program,
        "args": words,
        "env": {COPY: format!("${{{KEY}}}")},
    });
    let text = json!({"mcpServers": {NAME: server}}).to_string();
    let mut file = tempfile::Builder::new()
        .suffix(".json")
        .tempfile_in(&directory)?;
    file.write_all(text.as_bytes())?;
    let (_, path) = file.keep().map_err(|error| error.error)?;
    Ok(path)
}

/// Codex gives a server only the variables that its settings name.
fn codex(program: &str, words: &[&str]) -> Vec<String> {
    // A JSON string is also a TOML string.
    let quoted = |text: &str| json!(text).to_string();
    let words = words.iter().map(|word| quoted(word)).collect::<Vec<_>>();
    [
        format!("command={}", quoted(program)),
        format!("args=[{}]", words.join(",")),
        format!("env_vars=[{}]", quoted(KEY)),
        // The host checks every call, so the CLI asks nobody.
        format!("default_tools_approval_mode={}", quoted("approve")),
    ]
    .into_iter()
    .flat_map(|setting| ["-c".to_owned(), format!("mcp_servers.{NAME}.{setting}")])
    .collect()
}

/// Puts the options where the CLI takes them, also before `resume`.
pub(super) fn join(provider: Provider, args: &mut Vec<String>, options: &[String]) {
    let at = match provider {
        Provider::Codex => 1.min(args.len()),
        Provider::Claude | Provider::Hermes | Provider::Grok | Provider::Antigravity => args.len(),
    };
    args.splice(at..at, options.iter().cloned());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place {
            program: r#"C:\Users\A "B"\togle-native-host.exe"#.into(),
            endpoint: "togle-test".into(),
        }
    }

    #[test]
    fn claude_code_gets_a_file_without_the_key() {
        let root = tempfile::tempdir().unwrap();
        let open = |provider| Tools::at(&place(), root.path(), provider).unwrap();
        let handed = open(Provider::Claude).unwrap();
        let path = handed.arguments[0].strip_prefix("--mcp-config=").unwrap();
        let text = fs::read_to_string(path).unwrap();
        assert!(!text.contains(&handed.key.0));
        let config: serde_json::Value = serde_json::from_str(&text).unwrap();
        let server = &config["mcpServers"]["togle"];
        assert_eq!(server["command"], place().program.as_str());
        assert_eq!(server["args"], json!(["togle-test", "togle", "mcp"]));
        assert_eq!(server["env"][COPY], "${TOGLE_SESSION_KEY}");
        let path = PathBuf::from(path);
        drop(handed);
        assert!(!path.exists(), "It ends with the session.");
        assert!(open(Provider::Hermes).is_none());
    }

    #[test]
    fn codex_gets_its_settings_before_the_command() {
        let root = tempfile::tempdir().unwrap();
        let handed = Tools::at(&place(), root.path(), Provider::Codex);
        let handed = handed.unwrap().unwrap();
        assert!(!handed.arguments.concat().contains(&handed.key.0));
        let mut args = vec!["--no-daemon".into(), "resume".into(), "thread".into()];
        join(Provider::Codex, &mut args, &handed.arguments);
        assert_eq!((args[0].as_str(), args[1].as_str()), ("--no-daemon", "-c"));
        assert_eq!(args[args.len() - 2..], ["resume", "thread"]);
        assert_eq!(
            args[2],
            r#"mcp_servers.togle.command="C:\\Users\\A \"B\"\\togle-native-host.exe""#
        );
        assert_eq!(
            args[4],
            r#"mcp_servers.togle.args=["togle-test","togle","mcp"]"#
        );
        assert_eq!(
            args[6],
            r#"mcp_servers.togle.env_vars=["TOGLE_SESSION_KEY"]"#
        );
    }

    #[test]
    fn unsupported_starts_receive_neither_settings_nor_a_key() {
        let root = tempfile::tempdir().unwrap();
        for provider in [Provider::Grok, Provider::Antigravity, Provider::Hermes] {
            assert!(
                Tools::at(&place(), root.path(), provider)
                    .unwrap()
                    .is_none()
            );
        }
        assert!(!root.path().join(DIRECTORY).exists());
    }

    #[test]
    fn only_the_key_of_the_session_fits() {
        let root = tempfile::tempdir().unwrap();
        let open = || {
            let handed = Tools::at(&place(), root.path(), Provider::Codex);
            handed.unwrap().unwrap()
        };
        let (one, two) = (open(), open());
        assert_eq!(one.key.0.len(), 64);
        assert!(one.tools.fits(&one.key.0));
        assert!(!one.tools.fits(&two.key.0));
        assert!(!one.tools.fits(""));
        assert!(!one.tools.fits("${TOGLE_SESSION_KEY}"));
    }
}
