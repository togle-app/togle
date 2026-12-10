import assert from 'node:assert/strict'
import { promises as fs } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'

const { AttachmentInbox, fileDigest, readAttachmentPicture } = await import('./.build/togle.mjs')
const device = 'd'.repeat(22)
const id = 'a'.repeat(24)
const task = 'codex:fixture'

async function makeProfile(t) {
  const profile = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), 'togle-attachment-save-')))
  t.after(() => fs.rm(profile, { recursive: true, force: true }))
  return profile
}

test('ordinary attached PNGs can be previewed locally with file type validation', async t => {
  const profile = await makeProfile(t)
  const selected = path.join(profile, 'Screenshot of settings.png')
  const bytes = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64')
  await fs.writeFile(selected, bytes)
  assert.deepEqual(await readAttachmentPicture(selected, profile, { localReply: true }), { type: 'image/png', bytes })
  assert.equal(await readAttachmentPicture(selected, profile, { conversationFolder: profile }), null)
  await fs.writeFile(selected, 'not an image')
  assert.equal(await readAttachmentPicture(selected, profile, { localReply: true }), null)
})

test('a failed attachment batch leaves no partial files in the received folder', async t => {
  const profile = await makeProfile(t)
  const inbox = new AttachmentInbox()
  const now = Date.now()
  const buffers = [Buffer.from('first'), Buffer.from('second')]
  const offers = buffers.map((bytes, index) => ({ name: `file-${index + 1}.txt`, size: bytes.length, digest: fileDigest(bytes) }))
  inbox.begin(device, id, task, 0, offers, now)
  buffers.forEach((bytes, index) => inbox.chunk(device, id, task, 0, index, 0, bytes.toString('base64url'), now))
  const published = path.join(profile, 'received-attachments', device, id)
  const incoming = path.join(profile, 'received-attachments', '.incoming')
  const secondWrite = Promise.withResolvers(), release = Promise.withResolvers()
  const write = fs.writeFile
  const writing = t.mock.method(fs, 'writeFile', async (file, ...args) => {
    if (path.basename(file) === offers[1].name) {
      secondWrite.resolve()
      await release.promise
      throw new Error('Fixture write failed')
    }
    return write(file, ...args)
  })
  const stage = () => inbox.stage(profile, device, id, task, 0, offers, now)
  const failed = assert.rejects(stage(), /Fixture write failed/)
  try {
    await secondWrite.promise
    await assert.rejects(fs.stat(published), { code: 'ENOENT' })
    const [staged] = await fs.readdir(incoming)
    const old = new Date(now - 2 * 86_400_000)
    await fs.utimes(path.join(incoming, staged), old, old)
    await inbox.prune(profile, now)
    assert.deepEqual(await fs.readdir(incoming), [staged], 'maintenance leaves an active write in place')
  } finally {
    release.resolve()
    writing.mock.restore()
    await failed
  }
  assert.deepEqual(await fs.readdir(incoming), [])
  const save = async () => (await stage()).publish()
  const [saved, repeated] = await Promise.all([save(), save()])
  assert.notEqual(saved.firstSave, repeated.firstSave, 'simultaneous retries record one completed upload')
  assert.deepEqual(saved.paths, offers.map((offer, index) => path.join(published, String(index + 1), offer.name)))
  assert.deepEqual(repeated.paths, saved.paths)
  assert.deepEqual(await Promise.all(saved.paths.map(file => fs.readFile(file))), buffers)
  assert.deepEqual(await fs.readdir(incoming), [])
})

test('a completed upload can be discarded before its paths reach a session', async t => {
  const profile = await makeProfile(t)
  const inbox = new AttachmentInbox()
  const now = Date.now()
  const bytes = Buffer.from('completed upload')
  const offers = [{ name: 'file.txt', size: bytes.length, digest: fileDigest(bytes) }]
  const received = path.join(profile, 'received-attachments')
  const incoming = path.join(received, '.incoming')
  const published = path.join(received, device, id)
  inbox.begin(device, id, task, 0, offers, now)
  inbox.chunk(device, id, task, 0, 0, 0, bytes, now)
  const staged = await inbox.stage(profile, device, id, task, 0, offers, now)
  await assert.rejects(fs.stat(published), { code: 'ENOENT' })
  const [ready] = await fs.readdir(incoming)
  assert.deepEqual(await fs.readFile(path.join(incoming, ready, '1', 'file.txt')), bytes)
  await staged.discard()
  await assert.rejects(staged.publish(), /attachment transfer expired/)
  assert.deepEqual(await fs.readdir(incoming), [])
  await assert.rejects(fs.stat(published), { code: 'ENOENT' })

  const retry = await inbox.stage(profile, device, id, task, 0, offers, now)
  const { paths } = await retry.publish()
  await retry.discard()
  await inbox.prune(profile, now + 2 * 86_400_000)
  assert.deepEqual(await fs.readFile(paths[0]), bytes)
})

test('attachment cleanup only removes old Togle staging folders', async t => {
  const profile = await makeProfile(t)
  const received = path.join(profile, 'received-attachments')
  const incoming = path.join(received, '.incoming')
  const stale = path.join(incoming, 'upload-' + 'a'.repeat(24))
  const recent = path.join(incoming, 'upload-' + 'b'.repeat(24))
  const unrelated = path.join(incoming, 'other-files')
  const published = path.join(received, device, id)
  const outside = path.join(profile, 'workspace')
  const now = Date.now(), old = new Date(now - 2 * 86_400_000)
  for (const folder of [stale, recent, unrelated, published, outside]) {
    await fs.mkdir(folder, { recursive: true })
    await fs.writeFile(path.join(folder, 'file.txt'), 'fixture')
    if (folder !== recent) await fs.utimes(folder, old, old)
  }
  const link = path.join(incoming, 'upload-' + 'c'.repeat(24))
  await fs.symlink(outside, link, process.platform === 'win32' ? 'junction' : 'dir')
  await new AttachmentInbox().prune(profile, now)
  await assert.rejects(fs.stat(stale), { code: 'ENOENT' })
  assert.ok((await fs.lstat(link)).isSymbolicLink())
  for (const folder of [recent, unrelated, published, outside]) assert.equal(await fs.readFile(path.join(folder, 'file.txt'), 'utf8'), 'fixture')
})
