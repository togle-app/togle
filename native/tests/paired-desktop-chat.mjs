import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { randomUUID } from 'node:crypto'
import { createServer } from 'node:http'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

const question = 'Which fixture should I use?'
const choice = 'Second fixture'
const text = 'Open the paired desktop fixture'

export async function withPairedComputer({ root, env, executable, endpoint, address, owner, until, ipc, email, mailboxRows, codeFromMail }, check) {
  const isolated = path.join(root, 'paired-computer')
  await mkdir(isolated)
  let peer, child, finished
  const start = async () => {
    child = spawn(executable, [endpoint, 'serve'], {
      env: { ...env, TOGLE_NATIVE_DEV_DATA: isolated }, windowsHide: true,
      stdio: ['ignore', 'ignore', 'ignore'],
    })
    finished = new Promise(resolve => {
      child.once('exit', resolve)
      child.once('error', () => resolve(-1))
    })
    peer = await until(() => ipc(address).catch(() => undefined), 'the second Native computer')
    return peer
  }
  const stop = async () => {
    await until(async () => (await peer.call('shutdown')).result === 'ok', 'the paired desktop test host stops')
    assert.equal(await finished, 0)
    peer.close()
  }
  try {
    await start()
    const seen = new Set((await mailboxRows()).map(row => row.ID))
    await delay(1200)
    assert.equal((await peer.call('send_device_code', { email })).result, 'device_setup')
    const code = await codeFromMail(seen)
    await until(async () => (await peer.call('device_setup')).data?.busy === false, 'the second computer sends its code')
    assert.equal((await peer.call('verify_device_code', { email, code })).result, 'device_setup')
    await until(async () => (await peer.call('device_setup')).data?.email === email, 'the second computer signs in')
    const state = async () => (await owner().call('device_setup')).data
    const manage = (operation, fields = {}) => owner().call('manage_devices', { request: { operation, ...fields } })
    assert.equal((await manage('invite')).result, 'device_setup')
    const invitation = await until(async () => (await state()).manager?.invite?.code, 'the Native computer invitation')
    assert.equal((await peer.call('join_device_group', { invitation, name: 'Paired desktop fixture' })).result, 'device_setup')
    const review = await until(async () => {
      const invite = (await state()).manager?.invite
      return invite?.stage === 'review' && invite
    }, 'the Native owner sees the second computer')
    assert.equal(review.name, 'Paired desktop fixture')
    assert.equal((await manage('approve', { device: review.device })).result, 'device_setup')
    const hostId = await until(async () => {
      const reply = await peer.call('device_setup')
      if (reply.data?.paired && !reply.data.busy) return reply.data.hosts.find(host => host.name === 'Native fixture manager')?.device
    }, 'the reviewed computer stores its membership')
    await until(async () => !(await state()).manager?.invite, 'the second computer acknowledges pairing')
    await check({ peer, peerId: review.device, hostId, secondConnection: () => ipc(address), restart: async () => {
      await stop()
      return start()
    } })
    assert.equal((await manage('remove', { device: review.device })).result, 'device_setup')
    await until(async () => !(await state()).hosts.some(host => host.device === review.device), 'the fixture computer is removed')
    await stop()
  } finally {
    peer?.close()
    if (child?.exitCode === null) child.kill()
    await finished
  }
}

