import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { generate, verify } from '../../scripts/release-key.mjs';
import { iosChannelSettings, iosUpdatePlist } from '../scripts/ios-update-plist.mjs';
import { prepareUpdate } from '../scripts/prepare-update.mjs';
import config from './config.json' with { type: 'json' };
import { boundary, contentType } from './protocol.mjs';
import worker from './worker.mjs';

const beta = config.android.beta;

function updateRequest(runtime = beta, headers = {}) {
  return new Request(`${config.origin}/updates/${runtime}`, { headers: {
    accept: 'application/expo+json;q=0.9, multipart/mixed',
    'expo-protocol-version': '1',
    'expo-platform': 'android',
    'expo-runtime-version': runtime,
    'expo-expect-signature': 'sig, keyid="root", alg="rsa-v1_5-sha256"',
    ...headers,
  } });
}

test('an empty release returns the Expo no-update response', async t => {
  const origin = t.mock.method(globalThis, 'fetch', async url => {
    assert.equal(url.href, `${config.assets}${beta}.multipart`);
    return new Response(null, { status: 404 });
  });
  const response = await worker.fetch(updateRequest());
  assert.equal(response.status, 204);
  assert.equal(response.headers.get('expo-protocol-version'), '1');
  assert.equal(await response.text(), '');
  assert.equal(origin.mock.callCount(), 1);
});

test('the feed requires matching runtimes and a signature request', async t => {
  const origin = t.mock.method(globalThis, 'fetch', async () => assert.fail('Unexpected origin request'));
  const requests = [
    updateRequest(config.android.production, { 'expo-runtime-version': beta }),
    updateRequest(beta, { 'expo-platform': 'ios' }),
    updateRequest(config.ios.beta),
    updateRequest(beta, { accept: 'application/json' }),
  ];
  const unsigned = updateRequest();
  unsigned.headers.delete('expo-expect-signature');
  for (const request of [...requests, unsigned]) assert.equal((await worker.fetch(request)).status, 406);
  assert.equal((await worker.fetch(updateRequest('android-beta-99999999'))).status, 404);
  assert.equal(origin.mock.callCount(), 0);
});

test('the iOS beta reads its own signed manifest', async t => {
  const signedManifest = 'iOS manifest bytes';
  const origin = t.mock.method(globalThis, 'fetch', async url => {
    assert.equal(url.href, `${config.assets}${config.ios.beta}.multipart`);
    return new Response(signedManifest);
  });
  const response = await worker.fetch(updateRequest(config.ios.beta, { 'expo-platform': 'ios' }));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), contentType);
  assert.equal(await response.text(), signedManifest);
  assert.equal(origin.mock.callCount(), 1);
});

test('phones without the native terminal still get only their own update bundles', async t => {
  const origin = t.mock.method(globalThis, 'fetch', async url => new Response(url.href));
  for (const platform of ['android', 'ios']) {
    for (const channel of ['beta', 'production']) {
      const current = config[platform][channel];
      for (const version of [1, 2]) {
        const previous = `${platform}-${channel}-${version}`;
        const headers = { 'expo-platform': platform };
        const response = await worker.fetch(updateRequest(previous, headers));
        assert.equal(await response.text(), `${config.assets}${previous}.multipart`);
        const mismatch = updateRequest(current, { ...headers, 'expo-runtime-version': previous });
        assert.equal((await worker.fetch(mismatch)).status, 406);
      }
    }
  }
  assert.equal(origin.mock.callCount(), 8);
});

test('the Worker returns the signed manifest bytes and reports upstream errors', async t => {
  const body = 'unchanged manifest bytes';
  t.mock.method(globalThis, 'fetch', async () => new Response(body));
  const response = await worker.fetch(updateRequest());
  assert.equal(response.headers.get('content-type'), contentType);
  assert.equal(await response.text(), body);
  globalThis.fetch.mock.mockImplementation(async () => new Response(null, { status: 502 }));
  t.mock.method(console, 'error', () => {});
  assert.equal((await worker.fetch(updateRequest())).status, 503);
});

