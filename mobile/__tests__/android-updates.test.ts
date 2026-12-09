import { AndroidUpdates, type AndroidUpdateBridge } from '../src/android-updates';

test('an automatic Android update resumes on the next due foreground check', async () => {
  let now = 0;
  const clock = jest.spyOn(Date, 'now').mockImplementation(() => now);
  try {
    const { updates, bridge, read } = updater();
    bridge.autoDownload.mockResolvedValue(true);
    bridge.download.mockRejectedValueOnce(Object.assign(new Error('Connection lost.'), { code: 'update-interrupted' }));
    await updates.start();
    expect(updates.status()).toMatchObject({ phase: 'available', automatic: true });
    now += 59_999;
    await updates.checkIfDue();
    expect(bridge.download).toHaveBeenCalledTimes(1);

    now++;
    await updates.checkIfDue();
    expect(bridge.download).toHaveBeenCalledTimes(2);
    expect(read).toHaveBeenCalledTimes(1);
    expect(updates.status()).toMatchObject({ phase: 'ready', tag: newest });
  } finally { clock.mockRestore(); }
});

const current = '0.1.0-beta.22';
const newest = 'v0.1.0-beta.24';
const apk = (tag: string) => `Togle-Android-${tag.slice(1)}.apk`;
const release = (tag: string, hasApk = true, draft = false) => ({
  tag_name: tag, prerelease: tag.includes('-beta.'), draft,
  assets: ['togle-update.json', 'togle-update.json.sig', ...(hasApk ? [apk(tag)] : [])]
    .map(name => ({ name })),
});

function updater() {
  const read = jest.fn(async () => ({
    ok: true,
    json: async () => [
      release('v0.1.0-beta.23'), release('v0.2.0'), release('v0.1.0-beta.25', false),
      release(newest), release('v0.1.0-beta.26', true, true), release(`v${current}`),
    ],
  } as Response));
  const bridge = {
    supported: true,
    current,
    autoDownload: jest.fn<Promise<boolean>, []>().mockResolvedValue(false),
    setAutoDownload: jest.fn<Promise<void>, [boolean]>().mockResolvedValue(undefined),
    verifyRelease: jest.fn<ReturnType<AndroidUpdateBridge['verifyRelease']>, [string, string]>().mockResolvedValue('available'),
    download: jest.fn<Promise<void>, [string]>().mockResolvedValue(undefined),
    install: jest.fn<ReturnType<AndroidUpdateBridge['install']>, [string]>().mockResolvedValue('prompt'),
  };
  const changed = jest.fn();
  const updates = new AndroidUpdates(bridge, 'test release key', changed, read);
  return { updates, bridge, changed, read };
}

test('a manual Android beta download reports progress and installs only on request', async () => {
  const { updates, bridge, read } = updater();
  let finish: () => void = () => {};
  bridge.download.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
  await updates.start();
  expect(bridge.verifyRelease).toHaveBeenCalledWith(newest, 'test release key');
  expect(updates.status()).toMatchObject({ phase: 'available', tag: newest, automatic: false });
  expect(bridge.download).not.toHaveBeenCalled();
  await updates.checkIfDue();
  expect(read).toHaveBeenCalledTimes(1);
  expect(read).toHaveBeenCalledWith('https://togle.app/beta/release.json', expect.objectContaining({ signal: expect.anything() }));

  const downloading = updates.download();
  expect(updates.check()).toBe(downloading);
  expect(updates.download()).toBe(downloading);
  updates.progress('v0.1.0-beta.23', 128, 256);
  expect(updates.status().progress).toBeUndefined();
  updates.progress(newest, 128, 256);
  expect(updates.status()).toMatchObject({ phase: 'downloading', progress: { received: 128, total: 256 } });
  expect(updates.install()).toBe(downloading);
  finish();
  await downloading;
  expect(updates.status()).toMatchObject({ phase: 'ready', tag: newest });
  expect(bridge.download).toHaveBeenCalledTimes(1);
  expect(bridge.install).not.toHaveBeenCalled();

  bridge.install.mockResolvedValueOnce('permission');
  await updates.install();
  expect(updates.status().message).toMatch(/Allow installs from Togle/);
  await updates.install();
  expect(bridge.install).toHaveBeenCalledWith(newest);
  expect(updates.status().message).toBeUndefined();
});

test('automatic download waits for a verified manifest and can retry after failure', async () => {
  const { updates, bridge } = updater();
  bridge.autoDownload.mockResolvedValue(true);
  bridge.verifyRelease.mockRejectedValueOnce(new Error('Release signature is invalid.'));
  await updates.start();
  expect(updates.status()).toMatchObject({ automatic: true, phase: 'failed' });
  expect(bridge.download).not.toHaveBeenCalled();
  bridge.download.mockRejectedValueOnce(new Error('Connection interrupted.'));
  await updates.check();
  expect(updates.status()).toMatchObject({ tag: newest, phase: 'available', message: 'Connection interrupted.' });
  await updates.download();
  expect(updates.status()).toMatchObject({ phase: 'ready' });
  expect(bridge.install).not.toHaveBeenCalled();
});
