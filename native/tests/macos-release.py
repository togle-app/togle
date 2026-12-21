"""Rehearse signed Mac release staging with a disposable pinned Native host."""

import argparse
from pathlib import Path
import shutil
import stat
import subprocess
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
    contents = app + "/Contents/"
    revision = "e" * 64

    def shell(expression, *argv, check=True):
        result = subprocess.run(["sh", "-eu", "-c", '. "$1"; shift; ' + expression, "signed-mac",
                                 common, *argv], text=True, capture_output=True)
        if check and result.returncode:
            raise RuntimeError(result.stderr)
        return result

    def pack(destination, *, extra=False, linked_helper=False, missing_ticket=False, equivalent=False):
        with ZipFile(destination, "w", ZIP_DEFLATED) as archive:
            regular = {
                contents + "Info.plist": b"<plist>Fixture</plist>",
                contents + "Resources/native-revision": (revision + "\n").encode(),
                contents + "_CodeSignature/CodeResources": b"Local fixture signature file",
            }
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

    def sign(asset):
        key = args.fixture_signing_key.resolve()
        subprocess.run(["node", signer, "sign", key, asset], check=True, capture_output=True)
        subprocess.run(["node", signer, "manifest", key, tag, root, asset], check=True, capture_output=True)

    def stage(asset, directory, expected=tag, check=True):
        target = root / directory
        target.mkdir()
        output = shell('mac_release_stage "$@"', host, expected, "x64", manifest, signature, asset,
                       target, check=check)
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

    print("Pinned signature verification and Mac app staging passed. Altered, mistagged, extra-path, symlink and missing-ticket archives were refused.")
    print(installed)


if __name__ == "__main__":
    main()
