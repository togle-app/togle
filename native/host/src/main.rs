use anyhow::{Context, Result};
use std::io::{self, Write};
use std::path::PathBuf;
use togle_native_host::{Client, codex_login, serve};
use togle_session::{Action, Reply, SecretText};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let endpoint = args.next().map(PathBuf::from).context(
        "Usage: togle-native-host <endpoint> <serve|list|start|shell|read|screen|input|stop|codex-start|codex-login|chat|update-work|shutdown>",
    )?;
    let action = args.next().context("Missing action")?;
    if endpoint == std::path::Path::new("profile-adapter") && action == "serve" {
        let provider = match argument(args.next(), "agent")?.as_str() {
            "claude" => togle_session::Provider::Claude,
            "hermes" => togle_session::Provider::Hermes,
            _ => anyhow::bail!("Unknown ACP profile agent"),
        };
        let id = argument(args.next(), "profile ID")?;
        let folder = args
            .next()
            .map(PathBuf::from)
            .context("Pass the project folder")?;
        anyhow::ensure!(args.next().is_none(), "Unexpected ACP profile arguments");
        return togle_native_host::run_profile_adapter(provider, &id, &folder);
    }
    if action == "serve" {
        return Ok(serve(&endpoint)?);
    }
    if action == "store-format" {
        println!("{}", togle_native_host::STORE_FORMAT);
        return Ok(());
    }
    if action == "verify-update" {
        let manifest = args
            .next()
            .map(PathBuf::from)
            .context("Pass the signed update manifest")?;
        let signature = args
            .next()
            .map(PathBuf::from)
            .context("Pass the manifest signature")?;
        let tag = argument(args.next(), "expected release tag")?;
        let asset = args
            .next()
            .map(PathBuf::from)
            .context("Pass the downloaded installer")?;
        anyhow::ensure!(
            args.next().is_none(),
            "Unexpected release verification arguments"
        );
        let verification = togle_native_host::verify_update(&manifest, &signature, &tag, &asset)?;
        println!("{verification}");
        return Ok(());
    }
    if action == "headless-key-format" && cfg!(all(target_os = "linux", feature = "reach-setup")) {
        println!("private-file-v1");
        return Ok(());
    }
    if action == "export-workspace" || action == "restore-workspace" {
        let path = args
            .next()
            .map(PathBuf::from)
            .context("Pass an absolute workspace copy path")?;
        let restore = if action == "restore-workspace" {
            Some(
                match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                    None | Some("--preview") => false,
                    Some("--apply") => true,
                    _ => anyhow::bail!("Choose --preview or --apply"),
                },
            )
        } else {
            None
        };
        anyhow::ensure!(args.next().is_none(), "Unexpected workspace copy arguments");
        println!("{}", togle_native_host::copy_workspace(&path, restore)?);
        return Ok(());
    }
    if action == "prepare-checklist-copy" {
        let source = args
            .next()
            .map(PathBuf::from)
            .context("Pass the original checklist")?;
        let output = args
            .next()
            .map(PathBuf::from)
            .context("Pass the path for the new checklist copy")?;
        anyhow::ensure!(args.next().is_none(), "Unexpected checklist copy arguments");
        println!(
            "{}",
            togle_native_host::prepare_checklist_copy(&source, &output)?
        );
        return Ok(());
    }
    if action == "prepare-task-rollback" {
        let baseline = args
            .next()
            .map(PathBuf::from)
            .context("Pass the Native workspace baseline copy")?;
        let original = args
            .next()
            .map(PathBuf::from)
            .context("Pass the original checklist copy")?;
        let current = args
            .next()
            .map(PathBuf::from)
            .context("Pass the current checklist copy")?;
        let candidate = args
            .next()
            .map(PathBuf::from)
            .context("Pass the path for the new checklist")?;
        anyhow::ensure!(args.next().is_none(), "Unexpected task rollback arguments");
        println!(
            "{}",
            togle_native_host::prepare_task_rollback(&baseline, &original, &current, &candidate)?
        );
        return Ok(());
    }
    if action == "import-agent-profiles"
        || action == "import-legacy-schedules"
        || action == "import-legacy-conversation"
    {
        let path = args
            .next()
            .map(PathBuf::from)
            .context("Pass an absolute path to the legacy export")?;
        let apply = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
            None | Some("--preview") => false,
            Some("--apply") => true,
            _ => anyhow::bail!("Choose --preview or --apply"),
        };
        anyhow::ensure!(args.next().is_none(), "Unexpected import arguments");
        let result = match action.to_str() {
            Some("import-agent-profiles") => togle_native_host::copy_agent_profiles(&path, apply)?,
            Some("import-legacy-schedules") => {
                togle_native_host::copy_legacy_schedules(&path, apply)?
            }
            _ => togle_native_host::copy_legacy_conversation(&path, apply)?,
        };
        println!("{result}");
        return Ok(());
    }
    if action == "stage-legacy-codex" || action == "stage-legacy-claude" {
        let session = session_id(args.next())?;
        let owner = args
            .next()
            .map(PathBuf::from)
            .context("Pass the copied account binding")?;
        let transcript = args
            .next()
            .map(PathBuf::from)
            .context("Pass the copied provider transcript")?;
        let apply = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
            None | Some("--preview") => false,
            Some("--apply") => true,
            _ => anyhow::bail!("Choose --preview or --apply"),
        };
        anyhow::ensure!(
            args.next().is_none(),
            "Unexpected conversation migration arguments"
        );
        let result = if action == "stage-legacy-codex" {
            togle_native_host::stage_legacy_codex(session, &owner, &transcript, apply)?
        } else {
            togle_native_host::stage_legacy_claude(session, &owner, &transcript, apply)?
        };
        println!("{result}");
        return Ok(());
    }
    if action == "codex-login" {
        let profile = args
            .next()
            .and_then(|arg| arg.into_string().ok())
            .context("Missing profile name")?;
        let program = args
            .next()
            .map(PathBuf::from)
            .context("Missing Codex executable")?;
        codex_login(&program, &profile, args)?;
        return Ok(());
    }
    let mut client = Client::connect(&endpoint)?;
    let reply = match action.to_str() {
        Some("status") => client.call(Action::HostInfo)?,
        Some("update-work") => {
            anyhow::ensure!(
                matches!(
                    client.call(Action::HostInfo)?,
                    Reply::HostInfo {
                        update_review: true,
                        ..
                    }
                ),
                "This host does not provide update work details"
            );
            client.call(Action::ReviewHostUpdate)?
        }
        Some("geni-ai-status") => client.call(Action::GeniConnection)?,
        Some("geni-ai-connect") => {
            let model = argument(args.next(), "OpenAI model ID")?;
            anyhow::ensure!(args.next().is_none(), "Pass the key through standard input");
            client.call(Action::SaveGeniConnection {
                model,
                key: read_secret("OpenAI API key")?,
            })?
        }
        Some("devices") => client.call(Action::DeviceSetup)?,
        Some("device-code") => client.call(Action::SendDeviceCode {
            email: argument(args.next(), "account email")?,
        })?,
        Some("device-verify") => client.call(Action::VerifyDeviceCode {
            email: argument(args.next(), "account email")?,
            code: read_secret("Togle sign-in code")?,
        })?,
        Some("device-join") => client.call(Action::JoinDeviceGroup {
            name: argument(args.next(), "device name")?,
            invitation: read_secret("Togle invitation")?,
            replace: false,
        })?,
        Some("device-rejoin") => client.call(Action::JoinDeviceGroup {
            name: argument(args.next(), "device name")?,
            invitation: read_secret("Invitation from your replacement computer")?,
            replace: true,
        })?,
        Some("device-agent-access") => {
            let device = argument(args.next(), "paired device ID")?;
            let enabled = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                Some("on") => true,
                Some("off") => false,
                _ => anyhow::bail!("Choose on or off for agent setup access"),
            };
            anyhow::ensure!(args.next().is_none(), "Pass only a device ID and on or off");
            client.call(Action::SetDeviceWorkspace {
                device,
                view: togle_session::WorkspaceView::AgentSetup,
                enabled,
            })?
        }
        Some("list") => client.call(Action::List)?,
        Some("resume-acp") => client.call(Action::ResumeAcp {
            session: session_id(args.next())?,
        })?,
        Some("import-tasks") => {
            let source = args
                .next()
                .map(PathBuf::from)
                .context("Pass a copied Markdown task list")?;
            let apply = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                None | Some("--preview") => false,
                Some("--apply") => true,
                _ => anyhow::bail!("Choose --preview or --apply"),
            };
            client.call(Action::ImportMarkdownTasks { source, apply })?
        }
        Some("shell") => client.call(Action::OpenShell {
            parent: session_id(args.next())?,
        })?,
        Some("codex-start") => {
            let profile = args
                .next()
                .and_then(|arg| arg.into_string().ok())
                .context("Missing profile name")?;
            let folder = args
                .next()
                .map(PathBuf::from)
                .context("Missing project folder")?;
            let program = args
                .next()
                .map(PathBuf::from)
                .context("Missing Codex executable")?;
            client.call(Action::StartCodex {
                program,
                profile,
                folder,
            })?
        }
        Some("codex-terminal") => client.call(Action::OpenCodexTerminal {
            session: session_id(args.next())?,
        })?,
        Some("chat") => client.call(Action::CodexChat {
            session: session_id(args.next())?,
        })?,
        Some("save-copied-image") => client.call(Action::SaveCopiedImage {
            session: session_id(args.next())?,
            image: session_id(args.next())?,
            destination: PathBuf::from(args.next().context("Pass an absolute image destination")?),
        })?,
        Some("chat-before") => client.call(Action::EarlierChat {
            session: session_id(args.next())?,
            before: argument(args.next(), "first visible message ID")?,
        })?,
        Some("start") => {
            let folder = args
                .next()
                .map(PathBuf::from)
                .context("Missing working directory")?;
            let program = args
                .next()
                .map(PathBuf::from)
                .context("Missing executable")?;
            let args = args
                .map(|s| s.into_string().ok().context("Expected UTF-8 arguments"))
                .collect::<Result<_>>()?;
            client.call(Action::Start {
                folder,
                program,
                args,
            })?
        }
        Some("read") => client.call(Action::Read {
            session: session_id(args.next())?,
            after: 0,
        })?,
        Some("screen") => client.call(Action::Screen {
            session: session_id(args.next())?,
            revision: None,
            history_rows: 0,
        })?,
        Some("input" | "stop") => {
            let session = session_id(args.next())?;
            let Reply::Acquired { next_input } =
                checked(client.call(Action::Acquire { session })?)?
            else {
                anyhow::bail!("Invalid host response");
            };
            if action == "input" {
                let mut bytes = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .context("Missing text")?
                    .into_bytes();
                bytes.push(b'\r');
                client.call(Action::Input {
                    session,
                    sequence: next_input,
                    bytes,
                })?
            } else {
                client.call(Action::Stop { session })?
            }
        }
        Some("shutdown") => client.call(Action::Shutdown)?,
        _ => anyhow::bail!("Unknown action"),
    };
    match print_reply(checked(reply)?, &mut io::stdout().lock()) {
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|io| io.kind() == io::ErrorKind::BrokenPipe) =>
        {
            Ok(())
        }
        result => result,
    }
}

