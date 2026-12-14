import { test } from 'node:test'
import assert from 'node:assert/strict'
import { sharePhoneSummaries, shareTask } from './.build/togle.mjs'

const scope = { device: 'viewer', revision: 7, approve: true, yolo: false }
const prompt = { kind: 'command', id: 'request', folder: '/demo', raw: 'npm test', command: 'npm test', remoteApprovalId: 'current' }

function offers(request) {
  const task = { key: 'claude:1', agent: 'Claude Code', title: 'Review', folder: '/demo', state: 'waiting',
    screen: true, mine: true, pending: [request], line: '' }
  const desktop = shareTask(task, false, true, scope).pending[0]
  const phone = sharePhoneSummaries([task], false, true, scope)[0].pending[0]
  return { desktop, phone }
}

test('remote decisions require the entire readable command, folder or file list on both clients', () => {
  const visible = offers({ ...prompt, raw: 'npm test\nnpm run lint' })
  assert.match(visible.phone.approval, /^[\w-]{43}$/)
  assert.equal(visible.desktop.approval, visible.phone.approval)
  for (const changed of [
    { raw: 'npm\u200b test' }, { raw: 'npm \u202etest' }, { raw: '••••' },
    { raw: 'x'.repeat(8001) }, { raw: '' }, { folder: '/demo\n/other' },
    { kind: 'edit', files: ['one\ntwo'] }, { kind: 'edit', files: ['a', ''] },
  ]) {
    const { phone, desktop } = offers({ ...prompt, ...changed })
    assert.equal(desktop.approval, undefined)
    assert.equal(phone, undefined)
  }
})

test('a connector has the same identity and complete arguments on phone and desktop', () => {
  const connector = 'mcp__example__listReports'
  const raw = connector + '\n{"view":"weekly"}'
  const { phone, desktop } = offers({ ...prompt, command: connector, raw, connector })
  assert.equal(desktop.connector, connector)
  assert.equal(phone.connector, connector)
  assert.equal(phone.command, raw)
  assert.equal(desktop.approval, phone.approval)
  for (const changed of ['other\n{}', connector + '\n', connector + '\n{"view":']) {
    const invalid = offers({ ...prompt, connector, raw: changed })
    assert.equal(invalid.desktop.approval, undefined)
    assert.equal(invalid.phone, undefined)
  }
})
