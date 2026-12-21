"""Preflight the metadata and decoded profile for a Native iOS distribution build."""

import base64
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import sys
from urllib.parse import urlsplit


CHANNELS = {
    "beta": ("app.togle.mobile", "Togle Beta"),
    "production": ("app.togle.mobile.production", "Togle"),
}
BETA_ACCOUNT = "https://ipqnsfzjepjhdbbpwjfu.supabase.co"
BETA_RELAY = "wss://togle-courier.togle.app/v1"
TEAM_ID = r"[A-Z0-9]{10}"
VERSION_COMPONENT = r"(?:0|[1-9][0-9]*)"


def build_version(value):
    if not re.fullmatch(rf"{VERSION_COMPONENT}(?:\.{VERSION_COMPONENT}){{0,2}}", value):
        raise ValueError("Use an iOS build string composed of one to three nonnegative integers.")
    parts = tuple(int(part) for part in value.split("."))
    return parts + (0,) * (3 - len(parts))


def endpoint(value, scheme, path):
    url = urlsplit(value)
    if (value != value.strip() or any(ord(char) <= 32 for char in value)
            or url.scheme != scheme or not url.hostname or url.port not in (None, 443)
            or not re.fullmatch(r"[a-z0-9]+(?:[a-z0-9.-]*[a-z0-9])?", url.hostname)
            or not re.search(r"[a-z]", url.hostname) or "." not in url.hostname
            or url.hostname.endswith((".localhost", ".local"))
            or url.username is not None or url.password is not None
            or "?" in value or "#" in value or url.path not in path):
        raise ValueError("Configure an HTTPS account origin and a WSS Togle relay for the release channel.")
    return url


def public_client_key(value):
    if re.fullmatch(r"sb_publishable_[A-Za-z0-9_-]+", value):
        return True
    jwt = re.fullmatch(r"[A-Za-z0-9_-]+\.([A-Za-z0-9_-]+)\.[A-Za-z0-9_-]+", value)
    if jwt:
        encoded = jwt[1]
        try:
            claims = json.loads(base64.urlsafe_b64decode(encoded + "=" * (-len(encoded) % 4)))
            return isinstance(claims, dict) and claims.get("role") == "anon"
        except (ValueError, UnicodeError):
            pass
    return False


def release_config(env):
    channel = env.get("TOGLE_NATIVE_IOS_RELEASE_CHANNEL", "")
    if channel not in CHANNELS:
        raise ValueError("Set TOGLE_NATIVE_IOS_RELEASE_CHANNEL to beta or production.")
    marketing = env.get("TOGLE_NATIVE_IOS_VERSION", "")
    if not re.fullmatch(rf"{VERSION_COMPONENT}(?:\.{VERSION_COMPONENT}){{2}}", marketing):
        raise ValueError("Set TOGLE_NATIVE_IOS_VERSION to a numeric major.minor.patch version.")
    build = env.get("TOGLE_NATIVE_IOS_BUILD_VERSION", "")
    previous = build_version(env.get("TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION", ""))
    proposed = build_version(build)
    if proposed[0] == 0 or proposed <= previous:
        raise ValueError("Set the iOS build string above the previous published build string for this channel.")
    last_component = 3 if proposed[2] else 2 if proposed[1] else 1
    build = ".".join(str(part) for part in proposed[:last_component])

    if channel == "beta":
        account = env.get("TOGLE_ACCOUNT_SUPABASE_URL", "")
        public = env.get("TOGLE_ACCOUNT_SUPABASE_KEY", "")
        relay = BETA_RELAY
    else:
        account = env.get("TOGLE_PRODUCTION_ACCOUNT_URL", "")
        public = env.get("TOGLE_PRODUCTION_ACCOUNT_KEY", "")
        relay = env.get("TOGLE_PRODUCTION_RELAY", "")
    account_url = endpoint(account, "https", ("", "/"))
    relay_url = endpoint(relay, "wss", ("/v1",))
    origin = f"https://{account_url.hostname}"
    if not relay_url.hostname.endswith(".togle.app") or (
        channel == "beta" and origin != BETA_ACCOUNT
    ) or (
        channel == "production" and (origin == BETA_ACCOUNT or relay_url.hostname == urlsplit(BETA_RELAY).hostname)
    ):
        raise ValueError("Use the account origin and relay for the selected release channel.")
    if not public_client_key(public):
        raise ValueError("Use the release account service publishable or anon client key.")
    return channel, *CHANNELS[channel], marketing, build, origin, public, f"wss://{relay_url.hostname}/v1"


