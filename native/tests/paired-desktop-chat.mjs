import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdir, readFile, realpath, writeFile } from 'node:fs/promises'
import { randomUUID } from 'node:crypto'
import path from 'node:path'
import { managingContinuation } from './paired-continuation.mjs'
import { checkGroupControls } from './paired-groups.mjs'
import { setTimeout as delay } from 'node:timers/promises'

const text = 'Open the paired desktop fixture'
const quote = 'One visible line'
const words = `Replying to “${quote}”: ${text}`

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

export async function pairedDesktopChat({ root, share, client: firstClient, connectComputer, restartReceiver, until, launchTerminalFixture, terminalInput, stopFixture }) {
  let client = firstClient
  await connectComputer(async ({ peer: firstPeer, peerId, hostId, secondConnection, restart }) => {
    let peer = firstPeer
    const {session, log, saveTurn} = await launchTerminalFixture(client, share, 'Paired desktop')
    const entered = async () => (await readFile(log, 'utf8')).trimEnd().split(/\r?\n/).slice(3)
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
    await until(async () => (await localChat()).ready, 'the local CLI is ready')
    const usage = async () => {
      const started = await peer.call('start_paired_agent_usage', {device: hostId})
      assert.equal(started.result, 'device_read_ticket', JSON.stringify(started))
      const reply = await result(started.data)
      assert.equal(reply.result, 'paired_agent_usage', JSON.stringify(reply))
      assert.equal(reply.data.device, hostId)
      return reply.data.report
    }
    const usagePermission = async () => {
      const started = await peer.call('start_device_read', {device:hostId,include_setup:true})
      assert.equal(started.result, 'device_read_ticket', JSON.stringify(started))
      const report = await result(started.data)
      assert.equal(report.result,'paired_sessions',JSON.stringify(report))
      assert(!JSON.stringify(report.data).includes('weekly_tokens'))
      return report.data.can_usage
    }
    const allowUsage = async enabled => {
      const changed = await client.call('set_device_workspace', {device: peerId, view:'agent_usage', enabled})
      assert.equal(changed.result, 'device_setup', JSON.stringify(changed))
      const host = changed.data.hosts.find(host => host.device === peerId)
      assert.equal(host.agent_usage, enabled)
      assert.equal(await usagePermission(),enabled)
      assert.equal(host.chat_access, false)
      assert.equal(host.terminal_access, false)
    }
    assert.equal(await usage(), null)
    const thread = randomUUID()
    const directory = path.join(path.dirname(log), 'projects', 'usage-test')
    await mkdir(directory, {recursive:true})
    const record = JSON.stringify({type:'assistant', sessionId:thread,
      timestamp:new Date(Date.now()-2000).toISOString(),
      message:{id:'msg_fixture',model:'test',content:'Private CLI transcript',
        usage:{input_tokens:1700, output_tokens:299, cache_read_input_tokens:1}}})
    await writeFile(path.join(directory, thread+'.jsonl'), [record,record,''].join('\n'))
    await allowUsage(true)
    const shared = await until(async () => {
      const report = await usage()
      return report && !report.pending && report
    }, 'the paired desktop receives usage totals')
    const profile = shared.profiles.find(row => row.provider === 'claude' && row.name === 'Paired desktop')
    assert.equal(profile?.weekly_tokens, 2000, JSON.stringify(shared))
    assert(!JSON.stringify(shared).includes(thread))
    assert(!JSON.stringify(shared).includes('Private CLI transcript'))
    assert(!JSON.stringify(shared).includes('usage-test'))
    await allowUsage(false)
    assert.equal(await usage(), null)
    console.log('The paired desktop read only deduplicated profile totals after an explicit grant. Revocation removed the report.')
    const readOnly = await until(readChat, 'the paired desktop opens the same conversation')
    assert.equal(readOnly.can_send, false)
    assert.deepEqual(readOnly.pending, [])
    assert.equal((await act(send)).reply.result, 'error')
    assert.deepEqual(await entered(), [])

    const initial = readOnly.draft
    assert(initial)
    const quoteOnly = await edit(initial, { kind: 'save', text: '', quote })
    assert.equal(quoteOnly.result, 'paired_chat_draft')
    assert.equal(quoteOnly.data.quote, quote)
    assert.equal((await edit(quoteOnly.data, { kind: 'send' })).result, 'error')
    const saved = await edit(quoteOnly.data, { kind: 'save', text: 'Unsent after restart', quote })
    assert.equal(saved.result, 'paired_chat_draft', JSON.stringify(saved))
    const anotherWindow = await secondConnection()
    try {
      assert.equal((await edit(initial, { kind: 'save', text: 'Stale window' }, task, anotherWindow)).result, 'error')
      assert.equal((await edit(quoteOnly.data, { kind: 'save', text: 'Unsent after restart', quote: 'changed' }, task, anotherWindow)).result, 'error')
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
    assert.equal(uncertain.data.draft.pending.quote, quote)
    assert.equal(uncertain.data.draft.quote, undefined)
    assert.match(uncertain.data.draft.pending.id, /^[0-9a-f]{24}$/)
    // Do not read the action acknowledgement before restarting. The sender
    // must remember what was attempted even if the original window vanished.
    peer = await restart()
    assert.deepEqual((await until(readChat, 'the unresolved reply after restarting')).draft, uncertain.data.draft)

    await grant(true)
    assert.equal((await client.call('set_device_yolo', { device: peerId, enabled: true })).result, 'error')
    assert.equal((await client.call('device_setup')).data.hosts.find(host => host.device === peerId).terminal_access, false)
    assert.equal((await readChat()).can_send, false)
    assert.equal((await act(send)).reply.result, 'error')
    const input = enabled => client.call('set_device_terminal', { device: peerId, enabled })
    assert.equal((await input(true)).result, 'device_setup')
    const granted = await until(async () => {
      const view = await readChat()
      return view?.can_send && view
    }, 'the grant is visible to the paired desktop')
    assert.equal((await edit(granted.draft, { kind: 'send' })).result, 'error')
    assert.deepEqual(await entered(), [])
    const cleared = await edit(granted.draft, { kind: 'clear', id: granted.draft.pending.id })
    assert.equal(cleared.result, 'paired_chat_draft')
    assert.equal(granted.accepts_quotes, true)
    const outgoing = await edit(cleared.data, { kind: 'save', text, quote })
    assert.equal(outgoing.result, 'paired_chat_draft')
    const sent = await edit(outgoing.data, { kind: 'send' })
    assert.equal(sent.result, 'paired_chat_draft_ticket')
    assert.equal((await result(sent.data.ticket)).result, 'ok')
    const sentId = sent.data.draft.pending.id
    await until(async () => (await entered())[0] === words && (await localChat()).ready, 'the CLI received the exact message')
    const delivered = await until(async () => {
      const chat = await readChat()
      const receipt = chat?.receipts.find(receipt => receipt.id === sentId && receipt.state === 'delivered')
      return receipt && chat.draft.pending === null && chat.messages.some(message => message.user && message.text === words && message.cursor === receipt.cursor)
    }, 'matching delivered receipt in paired Chat')
    assert(delivered)
    await saveTurn(words, 'The provider saved the original conversation')
    const typed = [words]
    const does = async request => {
      const { reply, id } = await act(request)
      assert.equal(reply.result, 'ok', JSON.stringify(reply))
      return id
    }
    const refuses = async request => assert.equal((await act(request)).reply.result, 'error')
    const receipt = (view, id) => view.receipts.find(row => row.id === id)?.state

    // Words go into the box of a working CLI. Two letters are too short to
    // find again there, so they wait. Stop leaves them to a person.
    await refuses({ kind: 'stop' })
    await terminalInput(client, session, '__fixture_progress__')
    await until(async () => (await localChat()).can_interrupt, 'a turn that can be stopped')
    const joined = 'Read the notes first'
    await does({ kind: 'send', text: joined })
    typed.push(joined)
    await until(async () => (await entered()).at(-1) === joined, 'the words in the box of the working CLI')
    const short = await does({ kind: 'send', text: 'ok' })
    const busy = await readChat()
    assert(busy.working && busy.can_stop && busy.can_send && !busy.holds)
    assert.deepEqual(busy.queue.messages, ['ok'])
    assert.equal(busy.queue.canSend, false)
    assert.equal(receipt(busy, short), 'queued')
    await refuses({ kind: 'send_queued', revision: busy.queue.revision })
    await does({ kind: 'stop' })
    typed.push('interrupted')
    await until(async () => (await localChat()).ready, 'the prompt after Stop')
    await delay(3_000)
    const paused = await readChat()
    assert.deepEqual(await entered(), typed, 'one Stop presses one key, and what waits stays')
    assert.deepEqual(paused.queue.messages, ['ok'])
    assert.equal(paused.queue.canSend, true)
    assert.equal(paused.can_stop, false)
    await does({ kind: 'send_queued', revision: paused.queue.revision })
    typed.push('ok')
    await until(async () => (await entered()).at(-1) === 'ok' && (await localChat()).ready, 'the queued message at the prompt')
    const drained = await readChat()
    assert.equal(drained.queue, undefined)
    assert.equal(receipt(drained, short), 'delivered')

    await terminalInput(client, session, 'trust')
    typed.push('trust')
    await until(async () => (await client.call('list')).data.find(row => row.id === session)?.waiting, 'the CLI requests trust')
    const review = await readChat()
    assert.equal(review.asks, 'approval')
    assert(review.can_send && review.holds && !review.can_stop, 'a reply waits. It must never answer the question')
    assert(!review.continuation)
    assert.deepEqual(review.pending, [], 'only the terminal shows the choices')
    const later = await does(send)
    const held = await readChat()
    assert.deepEqual(held.queue.messages, [text])
    assert.equal(held.queue.canSend, false)
    assert.equal(receipt(held, later), 'queued')
    await refuses({ kind: 'send_queued', revision: held.queue.revision })
    await refuses({ kind: 'remove_queued', revision: 'a'.repeat(43), index: 0 })
    await refuses({ kind: 'remove_queued', revision: held.queue.revision, index: 1 })
    await does({ kind: 'remove_queued', revision: held.queue.revision, index: 0 })
    assert.equal((await readChat()).queue, undefined)
    assert.deepEqual(await entered(), typed)
    await terminalInput(client, session, 'no')
    typed.push('confirmation no')
    await until(async () => (await localChat()).ready, 'the operator returns the CLI to its input prompt')
    assert.deepEqual(await entered(), typed)
    assert.equal((await input(false)).result, 'device_setup')
    await checkTerminal({ root, peer, peerId, hostId, client, share, session, task, readChat, result, until, secondConnection, stopFixture })
    const original = await until(readChat, 'the original conversation identity')
    const threadDraft = await edit(original.draft, { kind: 'save', text: 'For the original provider thread', quote })
    assert.equal(threadDraft.result, 'paired_chat_draft')
    const checkpoint = path.join(root, 'terminal-sessions', `${session}.json`)
    const stored = await readFile(checkpoint, 'utf8')
    const savedThread = JSON.parse(stored)
    assert.match(savedThread.binding, /^[0-9a-f-]{36}$/i)
    const replacementThread = { ...savedThread, binding: randomUUID() }
    try {
      client = await restartReceiver(() => writeFile(checkpoint, JSON.stringify(replacementThread)))
      const replacement = await until(readChat, 'the same session ID points to a different provider thread')
      assert(replacement.draft)
      assert.notEqual(replacement.draft.conversation, threadDraft.data.conversation)
      assert.notEqual(replacement.draft.conversation, replacementThread.binding)
      assert.equal(replacement.draft.text, '')
      assert.equal(replacement.draft.quote, undefined)
    } finally {
      client = await restartReceiver(() => writeFile(checkpoint, stored))
    }
    const restored = await until(readChat, 'the original provider thread is restored')
    assert.deepEqual(restored.draft, threadDraft.data)
    assert(!restored.continuation)
    assert.equal((await input(true)).result, 'device_setup')
    const fromDisk = await readChat()
    assert(!fromDisk.continuation, 'Terminal access alone cannot open another computer’s stopped CLI')
    assert.deepEqual(fromDisk.draft, threadDraft.data)
    await input(false)
    peer = await managingContinuation({root, share, owner:client, hostId, peer, peerId, restart, until, launchTerminalFixture, stopFixture})
    console.log('Paired desktop preserved quoted drafts and unresolved replies through host restarts, rejected stale writes, matched a delivered receipt, typed into a working CLI, stopped it once, sent and removed what waited, and kept trust prompts in Terminal.')
  })
}

async function checkTerminal({ root, peer, peerId, hostId, client, share, session, task, readChat, result, until, secondConnection, stopFixture }) {
  const call = async (action, fields) => {
    const started = await peer.call(action, fields)
    if (started.result==='device_chat_ticket') return result(started.data.ticket)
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

  const change = (token, close) => terminal(main, { kind: 'change_pane', token, close })
  const live = async () => (await client.call('list')).data.filter(row => !row.ended)
  const master = (await live()).find(row => row.id === session)
  const children = async () => (await live()).filter(row => row.parent === session)
  assert(master?.cli && !master.parent)
  for (const command of ['/resume', '/exit --delete']) {
    const blocked = await terminal(main, {kind:'input', text: command + '\r\n'})
    assert.equal(blocked.result, 'paired_terminal')
    assert.equal(blocked.data.handle, main)
    assert(blocked.data.input_notice?.includes(command.split(' ')[0]), 'the host explains why the agent stays attached')
  }
  const stillLive = await terminal(main, {kind:'read'})
  assert.equal(stillLive.data.input_notice, undefined)
  assert.equal((await live()).find(row => row.id === session)?.pid, master.pid)
  assert((await readChat()).can_send, 'a held command neither changes the task nor disconnects the writer')
  assert.match(primary.data.pane_token, /^[A-Za-z0-9_-]{22}$/)
  const added = await change(primary.data.pane_token)
  assert.equal(added.result, 'paired_terminal', JSON.stringify(added))
  assert.equal(added.data.panes.length, 1)
  assert.equal(added.data.added_pane, added.data.panes[0].id)
  const created = (await children())[0]
  assert(!created.cli && !created.sign_in && created.folder === master.folder)
  const duplicate = await change(primary.data.pane_token)
  assert(duplicate.data.pane_error && !duplicate.data.added_pane)
  assert.equal((await children()).length, 1)
  const paneId = id => {
    const bytes = Buffer.alloc(16)
    bytes.writeBigUInt64BE(BigInt(id), 8)
    return 'pane/' + bytes.toString('base64url')
  }
  assert.notEqual(paneId(created.id), added.data.added_pane)
  assert.equal((await open(paneId(created.id))).result, 'error', 'A recycled numeric ID is insufficient to attach a shell')
  const denied = await change(added.data.pane_token, paneId(session))
  assert(denied.data.pane_error, 'The master cannot be closed with Close pane')
  assert.equal((await live()).find(row => row.id === session)?.pid, master.pid)
  const twin = await client.call('launch_profile', {
    provider: master.cli.provider, id: master.cli.id, folder: master.folder
  })
  assert.equal(twin.result, 'started', JSON.stringify(twin))
  assert.equal(twin.data.label, master.label)
  assert.notEqual(twin.data.id, session)
  const foreign = await client.call('open_shell', {parent: twin.data.id})
  assert.equal(foreign.result, 'started', JSON.stringify(foreign))
  const otherView = await call('open_paired_terminal', { device: hostId, task: String(twin.data.id) })
  assert.equal(otherView.result, 'paired_terminal')
  const foreignId = otherView.data.panes[0].id
  assert.notEqual(foreignId, added.data.added_pane)
  await terminal(otherView.data.handle, {kind: 'close'})
  assert.equal((await open(foreignId)).result, 'error', 'The other agent’s shell cannot be attached here')
  const protectedSibling = await change(denied.data.pane_token, foreignId)
  assert(protectedSibling.data.pane_error, 'The other agent’s shell cannot be closed here')
  assert.equal((await live()).find(row => row.id === foreign.data.id)?.pid, foreign.data.pid)
  assert.deepEqual(protectedSibling.data.panes.map(row => row.id), [added.data.added_pane])
  const unexpected = await client.call('open_shell', {parent: session})
  assert.equal(unexpected.result, 'started')
  const stale = await change(protectedSibling.data.pane_token, added.data.added_pane)
  assert(stale.data.pane_error, 'An outdated pane list cannot close an existing shell')
  assert.equal(stale.data.panes.length, 2)
  assert.equal((await client.call('acquire', {session: created.id})).result, 'acquired')
  const owned = await change(stale.data.pane_token, added.data.added_pane)
  assert.match(owned.data.pane_error, /in use/)
  assert.equal((await client.call('release', {session:created.id})).result, 'ok')
  const latest = (await terminal(main, {kind:'read'})).data
  const closed = await change(latest.pane_token, added.data.added_pane)
  assert(!closed.data.pane_error)
  await until(async () => (await children()).length === 1, 'only the intended extra terminal to close')
  assert.equal((await children())[0].pid, unexpected.data.pid)
  assert.equal((await children())[0].label, 'Terminal 3')
  assert.equal(created.label, 'Terminal 2')
  assert.equal(foreign.data.label, 'Terminal 2')
  const next = await until(async () => {
    const view = (await terminal(main, {kind:'read'})).data
    return view.panes.length === 1 && view
  }, 'the host to advertise one remaining shell')
  assert(!(await change(next.pane_token, next.panes[0].id)).data.pane_error)
  await until(async () => (await children()).length === 0, 'the last extra terminal to close')
  assert.equal((await live()).find(row => row.id === session)?.pid, master.pid)
  console.log('Paired pane edits kept the master process, rejected a replay, a stale close and an in-use shell, then closed each sibling independently.')

  // The real desktop keeps polling its active PTY while browsing groups.
  // A dormant writer expires after 24 seconds, even during another request.
  const readMaster = async () => {
    const reply = await terminal(main, {kind:'read'})
    assert.equal(reply.result,'paired_terminal',reply.result === 'error' ? reply.data : reply.result)
    assert.equal(reply.data.handle,main)
    assert.equal((await live()).find(row=>row.id===session)?.pid,master.pid)
    return reply.data
  }
  await checkGroupControls({client, call, peerId, hostId, root, share, master, readMaster, stopFixture, twin: twin.data, shell:foreign.data, until})
  await readMaster()
  await checkContinuation({root, share, client, hostId, call, terminal, until, readChat, twin: twin.data, shell: foreign.data, foreignId})
  const first = await client.call('open_shell', { parent: session })
  const second = await client.call('open_shell', { parent: session })
  assert.equal(first.result, 'started', JSON.stringify(first))
  assert.equal(second.result, 'started', JSON.stringify(second))
  assert.equal(first.data.label, 'Terminal 2')
  assert.equal(second.data.label, 'Terminal 3')
  const {panes} = await readMaster()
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
  assert.equal((await readChat()).can_send, false, 'withdrawing Terminal must also block CLI pastes')
  assert.equal((await live()).find(row => row.id === foreign.data.id)?.parent, twin.data.id)
  assert.equal((await live()).filter(row => row.id === twin.data.id && row.cli).length, 1)
  for (const row of [foreign, twin, second, { data: { id: session } }]) {
    const target = row.data.id
    assert.equal((await client.call('acquire', { session: target })).result, 'acquired')
    assert.equal((await client.call('stop', { session: target })).result, 'ok')
  }
  console.log('Paired desktop Terminal kept independent primary and split leases across Chat, rejected a second writer, and stopped input when Terminal access was revoked.')
}

async function checkContinuation({root, share, client, hostId, call, terminal, until, readChat, twin, shell, foreignId}) {
  const session = twin.id
  const task = String(session)
  const open = pane => call('open_paired_terminal', {device:hostId, task, pane})
  const rename = async name => {
    const {version} = (await client.call('agent_groups')).data
    const changed = await client.call('change_agent_groups', {version, change:{kind:'title', session, name}})
    assert.equal(changed.result, 'agent_groups')
    const report = await call('start_device_read', {device:hostId, include_setup:true})
    assert.equal(report.result, 'paired_sessions', JSON.stringify(report))
    const rows = report.data.sessions
    assert.equal(rows.find(row => row.key !== task && row.title === twin.label)?.title, twin.label)
    return rows.find(row => row.key === task)
  }
  assert.equal((await rename('password=private-fixture')).title, '••••')
  const renamed = await rename('Compare the two release notes')
  assert.equal(renamed.title, 'Compare the two release notes')
  assert.equal(renamed.agent, twin.cli.provider)
  assert(renamed.terminal)
  assert.equal(renamed.group.kind, 'project')
  assert.equal(renamed.group.name, path.basename(share))
  const changes = async change => {
    const {version} = (await client.call('agent_groups')).data
    const result = await client.call('change_agent_groups', {version, change})
    assert.equal(result.result,'agent_groups')
    return result.data
  }
  const inspect = async () => {
    const report = await call('start_device_read',{device:hostId,include_setup:true})
    assert.equal(report.result,'paired_sessions')
    const rows = report.data.sessions
    assert(!rows.some(row => row.key === String(shell.id)))
    assert(!JSON.stringify(rows).includes('Empty private section'))
    const row = rows.find(row => row.key === task)
    assert.equal(row.title,renamed.title)
    assert.equal(row.terminal,true)
    return row.group
  }
  const made = await changes({kind:'make',name:'Release review'})
  const group = made.made.find(item=>item.name==='Release review').key
  const hidden = await changes({kind:'make',name:'Empty private section'})
  const unused = hidden.made.find(item=>item.name==='Empty private section').key
  await changes({kind:'place',session,group})
  assert.deepEqual(await inspect(),{kind:'custom',member:session,name:'Release review'})
  await changes({kind:'rename',group,name:'password=private-fixture'})
  assert.equal((await inspect()).name,'Your group')
  await changes({kind:'remove',group})
  await changes({kind:'remove',group:unused})
  assert.deepEqual(await inspect(),renamed.group)
  console.log('The paired group followed the same master through a move and removal, omitted hidden groups and masked a credential-like label.')
  const original = await open()
  assert.equal(original.result, 'paired_terminal', JSON.stringify(original))
  const handle = original.data.handle
  const child = await open(foreignId)
  assert.equal(child.result, 'paired_terminal', JSON.stringify(child))
  const split = child.data.handle
  const checkShell = async () => {
    const list = (await client.call('list')).data
    assert.equal(list.filter(row => row.id === session).length, 1)
    assert(list.some(row => row.id === shell.id && row.pid === shell.pid && !row.ended && row.parent === session))
  }

  // The stand-in CLI has a real PTY. Use only this fixture's own project and
  // generated session ID for the saved provider conversation.
  const checkpoint = JSON.parse(await readFile(path.join(root, 'terminal-sessions', task + '.json'), 'utf8'))
  const {thread} = checkpoint.resume
  const cwd = await realpath(share)
  const bucket = cwd.normalize('NFC').replace(/[^a-zA-Z0-9]/g, '-')
  const home = path.join(root, 'claude', twin.cli.id)
  const projects = path.join(home, 'projects', bucket)
  await mkdir(projects, {recursive:true})
  await writeFile(path.join(projects, thread + '.jsonl'), JSON.stringify({type:'user', sessionId:thread, cwd})+'\n')
  assert.equal((await client.call('acquire', {session})).result, 'acquired')
  assert.equal((await client.call('stop', {session})).result, 'ok')
  await until(async () => (await client.call('list')).data.some(row => row.id === session && row.ended && row.can_resume),
    'the exact CLI session becomes resumable beside its shell')
  const stopped = await terminal(handle, {kind:'read'})
  assert.equal(stopped.result, 'paired_terminal', JSON.stringify(stopped))
  assert.equal(stopped.data.master_ended, true)
  assert.notEqual(stopped.data.pane_token, original.data.pane_token)
  assert.deepEqual(stopped.data.panes.map(row => row.id), [foreignId])
  const staleClose = await terminal(handle, {kind:'change_pane', token:original.data.pane_token, close:foreignId})
  assert(staleClose.data.pane_error)
  const denied = await terminal(handle, {kind:'change_pane', token:stopped.data.pane_token})
  assert(denied.data.pane_error)
  assert.equal((await terminal(handle, {kind:'input', text:'must not be delivered'})).result, 'error')
  const catalog = await call('start_device_read', {device:hostId, include_setup:true})
  const items = catalog.data.sessions.filter(row => row.key === task)
  assert.equal(items.length, 1)
  assert.equal(items[0].terminal, true)
  assert.equal(items[0].state, 'stopped')
  assert(!catalog.data.sessions.some(row => row.key === String(shell.id)))
  const restored = await until(async () => {
    const view = await open()
    return view.result === 'paired_terminal' && view.data
  }, 'reopening the stopped master while a shell is running')
  assert(restored.master_ended && restored.panes[0].id === foreignId)
  await checkShell()
  const writeMarker = async file => {
    const sent = await terminal(split, {kind:'input', text:'echo STILL_HERE > '+ file +'\r'})
    assert.equal(sent.result, 'paired_terminal', JSON.stringify(sent))
    const marker = await until(() => readFile(path.join(share, file), 'utf8').catch(() => undefined), 'the same shell writes '+file)
    assert.match(marker.replaceAll('\0', ''), /STILL_HERE/)
  }
  await writeMarker('before-continue.txt')
  assert(!(await readChat(task)).continuation, 'a non-managing computer has no Continue action')
  const resumed = await client.call('resume_cli', {session})
  assert.equal(resumed.result, 'started', JSON.stringify(resumed))
  assert.equal(resumed.data.id, session)
  assert.notEqual(resumed.data.pid, twin.pid)
  assert.equal((await client.call('resume_cli', {session})).data.pid, resumed.data.pid)
  const args = await until(async () => {
    const log = await readFile(path.join(home, 'fixture-'+resumed.data.pid+'.txt'), 'utf8').catch(() => '')
    return log.split(/\r?\n/)[2]
  }, 'the original provider thread resumes in one new PTY')
  assert.equal(args, '--resume '+thread)
  assert.equal((await terminal(restored.handle, {kind:'input', text:'old lease'})).result, 'error')
  const fresh = await open()
  assert.equal(fresh.result, 'paired_terminal', JSON.stringify(fresh))
  assert(!fresh.data.master_ended)
  assert.deepEqual(fresh.data.panes.map(row => row.id), [foreignId])
  await checkShell()
  await writeMarker('after-continue.txt')
  await terminal(fresh.data.handle, {kind:'close'})
  await terminal(split, {kind:'close'})
  console.log('A stopped agent retained one working shell. Continuing used the original thread, retired the old keyboard lease and preserved the shell PID and input.')
}
