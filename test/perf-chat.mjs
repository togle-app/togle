import assert from 'node:assert/strict'
import { performance } from 'node:perf_hooks'
import { decodePhoneReport, decodeSessionReport, fillRecentReport, phoneReport } from './.build/togle.mjs'
import { sharedSession } from './chat-fixture.mjs'

const entry = index => ({
  id: index + 1, at: 1700000000000 + index, kind: ['you', 'command', 'step', 'agent'][index % 4],
  text: 'A short message ' + index + ' with relevant details. '.repeat(8), step: 'search'
})
const bytes = ({ report }) => Buffer.byteLength(JSON.stringify(report))

async function measure(size) {
  const entries = Array.from({ length: size }, (_, index) => entry(index))
  const { task, source, query } = sharedSession('claude', entries)
  const read = (since = null) => phoneReport(source, [task], { ...query, since, cursorToken: true })
  const first = await read()
  assert.ok(first.cursor)
  const repeat = await read(first.cursor)
  assert.equal(repeat.report.activity.length, 0)
  for (let i = 0; i < 3; ++i) await read(first.cursor)
  const times = []
  for (let i = 0; i < 15; ++i) {
    const start = performance.now()
    await read(first.cursor)
    times.push(performance.now() - start)
  }
  times.sort((a, b) => a - b)

  // Keep decoding and assertions out of the timing. Both readers should recover
  // exactly the page they would get after a fresh read, including the newest row.
  entries.push(entry(size + 3))
  const delta = await read(first.cursor)
  assert.equal(delta.report.activity.length, 1)
  const fresh = await read()
  assert.equal(fresh.report.activity.at(-1).id, entries.at(-1).id)
  for (const decode of [
    (report, since) => decodePhoneReport(report, query, since),
    (report, since) => decodeSessionReport(report, task.key, since)
  ]) {
    const cached = decode(first.report, null)
    for (const [page, expected] of [[repeat, first], [delta, fresh]]) {
      const decoded = decode(page.report, first.cursor)
      assert.ok(cached && decoded)
      assert.deepEqual(fillRecentReport(decoded, cached).activity, expected.report.activity)
    }
  }
  return {
    entries: size, medianRefreshMs: Number(times[Math.floor(times.length / 2)].toFixed(3)),
    firstPageBytes: bytes(first), unchangedBytes: bytes(repeat), oneReplyBytes: bytes(delta)
  }
}

console.log('Host Chat report from memory, 15 timed refreshes. Sizes are UTF-8 JSON before encryption.')
const results = []
for (const size of [200, 10_000, 40_000]) results.push(await measure(size))
console.table(results)
