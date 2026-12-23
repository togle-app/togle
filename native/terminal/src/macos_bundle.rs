use anyhow::{Context, Result, bail, ensure};
use std::{ffi::OsString, fs, io::ErrorKind, path::PathBuf};
use togle_native_host::bundle_update::{BundleUpdate, HostBundle, launch_bundle_host};

pub struct ReleaseIdentity {
    pub app_id: &'static str,
    pub app_title: &'static str,
}

pub fn launch_arguments() -> Result<([OsString; 3], BundleUpdate, Option<ReleaseIdentity>)> {
    let executable = std::env::current_exe()?;
    let contents = executable
        .parent()
        .and_then(|folder| folder.parent())
        .context("The Native Dev application bundle is incomplete")?;
    ensure!(
        contents.ends_with("Contents"),
        "Launch the Native Dev application bundle"
    );
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("Could not locate your home folder")?;
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    // SAFETY: geteuid returns this process's effective OS user ID.
    let uid = unsafe { libc::geteuid() };
    let release = match fs::read_to_string(contents.join("Resources/native-channel")) {
        Ok(channel) => match channel.trim() {
            "beta" => Some((
                "Togle Native Beta",
                "beta",
                ReleaseIdentity {
                    app_id: "io.togle.app.beta",
                    app_title: "Togle Beta",
                },
            )),
            "stable" => Some((
                "Togle Native",
                "stable",
                ReleaseIdentity {
                    app_id: "io.togle.app",
                    app_title: "Togle",
                },
            )),
            _ => bail!("The Native Mac bundle has an invalid release channel"),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("Could not read the Native Mac release channel"),
    };
    let (data, endpoint, state_name) = if let Some((name, channel, _)) = &release {
        // Paired release service configuration needs its own activation path.
        // Do not pass an ambient Dev account or relay to a shipping host.
        ensure!(
            [
                "TOGLE_NATIVE_ACCOUNT_URL",
                "TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY",
                "TOGLE_NATIVE_RELAY_URL",
            ]
            .iter()
            .all(|key| std::env::var_os(key).is_none_or(|value| value.is_empty())),
            "This Native Mac release supports local work before paired release services are configured"
        );
        (
            Some(
                home.join("Library/Application Support")
                    .join(name)
                    .join("workspace"),
            ),
            runtime.join(format!("togle-native-{channel}-{uid}/host.sock")),
            *name,
        )
    } else {
        (
            std::env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from),
            std::env::var_os("TOGLE_NATIVE_DEV_SOCKET")
                .map(PathBuf::from)
                .unwrap_or_else(|| runtime.join(format!("togle-native-dev-{uid}/host.sock"))),
            "Togle Native Dev",
        )
    };
    let bundle = HostBundle::open(contents, data)?;

    let logs = home.join("Library/Logs").join(state_name);
    fs::create_dir_all(&logs)?;
    let update = launch_bundle_host(bundle, &endpoint, logs.join("host.log"), home.clone())?;
    if std::env::current_dir()?.parent().is_none() {
        std::env::set_current_dir(home)?;
    }
    Ok((
        [
            update.library.clone().into_os_string(),
            "workspace".into(),
            endpoint.into_os_string(),
        ],
        update,
        release.map(|(_, _, identity)| identity),
    ))
}
