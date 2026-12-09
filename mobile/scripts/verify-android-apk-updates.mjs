import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';

const [aapt2, apk, channel] = process.argv.slice(2);
if (!aapt2 || !apk || (channel !== 'beta' && channel !== 'production')) {
  throw new Error('Run node scripts/verify-android-apk-updates.mjs <aapt2> <apk> <beta|production>.');
}

const apkUpdaterEnabled = channel === 'beta';
const permissions = execFileSync(aapt2, ['dump', 'permissions', apk], { encoding: 'utf8' });
assert.match(permissions, /^package: app\.togle\.mobile\r?$/m, 'Expected the Android release package.');
assert.equal(
  permissions.includes("uses-permission: name='android.permission.REQUEST_INSTALL_PACKAGES'"),
  apkUpdaterEnabled,
  `Unexpected APK install permission for the ${channel} build.`,
);

const manifest = execFileSync(aapt2, ['dump', 'xmltree', '--file', 'AndroidManifest.xml', apk], { encoding: 'utf8' });
const provider = manifest.split(/^\s*E: /m).find(element =>
  element.startsWith('provider ') && /:authorities\([^)]*\)="app\.togle\.mobile\.updates"/.test(element),
);
assert.equal(Boolean(provider), apkUpdaterEnabled, `Unexpected APK sharing provider for the ${channel} build.`);
if (provider) {
  assert.match(provider, /:exported\([^)]*\)=false/, 'The APK sharing provider must be private.');
  assert.match(provider, /:grantUriPermissions\([^)]*\)=true/, 'The installer needs temporary access to the verified APK.');
}

console.log(`The ${channel} Android APK has the expected updater configuration.`);
