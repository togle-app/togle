import assert from 'node:assert/strict'
import { test } from 'node:test'
import { readFile, writeFile, stat } from 'node:fs/promises'
import path from 'node:path'
import { workDir } from './helpers.mjs'
const root = workDir('geni-media')
const T = await import('./.build/togle.mjs')

test('a disconnected screen never silently falls back to another display', () => {
  assert.equal(T.exactSource([{ display_id: '1' }], '2', 1), undefined)
  assert.equal(T.exactSource([{ display_id: '' }], '2', 2), undefined)
  assert.equal(T.exactSource([{ display_id: '1' }, { display_id: '2' }], '2', 2).display_id, '2')
})

test('encrypted meeting clips survive restart and verify chunk order and integrity before playback', async () => {
  const store = new T.MeetingClips()
  const id = await store.begin('one', 'Weekly')
  await assert.rejects(store.begin('one', 'Another'), /already/)
  const first = Buffer.from('sample private recording 1')
  const last = Buffer.from('sample private recording 2')
  await Promise.all([store.append(id, first), store.append(id, last), store.finish(id)])
  const file = path.join(root, 'meeting-clips', id + '.bin')
  const raw = await readFile(file)
  assert.ok(!raw.includes(first))
  const reopened = new T.MeetingClips()
  assert.deepEqual(await reopened.audio(id), Buffer.concat([first, last]))
  assert.equal((await reopened.list('one'))[0].bytes, first.length + last.length)
  assert.ok(!('key' in (await reopened.list())[0]))
  raw[raw.length - 2] ^= 1
  await writeFile(file, raw)
  await assert.rejects(reopened.audio(id))
  await reopened.remove({ call: 'one' })
  await assert.rejects(stat(file), { code: 'ENOENT' })
  assert.deepEqual(await reopened.list(), [])
})

test('the final WebM chunk is written before the recording ends, even when the first blob is slow', async t => {
  let instance
  const before = globalThis.MediaRecorder
  t.after(() => { if (before) globalThis.MediaRecorder = before; else delete globalThis.MediaRecorder })
  globalThis.MediaRecorder = class {
    static isTypeSupported() { return true }
    constructor() { instance = this }
    start() { this.state = 'recording' }
    stop() {
      this.state = 'inactive'
      this.ondataavailable({ data: new Blob(['last']) })
      this.onstop()
    }
  }
  const events = []
  const api = { meetingMedia: async request => {
    events.push(request.op === 'append' ? Buffer.from(request.data).toString() : request.op)
    return { recording: 'test' }
  } }
  const session = { recordStream: () => null, releaseRecording: () => {} }
  const recorder = await T.recordClip('one', session, api, () => events.push('ended'))
  let deliver
  const first = new Promise(resolve => { deliver = resolve })
  instance.ondataavailable({ data: { size: 1, arrayBuffer: () => first } })
  const stopped = recorder.stop()
  deliver(Buffer.from('first'))
  await stopped
  assert.deepEqual(events, ['record', 'first', 'last', 'stop', 'ended'])
})