fn print_reply(reply: Reply, out: &mut impl Write) -> Result<()> {
    match reply {
        Reply::Started(session) => writeln!(
            out,
            "{} [{}] {}",
            session.id,
            session.pid,
            session.folder.display()
        )?,
        Reply::Sessions(sessions) => {
            for session in sessions {
                writeln!(
                    out,
                    "{} [{}] {}",
                    session.id,
                    session.pid,
                    session.folder.display()
                )?;
            }
        }
        Reply::Output(output) => {
            if output.start != 0 {
                eprintln!("Earlier output is outside the retained window.");
            }
            out.write_all(&output.bytes)?;
        }
        Reply::Screen(screen) => {
            if let Some(frame) = screen.frame {
                for row in frame.rows {
                    let text: String = row
                        .into_iter()
                        .map(|cell| {
                            if cell.text.is_empty() {
                                " ".to_owned()
                            } else {
                                cell.text
                            }
                        })
                        .collect();
                    writeln!(out, "{}", text.trim_end())?;
                }
            }
        }
        Reply::ScreenUnavailable => {
            anyhow::bail!("Start the host with TOGLE_GHOSTTY_VT to read its screen")
        }
        Reply::Chat(chat) => writeln!(out, "{}", serde_json::to_string_pretty(&chat)?)?,
        Reply::EarlierChat(chat) => writeln!(out, "{}", serde_json::to_string_pretty(&chat)?)?,
        Reply::GeniConnection(connection) => {
            writeln!(out, "{}", serde_json::to_string(&connection)?)?
        }
        Reply::DeviceSetup(mut setup) => {
            if let Some(manager) = &mut setup.manager
                && matches!(
                    &manager.invite,
                    Some(togle_session::DeviceInvitation::Share { .. })
                )
            {
                manager.invite = None;
                setup.notice = Some("Copy the active invitation in Settings → Devices.".into());
            }
            writeln!(out, "{}", serde_json::to_string_pretty(&setup)?)?;
        }
        imported @ Reply::TaskImport { .. } => {
            writeln!(out, "{}", serde_json::to_string(&imported)?)?
        }
        info @ (Reply::HostInfo { .. } | Reply::HostUpdateReview { .. }) => {
            writeln!(out, "{}", serde_json::to_string(&info)?)?;
        }
        Reply::Ok | Reply::Queued => {}
        _ => anyhow::bail!("Invalid host response"),
    }
    Ok(())
}

fn argument(value: Option<std::ffi::OsString>, name: &str) -> Result<String> {
    value
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.trim().is_empty())
        .with_context(|| format!("Enter the {name}"))
}

fn read_secret(label: &str) -> Result<SecretText> {
    use std::io::{BufRead, IsTerminal};
    if io::stdin().is_terminal() {
        anyhow::bail!("Pass the {label} through redirected standard input");
    }
    let mut secret = SecretText(String::new());
    std::io::Read::take(io::stdin().lock(), 1202).read_line(&mut secret.0)?;
    anyhow::ensure!(
        (1..=1200).contains(&secret.0.trim().len()),
        "Invalid {label}"
    );
    Ok(secret)
}

fn session_id(arg: Option<std::ffi::OsString>) -> Result<u64> {
    Ok(arg
        .and_then(|s| s.into_string().ok())
        .context("Missing session ID")?
        .parse()?)
}

fn checked(reply: Reply) -> Result<Reply> {
    match reply {
        Reply::Error(message) => anyhow::bail!("{message}"),
        _ => Ok(reply),
    }
}
