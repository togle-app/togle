use anyhow::{Context, Result, ensure};
use std::{ffi::OsString, fs, path::PathBuf};
use togle_native_host::bundle_update::{BundleUpdate, HostBundle, launch_bundle_host};

pub fn launch_arguments() -> Result<([OsString; 3], BundleUpdate)> {
    let executable = std::env::current_exe()?;
    let contents = executable
        .parent()
        .and_then(|folder| folder.parent())
        .context("The Native Dev application bundle is incomplete")?;
    ensure!(
        contents.ends_with("Contents"),
        "Launch the Native Dev application bundle"
    );
    let bundle = HostBundle::open(
        contents,
        std::env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from),
    )?;
    let ghostty = bundle.library();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("Could not locate your home folder")?;
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    // SAFETY: geteuid returns this process's effective OS user ID.
    let uid = unsafe { libc::geteuid() };
    let endpoint = std::env::var_os("TOGLE_NATIVE_DEV_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime.join(format!("togle-native-dev-{uid}/host.sock")));

    let logs = home.join("Library/Logs/Togle Native Dev");
    fs::create_dir_all(&logs)?;
    let update = launch_bundle_host(bundle, &endpoint, logs.join("host.log"), home.clone())?;
    if std::env::current_dir()?.parent().is_none() {
        std::env::set_current_dir(home)?;
    }
    Ok((
        [
            ghostty.into_os_string(),
            "workspace".into(),
            endpoint.into_os_string(),
        ],
        update,
    ))
}
