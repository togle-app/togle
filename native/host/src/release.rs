use anyhow::{Context, Result, anyhow, ensure};
use rsa::{
    RsaPublicKey,
    pkcs1v15::{Signature, VerifyingKey},
    pkcs8::DecodePublicKey,
    signature::Verifier,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

// The existing distribution and Native Dev verifier share one pinned public key.
const RELEASE_KEY: &str = include_str!("../../../src/main/release-key.ts");
const MANIFEST_LIMIT: u64 = 128 * 1024;
const SIGNATURE_LIMIT: u64 = 1024;
const INSTALLER_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct Manifest {
    schema: u16,
    tag: String,
    assets: BTreeMap<String, Asset>,
}

#[derive(Deserialize, Serialize)]
struct Asset {
    sha256: String,
    size: u64,
}

pub fn verify_update(manifest: &Path, signature: &Path, tag: &str, asset: &Path) -> Result<String> {
    verify_with_key(RELEASE_KEY, manifest, signature, tag, asset)
}

fn verify_with_key(
    key: &str,
    manifest: &Path,
    signature: &Path,
    tag: &str,
    asset: &Path,
) -> Result<String> {
    let manifest = bounded_read(manifest, MANIFEST_LIMIT)?;
    let signature = bounded_read(signature, SIGNATURE_LIMIT)?;
    let encoded_key = key
        .split_once("-----BEGIN PUBLIC KEY-----")
        .and_then(|(_, after)| after.split_once("-----END PUBLIC KEY-----"))
        .context("The Togle release key is missing")?
        .0;
    let public = format!("-----BEGIN PUBLIC KEY-----{encoded_key}-----END PUBLIC KEY-----");
    let public = RsaPublicKey::from_public_key_pem(&public)
        .map_err(|_| anyhow!("The Togle release key is invalid"))?;
    let signature = Signature::try_from(signature.as_slice())
        .map_err(|_| anyhow!("The update manifest signature is invalid"))?;
    VerifyingKey::<Sha256>::new(public)
        .verify(&manifest, &signature)
        .map_err(|_| anyhow!("The update manifest signature did not verify"))?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest).context("The signed update manifest is invalid")?;
    ensure!(
        manifest.schema == 1 && manifest.tag == tag,
        "The signed update is for another release"
    );
    let name = asset
        .file_name()
        .and_then(|name| name.to_str())
        .context("Choose a named installer")?;
    let entry = manifest
        .assets
        .get(name)
        .context("The installer is missing from the signed update")?;
    ensure!(
        (1..=INSTALLER_LIMIT).contains(&entry.size),
        "Invalid signed installer size"
    );
    let mut file = File::open(asset)?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() == entry.size,
        "The installer size differs from the signed update"
    );
    let mut hash = Sha256::new();
    let consumed = io::copy(&mut (&mut file).take(entry.size + 1), &mut hash)?;
    ensure!(
        consumed == entry.size && format!("{:x}", hash.finalize()) == entry.sha256,
        "The installer checksum differs from the signed update"
    );
    Ok(serde_json::to_string(entry)?)
}

fn bounded_read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && (1..=limit).contains(&metadata.len()),
        "Invalid signed update file"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Invalid signed update file");
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    #[ignore = "uses Node to sign an isolated fixture with the existing release format"]
    fn verifies_a_compatible_signed_update_and_rejects_changes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let status = Command::new("node").arg("-e").arg(r#"
const crypto = require('node:crypto'), fs = require('node:fs');
const keys = crypto.generateKeyPairSync('rsa', { modulusLength: 3072, publicExponent: 65537 });
const asset = Buffer.from('disposable native installer');
const name = 'Togle-0.1.0-linux-x64-host.tar.gz';
const assets = { [name]: { sha256: crypto.createHash('sha256').update(asset).digest('hex'), size: asset.length } };
const manifest = Buffer.from(JSON.stringify({ schema: 1, tag: 'v0.1.0', assets }, null, 2) + '\n');
fs.writeFileSync(name, asset);
fs.writeFileSync('update.json', manifest);
fs.writeFileSync('update.json.sig', crypto.sign('sha256', manifest, keys.privateKey));
fs.writeFileSync('public.pem', keys.publicKey.export({ type: 'spki', format: 'pem' }));
        "#).current_dir(directory.path()).status()?;
        ensure!(
            status.success(),
            "Could not create the signed update fixture"
        );
        let manifest = directory.path().join("update.json");
        let signature = directory.path().join("update.json.sig");
        let asset = directory.path().join("Togle-0.1.0-linux-x64-host.tar.gz");
        let public = fs::read_to_string(directory.path().join("public.pem"))?;
        assert!(verify_with_key(&public, &manifest, &signature, "v0.1.0", &asset).is_ok());
        assert!(verify_with_key(&public, &manifest, &signature, "v0.1.0-beta.1", &asset).is_err());
        assert!(verify_update(&manifest, &signature, "v0.1.0", &asset).is_err());
        let mut content = fs::read(&asset)?;
        content[0] ^= 1;
        fs::write(&asset, &content)?;
        assert!(verify_with_key(&public, &manifest, &signature, "v0.1.0", &asset).is_err());
        content[0] ^= 1;
        fs::write(&asset, content)?;
        let mut signed = fs::read(&signature)?;
        signed[0] ^= 1;
        fs::write(&signature, signed)?;
        assert!(verify_with_key(&public, &manifest, &signature, "v0.1.0", &asset).is_err());
        Ok(())
    }
}