export async function pairedDesktopChat({ root, share, client: firstClient, connectComputer, restartReceiver, until }) {
  let client = firstClient
  const calls = []
  const model = createServer(async (request, response) => {
    if (!request.url?.startsWith('/v1/responses')) {
      response.writeHead(404).end()
      return
    }
    try {
      const chunks = []
      for await (const chunk of request) chunks.push(chunk)
      calls.push(JSON.parse(Buffer.concat(chunks).toString()).input)
      const id = `resp_desktop_fixture_${calls.length}`
      const item = calls.length === 1 ? {
        id: 'fc_desktop_fixture', type: 'function_call', name: 'request_user_input',
        call_id: 'call_desktop_fixture', arguments: JSON.stringify({ questions: [{
          id: 'fixture', header: 'Fixture', question, options: [
            { label: 'First fixture', description: 'Use fixture one' },
            { label: choice, description: 'Use fixture two' },
          ],
        }] }),
      } : {
        id: 'msg_desktop_fixture', type: 'message', role: 'assistant', status: 'completed',
        content: [{ type: 'output_text', text: 'The paired response arrived.', annotations: [] }],
      }
      const events = [
        { type: 'response.created', response: { id, object: 'response', status: 'in_progress', output: [] } },
        { type: 'response.output_item.added', output_index: 0, item: item.type === 'function_call'
          ? { ...item, arguments: '' } : { ...item, content: [], status: 'in_progress' } },
        { type: 'response.output_item.done', output_index: 0, item },
        { type: 'response.completed', response: { id, object: 'response', status: 'completed', output: [item] } },
      ]
      response.writeHead(200, { 'Content-Type': 'text/event-stream' })
      response.end(events.map((event, sequence_number) =>
        `data: ${JSON.stringify({ ...event, sequence_number })}\n\n`).join(''))
    } catch {
      response.writeHead(400).end()
    }
  })
  await new Promise((resolve, reject) => model.once('error', reject).listen(0, '127.0.0.1', resolve))
  try {
    await connectComputer(async ({ peer: firstPeer, peerId, hostId, secondConnection, restart }) => {
      let peer = firstPeer
      const profile = await client.call('save_profile', { provider: 'codex', name: 'Desktop fixture' })
      assert.equal(profile.result, 'profile')
      const home = path.join(root, 'codex', profile.data.id)
      await mkdir(home, { recursive: true })
      await writeFile(path.join(home, 'config.toml'), [
        'model = "gpt-5.1-codex"', 'model_provider = "desktop_fixture"',
        'approval_policy = "on-request"', 'sandbox_mode = "read-only"',
        '[features]', 'default_mode_request_user_input = true',
        '[model_providers.desktop_fixture]', 'name = "Desktop fixture"', 'wire_api = "responses"',
        `base_url = "http://127.0.0.1:${model.address().port}/v1"`,
        'supports_websockets = false', 'request_max_retries = 0', 'stream_max_retries = 0', '',
      ].join('\n'))
      const opened = await client.call('launch_profile', { provider: 'codex', id: profile.data.id, folder: share })
      assert.equal(opened.result, 'started', JSON.stringify(opened))
      const session = opened.data.id
      const task = String(session)
      const localChat = async () => (await client.call('codex_chat', { session })).data
      const grant = async enabled => {
        const result = await client.call('set_device_chat', { device: peerId, enabled })
        assert.equal(result.result, 'device_setup')
        assert.equal(result.data.hosts.find(host => host.device === peerId).chat_access, enabled)
      }
      const result = ticket => until(async () => {
        const reply = await peer.call('device_read', { ticket })
        if (reply.result !== 'device_read_pending') return reply
      }, 'the paired desktop request completes')
      const readChat = async (target = task) => {
        const started = await peer.call('start_device_read', { device: hostId, task: target, rich_chat: true })
        assert.equal(started.result, 'device_read_ticket')
        const reply = await result(started.data)
        return reply.result === 'paired_chat' ? reply.data : undefined
      }
      const act = async (request, target = task) => {
        const started = await peer.call('start_device_chat_action', { device: hostId, task: target, request })
        assert.equal(started.result, 'device_chat_ticket', JSON.stringify(started))
        const wrongClient = await secondConnection()
        try {
          assert.equal((await wrongClient.call('device_read', { ticket: started.data.ticket })).result, 'error')
        } finally {
          wrongClient.close()
        }
        return { reply: await result(started.data.ticket), id: started.data.message_id }
      }
      const send = { kind: 'send', text }
      const edit = (draft, operation, target = task, connection = peer) => connection.call('edit_paired_chat_draft', {
        device: hostId, task: target, runner: draft.runner, conversation: draft.conversation,
        scope: draft.scope, version: draft.version, edit: operation,
      })
      await until(async () => (await localChat()).ready, 'the local Codex fixture is ready')
      const readOnly = await until(readChat, 'the paired desktop opens the same conversation')
      assert.equal(readOnly.can_send, false)
      assert.deepEqual(readOnly.pending, [])
      assert.equal((await act(send)).reply.result, 'error')
      assert.equal(calls.length, 0)

      const initial = readOnly.draft
      assert(initial)
      const saved = await edit(initial, { kind: 'save', text: 'Unsent after restart' })
      assert.equal(saved.result, 'paired_chat_draft', JSON.stringify(saved))
      const anotherWindow = await secondConnection()
      try {
        assert.equal((await edit(initial, { kind: 'save', text: 'Stale window' }, task, anotherWindow)).result, 'error')
        assert.equal((await edit(saved.data, { kind: 'save', text: 'Other conversation' }, 'unrelated', anotherWindow)).result, 'error')
      } finally {
        anotherWindow.close()
      }
      peer = await restart()
      const reopened = await until(readChat, 'the saved draft after restarting the sender host')
      assert.deepEqual(reopened.draft, saved.data)
      const uncertain = await edit(reopened.draft, { kind: 'send' })
      assert.equal(uncertain.result, 'paired_chat_draft_ticket', JSON.stringify(uncertain))
      assert.equal(uncertain.data.draft.pending.text, 'Unsent after restart')
      assert.match(uncertain.data.draft.pending.id, /^[0-9a-f]{24}$/)
      // Do not read the action acknowledgement before restarting. The sender
      // must remember what was attempted even if the original window vanished.
      peer = await restart()
      assert.deepEqual((await until(readChat, 'the unresolved reply after restarting')).draft, uncertain.data.draft)

      await grant(true)
      assert.equal((await client.call('set_device_yolo', { device: peerId, enabled: true })).result, 'error')
      assert.equal((await client.call('device_setup')).data.hosts.find(host => host.device === peerId).terminal_access, false)
      const granted = await until(async () => {
        const view = await readChat()
        return view?.can_send && view
      }, 'the grant is visible to the paired desktop')
      assert.equal((await edit(granted.draft, { kind: 'send' })).result, 'error')
      assert.equal(calls.length, 0)
      const cleared = await edit(granted.draft, { kind: 'clear', id: granted.draft.pending.id })
      assert.equal(cleared.result, 'paired_chat_draft')
      const outgoing = await edit(cleared.data, { kind: 'save', text })
      assert.equal(outgoing.result, 'paired_chat_draft')
      const sent = await edit(outgoing.data, { kind: 'send' })
      assert.equal(sent.result, 'paired_chat_draft_ticket')
      assert.equal((await result(sent.data.ticket)).result, 'ok')
      const sentId = sent.data.draft.pending.id
      const pending = await until(async () => {
        const chat = await readChat()
        return chat?.pending.find(request => request.question === question)
      }, 'the paired desktop sees the actual Codex question')
      assert.deepEqual(pending.choices, ['First fixture', choice])

      await grant(false)
      const response = { kind: 'choice', request: pending.id, index: 1 }
      assert.equal((await act(response)).reply.result, 'error')
      const revoked = await until(readChat, 'the paired desktop refreshes after revocation')
      assert.deepEqual(revoked.pending, [])
      assert.deepEqual(revoked.receipts, [])
      assert.equal(revoked.can_send, false)
      assert.equal(calls.length, 1)

      await grant(true)
      assert.equal((await act(response)).reply.result, 'ok')
      await until(() => calls.length > 1 && calls.at(-1).some(item => item.type === 'function_call_output'
        && JSON.stringify(item.output).includes(choice)), 'Codex receives the exact answer')
      const delivered = await until(async () => {
        const chat = await readChat()
        const receipt = chat?.receipts.find(receipt => receipt.id === sentId && receipt.state === 'delivered')
        return receipt && chat.draft.pending === null && chat.messages.some(message => message.user && message.text === text && message.cursor === receipt.cursor)
      }, 'matching delivered receipt in paired Chat')
      assert(delivered)
      assert.equal((await act(response)).reply.result, 'error')
      await until(async () => !(await localChat()).working, 'the paired fixture conversation finishes')
      await checkTerminal({ peer, peerId, hostId, client, share, session, task, readChat, result, until, secondConnection })
      const original = await until(readChat, 'the original Codex conversation identity')
      const threadDraft = await edit(original.draft, { kind: 'save', text: 'For the original provider thread' })
      assert.equal(threadDraft.result, 'paired_chat_draft')
      const checkpoint = path.join(root, 'codex-sessions', `${session}.json`)
      const stored = await readFile(checkpoint, 'utf8')
      const savedThread = JSON.parse(stored)
      assert.match(savedThread.thread, /^[0-9a-f-]{36}$/i)
      const replacementThread = { ...savedThread, thread: randomUUID() }
      try {
        client = await restartReceiver(() => writeFile(checkpoint, JSON.stringify(replacementThread)))
        const replacement = await until(readChat, 'the same session ID points to a different provider thread')
        assert(replacement.draft)
        assert.notEqual(replacement.draft.conversation, threadDraft.data.conversation)
        assert.notEqual(replacement.draft.conversation, replacementThread.thread)
        assert.equal(replacement.draft.text, '')
      } finally {
        client = await restartReceiver(() => writeFile(checkpoint, stored))
      }
      const restored = await until(readChat, 'the original provider thread is restored')
      assert.deepEqual(restored.draft, threadDraft.data)

      const acp = await client.call('start_acp', {
        program: process.execPath, args: [path.resolve('native/tests/acp-fixture.cjs')], folder: share,
      })
      assert.equal(acp.result, 'started', JSON.stringify(acp))
      const acpId = acp.data.id
      const target = String(acpId)
      const localAcp = async () => (await client.call('codex_chat', { session: acpId })).data
      await until(async () => (await localAcp()).ready, 'the local ACP fixture is ready')
      for (const allow of [true, false]) {
        assert.equal((await client.call('codex_send', { session: acpId, text: 'Check command approval' })).result, 'queued')
        const command = await until(async () => (await readChat(target))?.pending.find(request => request.kind === 'command'),
          'the paired desktop sees the scoped ACP command')
        assert.equal(command.command, 'echo ACP fixture')
        assert.equal(path.resolve(command.folder), path.resolve(share))
        const decision = { kind: 'decide', request: command.id, approval: command.approval, allow }
        assert.equal((await act({ ...decision, approval: 'A'.repeat(43) }, target)).reply.result, 'error')
        assert.equal((await act(decision, target)).reply.result, 'ok')
        assert.equal((await act(decision, target)).reply.result, 'error')
        await until(async () => {
          const chat = await localAcp()
          return !chat.working && chat.messages.some(message => message.text.includes(allow ? 'Approved once.' : 'Denied.'))
        }, 'the exact ACP command decision reaches the agent')
      }
      assert.equal((await client.call('stop_acp', { session: acpId })).result, 'ok')
      console.log('Paired desktop Chat preserved drafts and unresolved replies through two host restarts, rejected stale writes, matched a delivered receipt, and preserved scoped Codex and ACP decisions.')
    })
  } finally {
    model.close()
  }
}

