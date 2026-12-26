//! GitHub CLI as the source of a check: who sees it as a choice, and that a
//! check never gets another source by itself. GitHub CLI is made up here.
use super::*;
use crate::{github::tests::pretend, workspace::Workspace};
use std::{env, fs, process::Command, time::Duration};

const CHILD: &str = "TOGLE_TEST_SOURCE_CHILD";

#[test]
fn github_cli_is_a_choice_and_never_a_silent_change() -> Result<()> {
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        return exercise(&root);
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let program = dir.path().join("codex.exe");
    fs::write(&program, b"not a program")?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "server::service_agents::source::github_cli_is_a_choice_and_never_a_silent_change",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &program)
        .env("TOGLE_NATIVE_GH", pretend(dir.path(), "pretend-gh"))
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_SHARED_FOLDER")
        .status()?;
    ensure!(child.success() && root.join("completed").exists());
    Ok(())
}

/// Waits for the answer of GitHub CLI and reviews without asking again.
fn review(host: &mut Host, folder: &Path, service: Service) -> Result<Report> {
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while service == Service::Github && host.github.tool(true).is_none() {
        ensure!(std::time::Instant::now() < until, "GitHub CLI did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
    let now = workspace::now();
    Ok(host
        .service_options(folder, service, None, Some(now))?
        .report)
}

fn sources(report: &Report) -> Vec<Option<&str>> {
    let choices = report.choices.iter();
    choices.map(|choice| choice.github.as_deref()).collect()
}

fn exercise(root: &Path) -> Result<()> {
    let now = workspace::now();
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    let profile = local::save(Provider::Codex, None, "Work")?;
    let home = local::home(Provider::Codex, &profile.id)?;
    fs::write(home.join("auth.json"), b"{}")?;
    let folder = root.join("Project");
    fs::create_dir_all(folder.join(".git"))?;
    let folder = folder.canonicalize()?;
    let mood = |mood: &str| fs::write(root.with_file_name("mood.txt"), mood);
    const APP: Option<&str> = Some("acme/app");

    // The project belongs to no repository yet.
    let report = review(&mut host, &folder, Service::Github)?;
    assert_eq!(report.cli, Some(GithubCli::NoRepository));
    assert_eq!(sources(&report), [None]);
    let remote = "[remote \"origin\"]\n\turl = https://github.com/acme/app.git\n";
    fs::write(folder.join(".git/config"), remote)?;

    let report = review(&mut host, &folder, Service::Github)?;
    assert_eq!(report.cli, Some(GithubCli::Ready));
    assert_eq!(sources(&report), [None, APP]);
    let [mcp, cli] = &report.choices[..] else {
        unreachable!()
    };
    assert_eq!(cli.name, format!("{} · GitHub CLI · acme/app", mcp.name));
    assert_eq!(cli.profile(), mcp.name);
    assert!(mcp.key != cli.key && mcp.offer != cli.offer);
    let (mcp, cli) = (mcp.key.clone(), cli.key.clone());
    let listed = report.tools.context("No tools")?;
    assert_eq!(listed, reading::tools(Service::Github));
    // No other service asks GitHub CLI.
    let report = review(&mut host, &folder, Service::Email)?;
    assert_eq!((report.cli, sources(&report)), (None, vec![None]));

    // A profile with a connection to GitHub uses that one.
    let settings = home.join("config.toml");
    fs::write(&settings, "[mcp_servers.github]\ncommand = \"a\"\n")?;
    let report = review(&mut host, &folder, Service::Github)?;
    assert_eq!(sources(&report), [None]);
    fs::remove_file(&settings)?;

    // A sign-in that ended offers nothing.
    mood("signed-out")?;
    host.github = Default::default();
    let report = review(&mut host, &folder, Service::Github)?;
    assert_eq!(report.cli, Some(GithubCli::SignedOut));
    assert_eq!(sources(&report), [None]);

    // Someone chose GitHub CLI. The check keeps it while the sign-in is gone,
    // and the MCP connection is only an offer.
    let service = Service::Github;
    let repository = APP.map(str::to_owned);
    let job = host.workspace.connect_for(
        profile,
        service,
        folder.clone(),
        true,
        now,
        None,
        repository,
    )?;
    let version = |host: &Host| host.workspace.job_version(job.id).unwrap();
    let report = review(&mut host, &folder, service)?;
    assert_eq!(sources(&report), [APP]);
    assert_eq!(report.choices[0].key, cli);
    let mut records = |enabled: bool, state| -> Result<()> {
        let at = version(&host);
        let (_, mut run) = host.workspace.claim(job.id, at, now, false, None)?;
        run.state = state;
        if state == togle_session::JobState::Failed {
            host.workspace.fail_service_check(job.id, run, false)?;
        } else {
            host.workspace.update_run(run)?;
        }
        ensure!(host.workspace.scheduled_jobs(now).jobs[0].enabled == enabled);
        Ok(())
    };
    records(false, togle_session::JobState::Failed)?;
    let report = review(&mut host, &folder, service)?;
    assert_eq!(sources(&report), [APP, None]);
    assert_eq!(report.choices[0].state, State::NeedsAccess);
    assert_eq!(report.choices[1].state, State::Available);
    let keys = [&report.choices[0].key, &report.choices[1].key];
    assert_eq!(keys, [&cli, &mcp]);

    // The change is a choice of its own, and it leaves nothing of the first
    // source.
    let old = version(&host);
    let next = host.workspace.change_source(job.id, old, None)?;
    assert!(host.workspace.change_source(job.id, old, None).is_err());
    assert_eq!(host.workspace.github_repository(job.id), None);
    assert!(!host.workspace.connected_service(job.id));
    let wrong = Some("-R/app".to_owned());
    assert!(host.workspace.change_source(job.id, next, wrong).is_err());
    mood("")?;
    host.github = Default::default();
    let report = review(&mut host, &folder, service)?;
    assert_eq!(sources(&report), [None, APP]);
    assert_eq!(report.choices[0].state, State::NeedsAccess);
    host.workspace
        .change_source(job.id, next, APP.map(str::to_owned))?;
    drop(host);
    // The choice survives a restart.
    let saved = Workspace::open(root)?;
    assert_eq!(saved.github_repository(job.id), APP);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
