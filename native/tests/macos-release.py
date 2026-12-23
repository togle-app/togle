"""Rehearse signed Mac release staging with a disposable pinned Native host."""

import argparse
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import sys
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture_host", type=Path, help="Host built with the fixture public key")
    parser.add_argument("ghostty", type=Path, help="Ghostty library for the fixture platform")
    parser.add_argument("fixture_signing_key", type=Path, help="Disposable key matching the fixture host")
    parser.add_argument("work", type=Path, help="New directory for the archives and staged Mac app")
    args = parser.parse_args()
    native = Path(__file__).resolve().parents[1]
    signer = native.parent / "scripts/release-key.mjs"
    common = native / "macos-release.sh"
    root = args.work.resolve()
    root.mkdir()
    cache = root / "cache"
    cache.mkdir()
    manifest = root / "togle-update.json"
    signature = root / "togle-update.json.sig"
    host = args.fixture_host.resolve()
    tag = "v0.1.0-beta.99"
    bundle_name = f"Togle-Native-{tag[1:]}-x64-mac.zip"
    bundle = root / bundle_name
    app = "Togle Native Dev.app"
    revision = "e" * 64

    def shell(expression, *argv, check=True):
        result = subprocess.run(["sh", "-eu", "-c", '. "$1"; shift; ' + expression, "signed-mac",
                                 common, *argv], text=True, capture_output=True)
        if check and result.returncode:
            raise RuntimeError(result.stderr)
        return result

    def pack(destination, *, extra=False, linked_helper=False, missing_ticket=False, equivalent=False,
             release=None, missing_channel=False):
        app_name, plist = app, b"<plist>Fixture</plist>"
        if release:
            channel, app_name, bundle_id, release_tag = release
            plist = plistlib.dumps({
                "CFBundleIdentifier": bundle_id,
                "CFBundleName": app_name.removesuffix(".app"),
                "CFBundleExecutable": "togle-native-terminal",
                "CFBundleShortVersionString": release_tag[1:].partition("-beta.")[0],
                "CFBundleVersion": "10.2",
                "TogleReleaseTag": release_tag,
            })
        contents = app_name + "/Contents/"
        with ZipFile(destination, "w", ZIP_DEFLATED) as archive:
            regular = {
                contents + "Info.plist": plist,
                contents + "Resources/native-revision": (revision + "\n").encode(),
                contents + "_CodeSignature/CodeResources": b"Local fixture signature file",
            }
            if release and not missing_channel:
                regular[contents + "Resources/native-channel"] = f"{channel}\n".encode()
            if release:
                regular[contents + "Resources/Togle.icns"] = b"Local fixture icon"
            if not missing_ticket:
                regular[contents + "CodeResources"] = b"Local fixture ticket" + (b" alternate" if equivalent else b"")
            for name, payload in regular.items():
                entry = ZipInfo(name)
                entry.create_system = 3
                entry.external_attr = (stat.S_IFREG | 0o600) << 16
                archive.writestr(entry, payload)
            helper = contents + "Helpers/togle-native-host"
            if linked_helper:
                entry = ZipInfo(helper)
                entry.create_system = 3
                entry.external_attr = (stat.S_IFLNK | 0o777) << 16
                archive.writestr(entry, "../outside")
            elif extra or missing_ticket:
                archive.writestr(helper, b"Fixture helper")
            else:
                archive.write(host, helper)
            if linked_helper or extra or missing_ticket:
                archive.writestr(contents + "MacOS/togle-native-terminal", b"Fixture window")
                archive.writestr(contents + "Frameworks/libghostty-vt.dylib", b"Fixture library")
            else:
                archive.write(host, contents + "MacOS/togle-native-terminal")
                archive.write(args.ghostty, contents + "Frameworks/libghostty-vt.dylib")
            if extra:
                archive.writestr("../outside", b"Unexpected signed path")

    def sign(asset, release_tag=tag):
        key = args.fixture_signing_key.resolve()
        subprocess.run(["node", signer, "sign", key, asset], check=True, capture_output=True)
        subprocess.run(["node", signer, "manifest", key, release_tag, root, asset], check=True, capture_output=True)

    def stage(asset, directory, expected=tag, check=True, channel="dev"):
        target = root / directory
        target.mkdir()
        output = shell('mac_release_stage "$@"', host, expected, "x64", manifest, signature, asset,
                       target, channel, check=check)
        return target, output

    def reject(asset, directory, error, expected=tag):
        target, output = stage(asset, directory, expected, check=False)
        assert output.returncode and error in output.stderr, output
        assert not (target / "published").exists() and not any(cache.iterdir())
        assert not (root / "outside").exists()

    pack(bundle)
    sign(bundle)
    tampered = root / "tampered" / bundle_name
    tampered.parent.mkdir()
    shutil.copyfile(bundle, tampered)
    with tampered.open("r+b") as binary:
        binary.seek(12)
        original = binary.read(1)
        binary.seek(12)
        binary.write(bytes([original[0] ^ 1]))
    reject(tampered, "altered", "Signature verification failed")

    wrong_tag = "v0.1.0-beta.98"
    wrong_bundle = root / bundle_name.replace(tag[1:], wrong_tag[1:])
    shutil.copyfile(bundle, wrong_bundle)
    reject(wrong_bundle, "mistagged", "Signature verification failed", wrong_tag)

    for flag, description in (("extra", "extra-path"), ("linked_helper", "symlink"), ("missing_ticket", "missing-ticket")):
        alternate = root / description / bundle_name
        alternate.parent.mkdir()
        pack(alternate, **{flag: True})
        sign(alternate)
        reject(alternate, "rejected-" + description, "does not contain the expected Native Mac app files")

    sign(bundle)
    target, staged = stage(bundle, "first")
    assert staged.stdout.strip() == revision, staged
    installed = Path(shell('mac_release_publish "$@"', target, cache, revision).stdout.strip())
    assert installed == cache / revision / app
    assert (installed / "Contents/CodeResources").read_bytes() == b"Local fixture ticket"
    assert (installed / "Contents/Helpers/togle-native-host").stat().st_mode & stat.S_IXUSR
    again, _ = stage(bundle, "repeat")
    assert Path(shell('mac_release_publish "$@"', again, cache, revision).stdout.strip()) == installed

    alternate = root / "different-archive" / bundle_name
    alternate.parent.mkdir()
    pack(alternate, equivalent=True)
    sign(alternate)
    proposed, _ = stage(alternate, "collision")
    denied = shell('mac_release_publish "$@"', proposed, cache, revision, check=False)
    assert denied.returncode and "already occupies" in denied.stderr, denied
    assert (installed / "Contents/CodeResources").read_bytes() == b"Local fixture ticket"

    shell('mac_release_newer_build "$@"', "10.2", "9.99.99")
    for proposed_build in ("10.1.99", "10.2.0", "010.3", "10.100", "10.3\n11"):
        assert shell('mac_release_newer_build "$@"', proposed_build, "10.2", check=False).returncode

    for release in (("beta", "Togle Beta.app", "io.togle.app.beta", "v0.2.0-beta.1"),
                    ("stable", "Togle.app", "io.togle.app", "v0.2.0")):
        channel, app_name, bundle_id, release_tag = release
        channel_cache = root / channel
        channel_cache.mkdir()
        release_bundle = channel_cache / f"Togle-Native-{release_tag[1:]}-x64-mac.zip"
        pack(release_bundle, release=release)
        sign(release_bundle, release_tag)
        target, staged = stage(release_bundle, f"{channel}-first", release_tag, channel=channel)
        assert staged.stdout.strip() == revision, staged
        published = Path(shell('mac_release_publish "$@"', target, channel_cache, revision, channel).stdout.strip())
        assert published == channel_cache / revision / app_name
        marker = published / "Contents/Resources/native-channel"
        assert marker.read_text().strip() == channel
        assert (published / "Contents/Resources/Togle.icns").read_bytes() == b"Local fixture icon"

        if sys.platform == "darwin":
            assert shell('mac_release_check_metadata "$@"', published, channel, release_tag).stdout.strip() == "10.2"
            wrong_release_tag = "v0.2.0-beta.2" if channel == "beta" else "v0.2.1"
            denied = shell('mac_release_check_metadata "$@"', published, channel, wrong_release_tag, check=False)
            assert denied.returncode and "different release tag" in denied.stderr, denied
            plist_path = published / "Contents/Info.plist"
            plist = plistlib.loads(plist_path.read_bytes())
            plist["CFBundleIdentifier"] = "app.togle.native.dev"
            plist_path.write_bytes(plistlib.dumps(plist))
            denied = shell('mac_release_check_metadata "$@"', published, channel, release_tag, check=False)
            assert denied.returncode and "different channel identifier" in denied.stderr, denied
            plist["CFBundleIdentifier"] = bundle_id
            plist_path.write_bytes(plistlib.dumps(plist))
            marker.write_text("dev\n")
            denied = shell('mac_release_check_metadata "$@"', published, channel, release_tag, check=False)
            assert denied.returncode and "different release channel marker" in denied.stderr, denied

        for other in ("dev", "stable" if channel == "beta" else "beta"):
            target, denied = stage(release_bundle, f"{channel}-as-{other}", release_tag, check=False, channel=other)
            assert denied.returncode and not (target / "published").exists(), denied
        omitted = root / f"{channel}-missing-channel"
        omitted.mkdir()
        omitted_bundle = omitted / release_bundle.name
        pack(omitted_bundle, release=release, missing_channel=True)
        sign(omitted_bundle, release_tag)
        target, denied = stage(omitted_bundle, f"{channel}-no-marker", release_tag, check=False, channel=channel)
        assert denied.returncode and "does not contain the expected Native Mac app files" in denied.stderr, denied
        assert not (target / "published").exists()

    print("Pinned signature verification and Mac app staging passed. Altered, mistagged, extra-path, symlink and missing-ticket archives were refused.")
    print("Beta and stable release staging, version comparisons and channel separation passed.")
    print(installed)


if __name__ == "__main__":
    main()