async function checkTerminal({ peer, peerId, hostId, client, share, session, task, readChat, result, until, secondConnection }) {
  const call = async (action, fields) => {
    const started = await peer.call(action, fields)
    return started.result === 'device_read_ticket' ? result(started.data) : started
  }
  const open = pane => call('open_paired_terminal', { device: hostId, task, pane })
  const terminal = (handle, request) => call('paired_terminal', { handle, request })
  const grant = async enabled => {
    const device = (await client.call('set_device_terminal', { device: peerId, enabled })).data.hosts
      .find(host => host.device === peerId)
    assert.equal(device.terminal_access, enabled)
  }
  assert.equal((await open()).result, 'error', 'Chat alone does not open a terminal')
  await grant(true)
  const catalog = await call('start_device_read', { device: hostId, include_setup: true })
  assert(catalog.data.sessions.some(row => row.key === task && row.terminal))
  const primary = await open()
  assert.equal(primary.result, 'paired_terminal', JSON.stringify(primary))
  const main = primary.data.handle
  const again = await open()
  assert.equal(again.result, 'error', 'a second lease cannot take over the same pane')

  const first = await client.call('open_shell', { parent: session })
  const second = await client.call('open_shell', { parent: session })
  assert.equal(first.result, 'started', JSON.stringify(first))
  assert.equal(second.result, 'started', JSON.stringify(second))
  const panes = (await terminal(main, { kind: 'read' })).data.panes
  assert.equal(panes.length, 2)
  const splitOne = await open(panes[0].id)
  const splitTwo = await open(panes[1].id)
  assert.equal(splitOne.result, 'paired_terminal', JSON.stringify(splitOne))
  assert.equal(splitTwo.result, 'paired_terminal', JSON.stringify(splitTwo))
  const one = splitOne.data.handle
  const two = splitTwo.data.handle
  const other = await secondConnection()
  try {
    assert.equal((await other.call('paired_terminal', { handle: one, request: { kind: 'input', text: 'echo WRONG\r' } })).result, 'error')
  } finally {
    other.close()
  }

  // Read Chat while all three terminal leases remain usable.
  assert((await readChat()).can_send)
  assert.equal((await terminal(main, { kind: 'read' })).data.handle, main)
  assert.equal((await terminal(one, { kind: 'input', text: 'echo TOGLE_PAIRED_DESKTOP > desktop-first.txt\r' })).result, 'paired_terminal')
  const marker = await until(() => readFile(path.join(share, 'desktop-first.txt'), 'utf8').catch(() => undefined), 'the first remote split writes in the agent folder')
  assert.match(marker.replaceAll('\0', ''), /TOGLE_PAIRED_DESKTOP/)
  const exited = await terminal(one, { kind: 'input', text: 'exit\r' })
  assert(exited.result === 'paired_terminal' || (exited.result === 'error' && /terminal closed/i.test(exited.data)), JSON.stringify(exited))
  await until(async () => (await terminal(main, { kind: 'read' })).data?.panes.length === 1, 'the closed split disappears while the primary remains')

  assert.equal((await terminal(two, { kind: 'input', text: 'echo TOGLE_REVOKED > desktop-revoked.txt' })).result, 'paired_terminal')
  await grant(false)
  assert.equal((await terminal(two, { kind: 'input', text: '\r' })).result, 'error')
  assert.equal((await terminal(main, { kind: 'read' })).result, 'error')
  await assert.rejects(readFile(path.join(share, 'desktop-revoked.txt')), { code: 'ENOENT' })
  assert((await readChat()).can_send, 'withdrawing Terminal leaves the Chat grant active')
  for (const row of [second, { data: { id: session } }]) {
    const target = row.data.id
    assert.equal((await client.call('acquire', { session: target })).result, 'acquired')
    assert.equal((await client.call('stop', { session: target })).result, 'ok')
  }
  console.log('Paired desktop Terminal kept independent primary and split leases across Chat, rejected a second writer, and stopped input when Terminal access was revoked.')
}
