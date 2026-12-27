"""Exercise the Native iOS release preflight without Apple signing inputs."""

import base64
from datetime import datetime, timedelta, timezone
import hashlib
from pathlib import Path
import runpy
import unittest


PREFLIGHT = runpy.run_path(str(Path(__file__).resolve().parents[1] / "android-replay/ios-release.py"))


class ReleasePreflight(unittest.TestCase):
    def setUp(self):
        self.release_config = PREFLIGHT["release_config"]
        self.distribution_profile = PREFLIGHT["distribution_profile"]
        self.config = {
            "TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "beta",
            "TOGLE_NATIVE_IOS_VERSION": "0.1.0",
            "TOGLE_NATIVE_IOS_BUILD_VERSION": "70.1",
            "TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION": "70",
            "TOGLE_ACCOUNT_SUPABASE_URL": PREFLIGHT["BETA_ACCOUNT"],
            "TOGLE_ACCOUNT_SUPABASE_KEY": "sb_publishable_fixture",
            "TOGLE_NATIVE_ACCOUNT_URL": "https://dev.example.com",
            "TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY": "sb_publishable_dev_fixture",
            "TOGLE_NATIVE_RELAY_URL": "wss://dev.togle.app/v1",
        }
        self.team = "TESTTEAM01"
        self.prefix = "TESTPREFIX"
        self.bundle = "app.togle.mobile"
        self.app_id = f"{self.prefix}.{self.bundle}"
        self.now = datetime(2026, 12, 21, tzinfo=timezone.utc)
        certificate = b"synthetic fixture certificate fingerprint input"
        self.fingerprint = hashlib.sha1(certificate, usedforsecurity=False).hexdigest().upper()
        self.identity = "Apple Distribution: Fixture Team (TESTTEAM01)"
        self.installed = f'  1) {self.fingerprint} "{self.identity}"\n     1 valid identities found\n'
        self.profile = {
            "ApplicationIdentifierPrefix": [self.prefix],
            "DeveloperCertificates": [certificate],
            "ExpirationDate": self.now.replace(tzinfo=None) + timedelta(days=1),
            "Platform": ["iOS"],
            "TeamIdentifier": [self.team],
            "Entitlements": {
                "application-identifier": self.app_id,
                "com.apple.developer.team-identifier": self.team,
                "get-task-allow": False,
                "keychain-access-groups": [f"{self.prefix}.*", "com.apple.token"],
            },
        }

    def profile_metadata(self, **options):
        arguments = dict(profile=self.profile, identities=self.installed, bundle=self.bundle,
                         team=self.team, requested=self.identity, now=self.now)
        return self.distribution_profile(**(arguments | options))

    def test_preserves_both_release_bundle_ids(self):
        beta = self.release_config(self.config)
        self.assertEqual(beta[:5], ("beta", "app.togle.mobile", "Togle Beta", "0.1.0", "70.1"))
        self.assertEqual(beta[-1], PREFLIGHT["BETA_RELAY"])
        self.assertEqual(self.release_config(self.config | {"TOGLE_NATIVE_IOS_BUILD_VERSION": "70.1.0"}), beta)
        production = self.release_config(self.config | {
            "TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "production",
            "TOGLE_PRODUCTION_ACCOUNT_URL": "https://production.example.com/",
            "TOGLE_PRODUCTION_ACCOUNT_KEY": "sb_publishable_production_fixture",
            "TOGLE_PRODUCTION_RELAY": "wss://prod-relay.togle.app/v1",
        })
        self.assertEqual(production[:5], ("production", "app.togle.mobile.production", "Togle", "0.1.0", "70.1"))
        self.assertEqual(production[-3], "https://production.example.com")
        self.assertEqual(production[-1], PREFLIGHT["PRODUCTION_RELAY"])

    def test_production_accepts_only_its_own_relay(self):
        for relay in (
            PREFLIGHT["BETA_RELAY"],
            "wss://dev-relay.togle.app/v1",
            "wss://production.togle.app/v1",
            "wss://prod-relay.example.com/v1",
            "wss://prod-relay.togle.app.example.com/v1",
            "wss://prod-relay.togle.app:8443/v1",
            "wss://prod-relay.togle.app",
            "ws://prod-relay.togle.app/v1",
            "",
        ):
            with self.subTest(relay=relay), self.assertRaises(ValueError):
                self.release_config(self.config | {
                    "TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "production",
                    "TOGLE_PRODUCTION_ACCOUNT_URL": "https://production.example.com/",
                    "TOGLE_PRODUCTION_ACCOUNT_KEY": "sb_publishable_production_fixture",
                    "TOGLE_PRODUCTION_RELAY": relay,
                })

    def test_rejects_unsafe_release_inputs(self):
        for overrides in (
            {"TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "dev"},
            {"TOGLE_NATIVE_IOS_VERSION": "0.1.0-beta.70"},
            {"TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION": ""},
            {"TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION": "70.1.0"},
            {"TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION": "71"},
            {"TOGLE_ACCOUNT_SUPABASE_URL": "http://localhost:54321"},
            {"TOGLE_ACCOUNT_SUPABASE_URL": "https://dev.example.com"},
            {"TOGLE_ACCOUNT_SUPABASE_KEY": ""},
            {"TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "production"},
            {"TOGLE_NATIVE_IOS_RELEASE_CHANNEL": "production",
             "TOGLE_PRODUCTION_ACCOUNT_URL": PREFLIGHT["BETA_ACCOUNT"],
             "TOGLE_PRODUCTION_ACCOUNT_KEY": "sb_publishable_fixture",
             "TOGLE_PRODUCTION_RELAY": PREFLIGHT["BETA_RELAY"]},
        ):
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                self.release_config(self.config | overrides)

    def test_accepts_anon_and_rejects_privileged_jwt(self):
        def fixture_key(role):
            claims = base64.urlsafe_b64encode(f'{{"role":"{role}"}}'.encode()).decode().rstrip("=")
            return f"fixture.{claims}.signature"

        self.release_config(self.config | {"TOGLE_ACCOUNT_SUPABASE_KEY": fixture_key("anon")})
        with self.assertRaisesRegex(ValueError, "publishable or anon"):
            self.release_config(self.config | {"TOGLE_ACCOUNT_SUPABASE_KEY": fixture_key("service_role")})

    def test_limits_signing_to_its_certificate_and_keychain_group(self):
        fingerprint, entitlements = self.profile_metadata()
        self.assertEqual(fingerprint, self.fingerprint)
        self.assertEqual(self.profile_metadata(requested=self.fingerprint.lower())[0], fingerprint)
        self.assertEqual(entitlements["keychain-access-groups"], [self.app_id])
        self.assertIs(entitlements["get-task-allow"], False)

    def test_rejects_mismatched_profiles_and_development_identities(self):
        for overrides in (
            {"team": "OTHERTEAM1"},
            {"bundle": "app.togle.mobile.production"},
            {"identities": self.installed.replace("Apple Distribution", "Apple Development")},
            {"identities": self.installed.replace(self.fingerprint, "0" * 40)},
            {"profile": self.profile | {"ProvisionedDevices": ["a fixture iPhone"]}},
            {"profile": self.profile | {"ProvisionsAllDevices": True}},
            {"profile": self.profile | {"ExpirationDate": self.now.replace(tzinfo=None)}},
            {"profile": self.profile | {"Entitlements": self.profile["Entitlements"] | {"get-task-allow": True}}},
            {"profile": self.profile | {"Entitlements": self.profile["Entitlements"] | {
                "application-identifier": f"{self.prefix}.*"}}},
        ):
            with self.assertRaises(ValueError):
                self.profile_metadata(**overrides)


if __name__ == "__main__":
    unittest.main()
