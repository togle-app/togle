import { readFile } from 'node:fs/promises';
import config from '../updates/config.json' with { type: 'json' };

function xmlText(value) {
  return value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
}

export function iosChannelSettings(channel) {
  const identity = {
    dev: ['app.togle.mobile.dev', 'Togle Dev'],
    beta: ['app.togle.mobile', 'Togle Beta'],
    production: ['app.togle.mobile.production', 'Togle'],
  }[channel];
  if (!identity) throw new Error('Unknown iOS build channel.');
  return [
    'PRODUCT_BUNDLE_IDENTIFIER = ' + identity[0],
    'TOGLE_MOBILE_UPDATE_CHANNEL = ' + channel,
    'TOGLE_APP_NAME = ' + identity[1], '',
  ].join('\n');
}

export async function iosUpdatePlist(channel, enabled) {
  if (channel === 'dev' && !enabled) {
    return `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>EXUpdatesEnabled</key>
  <false/>
</dict>
</plist>
`;
  }
  if (!Object.hasOwn(config.ios, channel)) throw new Error('Choose beta or production for TOGLE_MOBILE_UPDATE_CHANNEL.');
  const runtime = config.ios[channel];
  const url = new URL(`updates/${runtime}`, config.origin).href;
  const certificate = (await readFile(new URL('../updates/certificate.pem', import.meta.url), 'utf8')).trim();

  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>EXUpdatesEnabled</key>
  <${enabled ? 'true' : 'false'}/>
  <key>EXUpdatesURL</key>
  <string>${xmlText(url)}</string>
  <key>EXUpdatesRuntimeVersion</key>
  <string>${xmlText(runtime)}</string>
  <key>EXUpdatesCheckOnLaunch</key>
  <string>ALWAYS</string>
  <key>EXUpdatesLaunchWaitMs</key>
  <integer>0</integer>
  <key>EXUpdatesCodeSigningCertificate</key>
  <string>${xmlText(certificate)}</string>
  <key>EXUpdatesCodeSigningMetadata</key>
  <dict>
    <key>keyid</key>
    <string>root</string>
    <key>alg</key>
    <string>rsa-v1_5-sha256</string>
  </dict>
</dict>
</plist>
`;
}
