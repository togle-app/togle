use anyhow::{Context, Result, ensure};
use std::{ffi::OsString, path::PathBuf};
use togle_native_host::bundle_update::{BundleUpdate, HostBundle, launch_bundle_host};

pub fn launch_arguments(
    args: &mut impl Iterator<Item = OsString>,
) -> Result<([OsString; 3], BundleUpdate)> {
    let mut path = |label| args.next().map(PathBuf::from).context(label);
    let host = path("Missing the built Native Dev host")?;
    let library = path("Missing the Ghostty library")?;
    let releases = path("Missing the Native Dev host cache")?;
    let endpoint = path("Missing the Native Dev host socket")?;
    let revision = args.next();
    ensure!(
        args.next().is_none(),
        "Too many Native Dev launcher arguments"
    );
    let data = std::env::var_os("TOGLE_NATIVE_DEV_DATA").map(PathBuf::from);
    let bundle = if let Some(revision) = revision {
        let revision = revision
            .to_str()
            .context("Invalid Native Dev host revision")?;
        HostBundle::open_dev(&releases, revision, data)?
    } else {
        HostBundle::stage_dev(&releases, &host, &library, data)?
    };
    let update = launch_bundle_host(
        bundle,
        &endpoint,
        releases.join("host.log"),
        std::env::current_dir()?,
    )?;
    Ok((
        [
            update.library.clone().into_os_string(),
            "workspace".into(),
            endpoint.into_os_string(),
        ],
        update,
    ))
}