test('the iOS simulator artifact uses Dev identity and carries no release feed', async () => {
  assert.match(iosChannelSettings('dev'), /PRODUCT_BUNDLE_IDENTIFIER = app\.togle\.mobile\.dev\n/);
  assert.match(iosChannelSettings('dev'), /TOGLE_APP_NAME = Togle Dev/);
  assert.match(iosChannelSettings('beta'), /PRODUCT_BUNDLE_IDENTIFIER = app\.togle\.mobile\n/);
  assert.match(iosChannelSettings('production'), /PRODUCT_BUNDLE_IDENTIFIER = app\.togle\.mobile\.production\n/);
  const dev = await iosUpdatePlist('dev', false);
  assert.match(dev, /EXUpdatesEnabled<\/key>\s*<false\/>/);
  assert.doesNotMatch(dev, /EXUpdatesURL|EXUpdatesRuntimeVersion|EXUpdatesCodeSigningCertificate/);
  await assert.rejects(iosUpdatePlist('dev', true));
});

test('iOS build settings pin the release certificate and choose the matching feed', async () => {
  const certificate = (await readFile(new URL('./certificate.pem', import.meta.url), 'utf8')).trim();
  for (const channel of ['beta', 'production']) {
    const plist = await iosUpdatePlist(channel, true);
    const runtime = config.ios[channel];
    assert.ok(plist.includes(`<key>EXUpdatesRuntimeVersion</key>\n  <string>${runtime}</string>`));
    assert.ok(plist.includes(`<key>EXUpdatesURL</key>\n  <string>${config.origin}/updates/${runtime}</string>`));
    assert.ok(plist.includes(`<key>EXUpdatesCodeSigningCertificate</key>\n  <string>${certificate}</string>`));
    assert.match(plist, /<key>EXUpdatesEnabled<\/key>\s*<true\/>/);
  }
  assert.match(await iosUpdatePlist('beta', false), /<key>EXUpdatesEnabled<\/key>\s*<false\/>/);
  await assert.rejects(iosUpdatePlist('invalid', true), /Choose beta or production/);
});

test('the update signature binds the runtime, launch bundle and content hashes', async t => {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'togle-update-test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await mkdir(path.join(dir, 'assets'));
  await writeFile(path.join(dir, 'android.hbc'), 'fixture android bundle');
  await writeFile(path.join(dir, 'ios.hbc'), 'fixture ios bundle');
  await writeFile(path.join(dir, 'assets', 'icon'), 'fixture image');
  const assets = [{ path: 'assets\\icon', ext: 'png' }];
  await writeFile(path.join(dir, 'metadata.json'), JSON.stringify({ fileMetadata: {
    android: { bundle: 'android.hbc', assets },
    ios: { bundle: 'ios.hbc', assets },
  } }));

  const { key, pub } = generate();
  const output = path.join(dir, 'published');
  for (const platform of ['android', 'ios']) {
    const file = await prepareUpdate({ platform, channel: 'beta', exportDir: dir, output, signingKey: key });
    const envelope = await readFile(file, 'utf8');
    const [headers, signed] = envelope.split('\r\n\r\n', 2);
    const signatureHeader = headers.match(/Expo-Signature: sig="([A-Za-z0-9+/=]+)", keyid="root", alg="rsa-v1_5-sha256"/);
    assert.ok(signatureHeader);
    const signature = Buffer.from(signatureHeader[1], 'base64');
    const body = signed.split(`\r\n--${boundary}--`, 1)[0];
    const manifest = JSON.parse(body);
    assert.equal(manifest.runtimeVersion, config[platform].beta);
    assert.equal(manifest.assets[0].key, 'icon');
    assert.equal(manifest.launchAsset.hash, createHash('sha256').update(`fixture ${platform} bundle`).digest('base64url'));
    for (const asset of [manifest.launchAsset, ...manifest.assets]) {
      const contents = await readFile(path.join(output, path.basename(new URL(asset.url).pathname)));
      assert.equal(asset.hash, createHash('sha256').update(contents).digest('base64url'));
    }
    assert.equal(verify(pub, Buffer.from(body), signature), true);
    assert.equal(verify(pub, Buffer.from(body.replace(config[platform].beta, config[platform].production)), signature), false);
  }
});
