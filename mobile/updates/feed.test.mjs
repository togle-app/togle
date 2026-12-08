import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { generate, verify } from '../../scripts/release-key.mjs';
import { prepareAndroidUpdate } from '../scripts/prepare-update.mjs';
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
    updateRequest(beta, { accept: 'application/json' }),
  ];
  const unsigned = updateRequest();
  unsigned.headers.delete('expo-expect-signature');
  for (const request of [...requests, unsigned]) assert.equal((await worker.fetch(request)).status, 406);
  assert.equal((await worker.fetch(updateRequest('android-beta-99999999'))).status, 404);
  assert.equal(origin.mock.callCount(), 0);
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

test('the update signature binds the runtime, launch bundle and content hashes', async t => {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'togle-update-test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await mkdir(path.join(dir, 'assets'));
  await writeFile(path.join(dir, 'bundle.hbc'), 'fixture Android bundle');
  await writeFile(path.join(dir, 'assets', 'icon'), 'fixture image');
  await writeFile(path.join(dir, 'metadata.json'), JSON.stringify({ fileMetadata: { android: {
    bundle: 'bundle.hbc', assets: [{ path: 'assets\\icon', ext: 'png' }],
  } } }));

  const { key, pub } = generate();
  const output = path.join(dir, 'published');
  const file = await prepareAndroidUpdate('beta', dir, output, key);
  const envelope = await readFile(file, 'utf8');
  const [headers, signed] = envelope.split('\r\n\r\n', 2);
  const signatureHeader = headers.match(/Expo-Signature: sig="([A-Za-z0-9+/=]+)", keyid="root", alg="rsa-v1_5-sha256"/);
  assert.ok(signatureHeader);
  const signature = Buffer.from(signatureHeader[1], 'base64');
  const body = signed.split(`\r\n--${boundary}--`, 1)[0];
  const manifest = JSON.parse(body);
  assert.equal(manifest.runtimeVersion, beta);
  assert.equal(manifest.assets[0].key, 'icon');
  for (const asset of [manifest.launchAsset, ...manifest.assets]) {
    const contents = await readFile(path.join(output, path.basename(new URL(asset.url).pathname)));
    assert.equal(asset.hash, createHash('sha256').update(contents).digest('base64url'));
  }
  assert.equal(verify(pub, Buffer.from(body), signature), true);
  assert.equal(verify(pub, Buffer.from(body.replace(beta, config.android.production)), signature), false);
});