def distribution_profile(profile, identities, bundle, team, requested, now):
    if not re.fullmatch(TEAM_ID, team):
        raise ValueError("Set TOGLE_NATIVE_IOS_TEAM to the 10-character Apple Developer Team ID.")
    if not isinstance(profile, dict):
        raise ValueError("Choose a valid iOS provisioning profile.")
    entitlements = profile.get("Entitlements")
    if (not isinstance(entitlements, dict) or profile.get("TeamIdentifier") != [team]
            or entitlements.get("com.apple.developer.team-identifier") != team
            or "iOS" not in profile.get("Platform", ())):
        raise ValueError("Choose an iOS provisioning profile for the selected Apple team.")
    app_id = entitlements.get("application-identifier", "")
    prefix, _, profile_bundle = app_id.partition(".")
    if (profile_bundle != bundle or not re.fullmatch(TEAM_ID, prefix)
            or prefix not in profile.get("ApplicationIdentifierPrefix", ())):
        raise ValueError(f"Choose an App Store Connect provisioning profile for {bundle}.")
    if (entitlements.get("get-task-allow") is not False or "ProvisionedDevices" in profile
            or "ProvisionsAllDevices" in profile):
        raise ValueError("Use an App Store Connect profile without development or device provisioning.")
    expiration = profile.get("ExpirationDate")
    if not isinstance(expiration, datetime) or expiration.replace(tzinfo=timezone.utc) <= now:
        raise ValueError("The App Store Connect provisioning profile has expired.")
    groups = entitlements.get("keychain-access-groups", ())
    if app_id not in groups and f"{prefix}.*" not in groups:
        raise ValueError("The profile does not authorize the app's own Keychain access group.")

    certificates = profile.get("DeveloperCertificates", ())
    if len(certificates) != 1 or not isinstance(certificates[0], bytes):
        raise ValueError("The App Store Connect profile must contain one distribution certificate.")
    # Apple's security tool identifies a signing identity by its certificate fingerprint.
    fingerprint = hashlib.sha1(certificates[0], usedforsecurity=False).hexdigest().upper()
    installed = re.findall(r'^\s*\d+\)\s+([A-Fa-f0-9]{40})\s+"(Apple Distribution: [^"]+)"',
                           identities, re.MULTILINE)
    if not any(digest.upper() == fingerprint and (requested == name or requested.upper() == fingerprint)
               for digest, name in installed):
        raise ValueError("Choose the installed Apple Distribution identity in the App Store Connect profile.")
    return fingerprint, {
        "application-identifier": app_id,
        "com.apple.developer.team-identifier": team,
        "get-task-allow": False,
        "keychain-access-groups": [app_id],
    }


def main():
    try:
        if sys.argv[1:] == ["config"]:
            print(*release_config(os.environ), sep="\n")
        elif len(sys.argv) == 6 and sys.argv[1] == "profile":
            profile, identities, bundle, output = sys.argv[2:]
            with open(profile, "rb") as stream:
                metadata = plistlib.load(stream)
            fingerprint, entitlements = distribution_profile(
                metadata, Path(identities).read_text(encoding="utf-8"), bundle,
                os.environ.get("TOGLE_NATIVE_IOS_TEAM", ""),
                os.environ.get("TOGLE_NATIVE_IOS_SIGN_IDENTITY", ""), datetime.now(timezone.utc),
            )
            with open(output, "wb") as stream:
                plistlib.dump(entitlements, stream)
            print(fingerprint)
        else:
            raise ValueError("Choose config or profile for the iOS distribution preflight.")
    except (OSError, ValueError, plistlib.InvalidFileException) as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
