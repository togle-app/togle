// Loopback Dev only. The account email is delivered to the local test mailbox.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash, randomUUID } from 'node:crypto'
import { mkdtemp, mkdir, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { crc32, deflateSync } from 'node:zlib'
import { devConfig, Reach, StudioAccount } from '../../test/.build/togle.mjs'
import { Reach as PhoneReach } from '../../test/.build/phone-reach.mjs'
import { pairedDesktopChat, withPairedComputer } from './paired-desktop-chat.mjs'

const settings = devConfig(process.cwd())
assert.equal(settings.accountUrl, 'http://127.0.0.1:55431')
assert.equal(settings.relay, 'ws://127.0.0.1:18787/v1')
const mailbox = 'http://127.0.0.1:55434/api/v1'
const android = process.env.TOGLE_NATIVE_TEST_ANDROID
const androidFixture = 'app.togle.native.dev.fixture'
const verifyPreparation = process.env.TOGLE_NATIVE_TEST_PREPARATION === '1'
const verifyClipboard = process.env.TOGLE_NATIVE_TEST_CLIPBOARD === '1'
const verifyPairedProtocol = process.env.TOGLE_NATIVE_TEST_PAIRED_PROTOCOL === '1'
const verifyHostProtocol = process.env.TOGLE_NATIVE_TEST_HOST_PROTOCOL === '1'
const verifyChatReceipts = process.env.TOGLE_NATIVE_TEST_CHAT_RECEIPTS === '1'
const verifyChatPictures = process.env.TOGLE_NATIVE_TEST_CHAT_PICTURES === '1'
const verifyChatImageReply = process.env.TOGLE_NATIVE_TEST_CHAT_IMAGE_REPLY === '1'
const verifyDesktopChat = process.env.TOGLE_NATIVE_TEST_DESKTOP_CHAT === '1'
assert(!verifyPreparation || (android && process.env.TOGLE_NATIVE_CODEX), 'Use LDPlayer and an installed Codex for preparation')
const preparationText = 'Fixture agenda from the approved meeting preparation.'
const ssh = process.env.TOGLE_NATIVE_TEST_SSH
const nativeOwner = process.env.TOGLE_NATIVE_TEST_OWNER === '1'
assert(!verifyDesktopChat || (nativeOwner && !android && process.env.TOGLE_NATIVE_CODEX),
  'Use the Native managing computer and installed Codex for paired desktop Chat')
assert(!verifyChatPictures || (!ssh && !nativeOwner && process.env.TOGLE_NATIVE_CODEX),
  'Use the installed Codex and local pairing for Chat pictures')
assert(!verifyChatImageReply || (android && !ssh && !nativeOwner && !verifyChatPictures && process.env.TOGLE_NATIVE_CODEX),
  'Use LDPlayer, the installed Codex, and the Android image reply fixture alone')
assert(!nativeOwner || !ssh, 'Use a disposable local computer for the group owner')
assert(!ssh || /^[a-zA-Z][a-zA-Z0-9.-]{0,63}$/.test(ssh), 'Use a configured SSH host alias')
assert(!(ssh && android), 'Run the headless and LDPlayer fixtures separately')
const run = randomUUID()
const email = `native-${run}@dev.example.com`
const temp = await realpath(os.tmpdir())
const root = await realpath(await mkdtemp(path.join(temp, 'togle-reach-fixture-')))
const sshOptions = ['-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=8']
const remoteRoot = ssh && execFileSync('ssh', [...sshOptions, ssh, 'mktemp -d /tmp/togle-native-reach.XXXXXXXX'],
  {windowsHide: true, encoding: 'utf8'}).trim()
assert(!ssh || /^\/tmp\/togle-native-reach\.[a-zA-Z0-9]{8}$/.test(remoteRoot))
const identifyPath = ssh ? path.posix : path
const share = identifyPath.join(remoteRoot || root, 'shared')
const privateFolder = identifyPath.join(remoteRoot || root, 'outside-share')
if (!ssh) {
  await mkdir(share)
  await mkdir(privateFolder)
}
if (android) {
  const at = Math.trunc(Date.now() / 1000)
  const start = at + 3600
  const schedule = {
    title: 'Fixture calendar', instructions: 'Read the test calendar.', profile: 'codex', folder: share,
    first_day: new Date(at * 1000).toISOString().slice(0, 10), time: '09:00', timezone: 'UTC',
    repeat: 'daily', service: 'calendar',
  }
  const calendar = { id: 1, version: 1, schedule, enabled: false, next_at: null, latest: null }
  const event = { remote: 'fixture-event', title: 'Fixture planning', start, end: start + 1800 }
  const meeting = {
    id: 1, version: 1, title: event.title, starts_at: start,
    calendar: { job: 1, event: event.remote }, sources: [], preparation: 'Review the fixture agenda.',
    share_preparation: true, share_chat: true, geni_private_sources: false, preparation_job: null,
    device_captions: true,
    geni_history: [{ user: true, text: 'What should we cover?' }, { user: false, text: 'Review the test agenda.' }],
  }
  const jobs = [calendar]
  if (verifyPreparation) {
    meeting.preparation_job = 2
    meeting.preparation_current = true
    meeting.device_preparation = true
    jobs.push({ ...calendar, id: 2, schedule: {
      ...schedule, title: 'Prepare fixture planning', instructions: 'Prepare the fixture planning agenda.',
      profile: 'profile-1', repeat: 'once', service: null, meeting: 1,
    } })
  }
  const reports = { 1: { job: 1, updated_at: at, rows: { kind: 'calendar', events: [event], complete: true } } }
  await writeFile(path.join(root, 'workspace.json'), JSON.stringify({
    format: 1, next_task: 0, tasks: [], next_job: jobs.length, jobs, reports,
    next_meeting: 1, meetings: [meeting],
  }))
}
const windows = !ssh && process.platform === 'win32'
const program = windows ? process.env.ComSpec : '/bin/sh'
const label = `togle-native-fixture-${run}`
const endpoint = windows ? label : identifyPath.join(remoteRoot || root, 'host.sock')
const socketPath = windows ? `\\\\.\\pipe\\${label}` : endpoint
const forwardedPort = ssh && await new Promise((resolve, reject) => {
  const probe = net.createServer().once('error', reject).listen(0, '127.0.0.1', () => {
    const { port } = probe.address()
    probe.close(error => error ? reject(error) : resolve(port))
  })
})
const executable = process.env.TOGLE_NATIVE_TEST_HOST ??
  path.resolve('native', 'target', 'debug', windows ? 'togle-native-host.exe' : 'togle-native-host')

async function until(check, name, seconds = 35) {
  const limit = Date.now() + seconds * 1000
  do {
    const value = await check()
    if (value) return value
    await delay(200)
  } while (Date.now() < limit)
  throw new Error(`Timed out waiting for ${name}`)
}

async function mailboxRows() {
  const response = await fetch(mailbox + '/messages')
  assert(response.ok)
  const { messages } = await response.json()
  return messages.filter((item) => item.To.some((to) => to.Address === email))
}

async function codeFromMail(seen = new Set()) {
  return until(async () => {
    const row = (await mailboxRows()).find((item) => !seen.has(item.ID))
    if (!row) return
    const body = await (await fetch(mailbox + '/message/' + row.ID)).json()
    return /\b(\d{6,10})\b/.exec(body.Text)?.[1]
  }, 'a new code in the local test mailbox')
}

function storage() {
  const values = new Map()
  return { read: async (key) => values.get(key) ?? null,
    write: async (key, value) => { values.set(key, value) } }
}

async function preparationModel() {
  const calls = []
  const server = createServer(async (request, response) => {
    if (request.method !== 'POST' || !request.url.startsWith('/v1/responses')) {
      response.writeHead(404).end()
      return
    }
    try {
      const chunks = []
      for await (const chunk of request) chunks.push(chunk)
      calls.push(JSON.parse(Buffer.concat(chunks).toString()).input)
      const id = 'resp_preparation_fixture'
      const item = {id: 'msg_preparation_fixture', type: 'message', role: 'assistant',
        status: 'completed', content: [{type: 'output_text', text: preparationText, annotations: []}]}
      const events = [
        {type: 'response.created', response: {id, object: 'response', status: 'in_progress', output: []}},
        {type: 'response.output_item.added', output_index: 0, item: {...item, status: 'in_progress', content: []}},
        {type: 'response.output_text.delta', item_id: item.id, output_index: 0, content_index: 0, delta: preparationText},
        {type: 'response.output_item.done', output_index: 0, item},
        {type: 'response.completed', response: {id, object: 'response', status: 'completed', output: [item]}},
      ]
      response.writeHead(200, {'Content-Type': 'text/event-stream'})
      response.end(events.map((event, sequence_number) =>
        `data: ${JSON.stringify({...event, sequence_number})}\n\n`).join(''))
    } catch {
      response.writeHead(400).end()
    }
  })
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
  return {calls, server}
}

async function openPictureCodex(local, name) {
  const profile = await local.call('save_profile', {provider: 'codex', name})
  assert.equal(profile.result, 'profile')
  await writeFile(path.join(root, 'codex', profile.data.id, 'config.toml'), [
    'model = "gpt-5.1-codex"', 'model_provider = "picture_fixture"',
    'approval_policy = "never"', 'sandbox_mode = "read-only"',
    '[model_providers.picture_fixture]', 'name = "Native fixture"', 'wire_api = "responses"',
    `base_url = "http://127.0.0.1:${model.server.address().port}/v1"`, '',
  ].join('\n'))
  const opened = await local.call('launch_profile', {provider: 'codex', id: profile.data.id, folder: share})
  assert.equal(opened.result, 'started', JSON.stringify(opened))
  const session = opened.data.id
  await until(async () => (await local.call('codex_chat', {session})).data.ready, 'Codex Chat ready for a picture')
  return {session, label: opened.data.label}
}

function fixturePicture() {
  const pngChunk = (type, bytes) => {
    const contents = Buffer.concat([Buffer.from(type), bytes])
    const length = Buffer.alloc(4)
    const checksum = Buffer.alloc(4)
    length.writeUInt32BE(bytes.length)
    checksum.writeUInt32BE(crc32(contents))
    return Buffer.concat([length, contents, checksum])
  }
  const width = 96
  const height = 64
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header.set([8, 2], 8)
  const rowBytes = 1 + 3 * width
  const pixels = Buffer.alloc(rowBytes * height)
  const colors = [[50, 92, 194], [44, 157, 120], [232, 160, 93], [174, 88, 140]]
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const color = colors[Number(y >= height / 2) * 2 + Number(x >= width / 2)]
      pixels.set(color, y * rowBytes + 1 + 3 * x)
    }
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'), pngChunk('IHDR', header),
    pngChunk('tEXt', Buffer.concat([Buffer.from('Comment\0'), Buffer.alloc(460 * 1024, 'x')])),
    pngChunk('IDAT', deflateSync(pixels)), pngChunk('IEND', Buffer.alloc(0)),
  ])
}

async function createPictureSession(local, checkDraft) {
  const {session, label} = await openPictureCodex(local, 'Chat picture fixture')
  const png = fixturePicture()
  const source = path.join(root, 'mock-private-filename.png')
  await writeFile(source, png)
  const staged = await local.call('add_codex_image', {session, source, version: 0})
  assert.equal(staged.result, 'draft')
  if (checkDraft) await checkDraft(session)
  assert.equal((await local.call('codex_send', {session, text: '', draft_version: staged.data.version})).result, 'queued')
  const delivered = await until(async () => {
    const chat = (await local.call('codex_chat', {session})).data
    return !chat.working && chat.messages.find(row => row.user && row.images.length === 1)
  }, 'exact image-only Codex delivery')
  const saved = JSON.parse(await readFile(path.join(root, 'codex-sessions', `${session}.json`), 'utf8'))
  assert.deepEqual(saved.delivered_images, [{message: delivered.id, images: delivered.images}])
  return {session, label, png}
}

async function pairedChatPicture(local, hostId, phoneId, otherSession) {
  const readChat = query => phone.readPhoneReport(hostId, query)
  const grant = enabled => local.call('set_device_chat', {device: phoneId, enabled})
  const {session, png} = await createPictureSession(local, async session => {
    const task = String(session)
    await phone.wantTasks(hostId, {})
    await until(() => phone.remoteTasks().find(device => device.device === hostId)?.tasks
      .some(row => row.key === task && row.canRead), 'the view-only Codex conversation')
    assert.equal((await readChat({kind: 'session', task, view: 'chat'})).activity.length, 0)
  })
  const task = String(session)
  const latest = {kind: 'session', task, view: 'chat'}
  const readPicture = picture => phone.readPicture(hostId, task, picture)
  const expected = `data:image/png;base64,${png.toString('base64')}`
  const view = await readChat(latest)
  const image = view.activity.find(row => row.kind === 'you')
  assert.equal(image.text, '')
  assert.equal(image.cursor, undefined)
  assert.equal(image.attachments.length, 1)
  assert.equal(image.attachments[0].name, 'Image 1')
  const picture = image.attachments[0].picture
  assert.match(picture, /^[a-zA-Z0-9_-]{43}$/)
  const readChunk = offset => phone.requestAct(hostId, {what: 'attachment-picture', task, picture, offset})
  const chunkSize = 96 * 1024
  await readChunk(0)
  for (const offset of [4 * chunkSize, chunkSize]) {
    const result = await readChunk(offset)
    assert.deepEqual(Buffer.from(result.picture.data, 'base64url'), png.subarray(offset, offset + chunkSize))
  }
  assert.equal(await readPicture(picture), expected)
  const wrongTask = {what: 'attachment-picture', task: String(otherSession), picture, offset: 0}
  assert.equal((await phone.requestAct(hostId, wrongTask)).picture, null)
  assert.equal((await phone.requestAct(hostId, {...wrongTask, task, offset: 1})).picture, null)

  assert.equal((await grant(true)).result, 'device_setup')
  const history = {...latest, native_history: true}
  const page = await readChat(history)
  assert.equal(page.history_allowed, true)
  const previous = await readChat({...history, before: page.activity.at(-1).cursor})
  const historicalPicture = previous.activity.find(row => row.kind === 'you').attachments[0].picture
  assert.equal(await readPicture(historicalPicture), expected)
  assert.equal((await grant(false)).result, 'device_setup')
  assert.equal(await readPicture(historicalPicture), null)
  const viewOnly = await readChat(latest)
  assert.equal(await readPicture(viewOnly.activity.find(row => row.kind === 'you').attachments[0].picture), expected)
  console.log('A paired legacy phone read an image-only Codex message in several chunks and lost the earlier image offer when Chat control was revoked.')
}

async function androidDevice() {
  const adb = (...args) => execFileSync(android, ['-s', 'emulator-5564', ...args],
    { windowsHide: true, timeout: 15_000, stdio: ['ignore', 'pipe', 'pipe'] })
  const tap = (x, y) => adb('shell', 'input', 'tap', String(x), String(y))
  const type = (value) => adb('shell', 'input', 'text', value)
  const remoteUi = '/data/local/tmp/togle-native-' + run + '.xml'
  const labels = (packageName = androidFixture) => {
    try {
      const dump = adb('shell', 'uiautomator', 'dump', remoteUi).toString()
      if (!dump.includes(`dumped to: ${remoteUi}`)) return []
      return Array.from(adb('shell', 'cat', remoteUi).toString().matchAll(/<node\s+([^>]+)>/g), row => row[1])
        .filter(attributes => !packageName || attributes.includes(`package="${packageName}"`))
    } finally {
      adb('shell', 'rm', '-f', remoteUi)
    }
  }
  const named = (attributes, label) => attributes.includes(`text="${label}"`) ||
    attributes.includes(`content-desc="${label}"`)
  const seeLabel = (label) => labels().some(attributes => named(attributes, label))
  const seeTerminalText = marker => labels().some(attributes =>
    attributes.includes('content-desc=""') && attributes.includes('class="android.widget.TextView"')
    && attributes.match(/(?:^|\s)text="([^"]*)"/)?.[1].includes(marker))
  const tapControl = async (description, matches) => {
    const bounds = await until(() => {
      for (const attributes of labels()) {
        if (!attributes.includes('clickable="true"') || !attributes.includes('enabled="true"') ||
            !matches(attributes)) continue
        const match = attributes.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)
        if (match) return match.slice(1).map(Number)
      }
    }, `Android control "${description}"`, 18)
    const [left, top, right, bottom] = bounds
    tap(Math.floor((left + right) / 2), Math.floor((top + bottom) / 2))
  }
  const tapLabel = label => tapControl(label, attributes => named(attributes, label))
  const systemBounds = label => {
    const attributes = labels(null).find(attributes => named(attributes, label))
    return attributes?.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)?.slice(1).map(Number)
  }
  const tapSystemLabel = async label => {
    const [left, top, right, bottom] = await until(() => systemBounds(label), `Android picker "${label}"`, 15)
    tap(Math.floor((left + right) / 2), Math.floor((top + bottom) / 2))
  }
  const tapReply = () => tapControl('Reply', attributes => attributes.includes('class="android.widget.EditText"'))
  const captures = path.resolve('test', '.work', 'rust-migration', 'android-' + run)
  const remoteCapture = '/data/local/tmp/togle-native-' + run + '.png'
  await mkdir(captures, {recursive: true})
  const capture = (name) => {
    adb('shell', 'screencap', '-p', remoteCapture)
    try {
      adb('pull', remoteCapture, path.join(captures, name))
    } finally {
      adb('shell', 'rm', '-f', remoteCapture)
    }
  }
  assert.match(adb('shell', 'pm', 'path', androidFixture).toString(), /^package:/m,
    'Install the APK built with -Fixture for this test')
  adb('shell', 'pm', 'clear', androidFixture)
  adb('shell', 'am', 'start', '-W', '-n', androidFixture + '/app.togle.devhost.TogleActivity')
  const pid = await until(() => {
    try { return adb('shell', 'pidof', androidFixture).toString().trim() }
    catch { return undefined }
  }, 'the Native Android activity', 15)
  assert.match(pid, /^\d+$/)
  const logHas = (message) => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString().includes(message)
  await until(() => logHas('Native workspace loaded'), 'the Native Android sign-in screen')
  await delay(350)
  const previous = new Set((await mailboxRows()).map(row => row.ID))
  tap(155, 114)
  await delay(250)
  type(email)
  await delay(250)
  tap(92, 150)
  const code = await codeFromMail(previous)
  await delay(300)
  tap(120, 188)
  try { type(code) } catch { throw new Error('Android did not accept the fixture code') }
  tap(55, 225)
  await delay(2000)
  async function enterInvitation(invite, replacing = false) {
    assert.match(invite, /^togle-pair:v2:[a-zA-Z0-9_.:-]+$/)
    tap(155, replacing ? 224 : 150)
    try {
      for (const part of invite.match(/.{1,32}/g)) {
        type(part)
        await delay(100)
      }
    } catch { throw new Error('Android did not accept the fixture invitation') }
    tap(94, replacing ? 262 : 188)
  }
  return {adb, pid, tap, tapLabel, tapReply, seeLabel, seeTerminalText, type, capture, logHas,
    enterInvitation, systemBounds, tapSystemLabel}
}

async function androidTerminal(session, manager, ids, local) {
  const split = !verifyChatPictures && !verifyChatImageReply && await local.call('open_shell', {parent: session})
  if (split) assert.equal(split.result, 'started', JSON.stringify(split))
  const profile = await local.call('save_profile', {provider: 'codex', name: 'Project task fixture'})
  assert.equal(profile.result, 'profile', JSON.stringify(profile))
  if (verifyPreparation) {
    assert.equal(profile.data.id, 'profile-1')
    await writeFile(path.join(root, 'codex', profile.data.id, 'config.toml'), [
      'model = "gpt-5.1-codex"', 'model_provider = "meeting_fixture"',
      'approval_policy = "never"', 'sandbox_mode = "read-only"',
      '[model_providers.meeting_fixture]', 'name = "Native fixture"', 'wire_api = "responses"',
      `base_url = "http://127.0.0.1:${model.server.address().port}/v1"`, '',
    ].join('\n'))
  }
  const schedule = await local.call('save_scheduled_job', {schedule: {
    title: 'Check native project build', instructions: 'Inspect the isolated fixture',
    profile: profile.data.id, folder: share, first_day: new Date(Date.now() + 86400_000).toISOString().slice(0, 10),
    timezone: 'UTC', time: '09:00', repeat: 'daily',
  }})
  assert.equal(schedule.result, 'scheduled_job', JSON.stringify(schedule))
  const {adb, pid, tap, tapLabel, tapReply, seeLabel, seeTerminalText, type, capture, logHas,
    enterInvitation, systemBounds, tapSystemLabel} = await androidDevice()
  const sessionReports = () => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString()
    .split('Paired session list loaded').length
  const resumeChecks = view => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString()
    .split('Paired view checked after returning: ' + view).length
  const background = async () => {
    adb('shell', 'input', 'keyevent', 'KEYCODE_HOME')
    await until(() => {
      const activity = adb('shell', 'dumpsys', 'activity', 'activities').toString().split('\n')
      return activity.some(line => line.includes('mLastPausedActivity') && line.includes(androidFixture))
        && !activity.some(line => line.includes('mResumedActivity') && line.includes(androidFixture))
    }, 'Android pauses the fixture in the background', 12)
  }
  const foreground = async view => {
    const beforeResume = view && resumeChecks(view)
    adb('shell', 'am', 'start', '-W', '-n', androidFixture + '/app.togle.devhost.TogleActivity')
    assert.equal(adb('shell', 'pidof', androidFixture).toString().trim(), pid,
      'The fixture must resume the same Native Android process')
    if (view) {
      await until(() => resumeChecks(view) > beforeResume, 'the refreshed ' + view + ' grants after Android resumes', 20)
    }
    await delay(300)
  }
  await manager.openInvite()
  await enterInvitation(manager.state().invite.code)
  const guest = await until(() => manager.state().adding?.device, 'Native Android invite review')
  await manager.confirmAdd(guest)
  await until(() => manager.state().adding?.stage === 'added', 'Native Android pairing acknowledgement')
  await until(async () => (await local.call('device_setup')).data.phones.some(row => row.device === guest),
    'the Native host to save Android membership')
  assert.equal((await local.call('set_device_chat', {device: guest, enabled: true})).result, 'device_setup')
  assert.equal((await local.call('set_device_terminal', {device: guest, enabled: true})).result, 'device_setup')
  assert.equal((await local.call('set_device_project_tasks', {device: guest, enabled: true})).result, 'device_setup')
  const choices = manager.state().devices.filter(device => device.role === 'computer').map(device => device.device).sort()
  const index = choices.indexOf(ids.native)
  if (index < 0) throw new Error('Fixture computer is missing from the phone roster')
  if (verifyPairedProtocol) {
    assert.equal(choices.length, 2)
    const other = choices.findIndex(device => device !== ids.native)
    const send = manager.send
    assert.equal(typeof send, 'function')
    manager.send = function (device, note, ...args) {
      const response = device === guest && note.kind === 'tasks' ? {...note, nativeProtocol: 2} : note
      return send.call(this, device, response, ...args)
    }
    try {
      tap(126, 111)
      tap(126, 151 + other * 34)
      await tapLabel('Refresh agents')
      await until(() => seeLabel('Update required'), 'an incompatible paired host notice on Android')
      assert(!seeLabel('Desktop fixture'), 'Android showed sessions from the incompatible host')
      console.log('Native Android showed Update required for an incompatible paired host.')
    } finally {
      manager.send = send
    }
  }
  if (verifyPairedProtocol) {
    await tapLabel('Fixture manager')
    await tapLabel('Native fixture computer')
  } else if (index > 0) {
    tap(126, 111)
    tap(126, 151 + index * 34)
  } else {
    tap(385, 111)
  }
  await until(() => logHas('Paired session list loaded'), 'the Native phone session list', 28)
  if (verifyChatImageReply) {
    const {session: imageChat, label} = await openPictureCodex(local, 'Android image reply fixture')
    const desktopDraft = await local.call('codex_draft', {session: imageChat, text: 'A separate desktop draft', version: 0})
    assert.equal(desktopDraft.result, 'draft')
    const grant = enabled => local.call('set_device_chat', {device: guest, enabled})
    const name = `Togle-Image-${run.slice(0, 8)}.png`
    const localImage = path.join(root, name)
    const deviceImage = `/sdcard/Download/${name}`
    const before = sessionReports()
    const png = fixturePicture()
    const verifier = phone.state().me.device
    const takeAction = action => phone.requestAct(ids.native, action)
    const grantVerifier = enabled => local.call('set_device_chat', {device: verifier, enabled})
    const nonce = () => randomUUID().replaceAll('-', '').slice(0, 24)
    const transfer = {task: String(imageChat), id: nonce(), transfer: nonce()}
    const files = [{name, size: png.length, digest: createHash('sha256').update(png).digest('base64url')}]
    const begin = {what: 'attachment-begin', ...transfer, files}
    const chunk = {what: 'attachment-chunk', ...transfer, file: 0, offset: 0,
      data: png.subarray(0, 96 * 1024).toString('base64url')}
    await assert.rejects(takeAction(begin), /only view/)
    assert.equal((await grantVerifier(true)).result, 'device_setup')
    await assert.rejects(takeAction({...begin, task: String(session)}), /open an active Native Codex Chat|outside the shared folder/i)
    await takeAction(begin)
    await takeAction(chunk)
    assert.equal((await grantVerifier(false)).result, 'device_setup')
    await assert.rejects(takeAction(chunk), /only view/)
    assert.equal((await grantVerifier(true)).result, 'device_setup')
    await assert.rejects(takeAction(chunk), /choose the image again/i)
    assert.equal((await grantVerifier(false)).result, 'device_setup')
    await writeFile(localImage, png)
    adb('push', localImage, deviceImage)
    try {
      adb('shell', 'am', 'broadcast', '-a', 'android.intent.action.MEDIA_SCANNER_SCAN_FILE', '-d', `file://${deviceImage}`)
      await tapLabel('Refresh agents')
      await until(() => sessionReports() > before, 'Android refreshes the paired agent list', 15)
      await tapLabel(label)
      await tapLabel('Attach image')
      await until(() => systemBounds(name) || systemBounds('Show roots'), 'the Android system document picker', 18)
      if (!systemBounds(name)) {
        await tapSystemLabel('Show roots')
        await tapSystemLabel('Downloads')
      }
      await tapSystemLabel(name)
      await until(() => seeLabel('Remove image'), 'the chosen image draft in Chat', 20)
      await tapLabel(name)
      await until(() => seeLabel('Close image'), 'Android displays the selected image preview', 15)
      capture('android-native-outgoing-picture-preview.png')
      await tapLabel('Close image')
      assert.equal((await local.call('codex_chat', {session: imageChat})).data.messages.length, 0)
      assert.doesNotMatch(adb('shell', 'dumpsys', 'package', androidFixture).toString(), /android\.permission\.RECORD_AUDIO/)

      await background()
      assert.equal((await grant(false)).result, 'device_setup')
      await foreground('read-only Chat')
      await until(() => seeLabel('Remove image') && !seeLabel('Send'), 'the preserved image draft after Chat revocation', 15)
      assert.equal((await local.call('codex_chat', {session: imageChat})).data.messages.length, 0)
      assert.equal((await grant(true)).result, 'device_setup')
      await tapLabel('Refresh')
      await tapLabel('Send')
      const delivered = await until(async () => {
        const chat = (await local.call('codex_chat', {session: imageChat})).data
        if (!chat.working) {
          const row = chat.messages.find(row => row.user && row.images.length === 1)
          if (row) return { row, chat }
        }
      }, 'the phone’s image-only Codex reply', 35)
      assert.equal(delivered.row.text, '')
      assert.equal(delivered.chat.draft.text, 'A separate desktop draft')
      const saved = JSON.parse(await readFile(path.join(root, 'codex-sessions', `${imageChat}.json`), 'utf8'))
      assert.deepEqual(saved.delivered_images, [{message: delivered.row.id, images: delivered.row.images}])
      assert.deepEqual(await readFile(saved.assets[delivered.row.images[0].id]), png)
      await until(() => seeLabel('Image 1') && !seeLabel('Remove image'), 'the delivered paired image replaces the Android draft', 15)
      capture('android-native-outgoing-picture-delivered.png')
      console.log('Android picked and previewed a PNG, preserved the local draft after Chat revocation, and sent a byte-identical image-only reply after access returned.')
    } finally {
      adb('shell', 'rm', '-f', deviceImage)
    }
    return
  }
  if (verifyChatPictures) {
    const revoke = await local.call('set_device_chat', {device: guest, enabled: false})
    assert.equal(revoke.result, 'device_setup')
    const { label } = await createPictureSession(local)
    const beforePicture = sessionReports()
    const loadedPictures = () => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString()
      .split('Paired Chat image loaded').length
    const openPicture = async () => {
      const beforeOpen = loadedPictures()
      await tapLabel('Image 1')
      await until(() => loadedPictures() > beforeOpen && seeLabel('Close image'),
        'Android decoded and displayed a paired image', 25)
    }
    await tapLabel('Refresh agents')
    await until(() => sessionReports() > beforePicture, 'the Android session list with a Codex image', 15)
    await tapLabel(label)
    await until(() => seeLabel('Image 1'), 'the image-only Android Chat row', 15)
    await openPicture()
    capture('android-native-chat-picture.png')
    await background()
    await foreground('read-only Chat')
    await until(() => seeLabel('Image 1'), 'Android refreshed the image offer after resume', 15)
    assert(!seeLabel('Close image'), 'The prior image viewer survived backgrounding')
    await openPicture()
    await tapLabel('Close image')
    assert(!seeLabel('Close image'), 'Closing the viewer left the image modal open')
    await tapLabel('Back to Agents')
    console.log('Native Android opened the paired image, discarded it in the background, and reopened it from the refreshed Chat.')
    return
  }
  await delay(350)
  capture('android-native-terminal-list.png')
  tap(529, 112)
  await until(() => logHas('Paired project Tasks loaded'), 'the Native phone project Tasks', 15)
  capture('android-native-project-tasks.png')
  assert.equal((await local.call('set_device_project_tasks', {device: guest, enabled: false})).result, 'device_setup')
  await until(() => logHas('Paired project Tasks unavailable'), 'the phone clears revoked project Tasks', 18)
  await delay(350)
  capture('android-native-project-tasks-revoked.png')
  // The test viewer uses the portrait fixture layout at 720 × 1560.
  tap(255, 150)
  await until(() => logHas('Paired Terminal connected'), 'the Native phone Terminal connection', 28)
  await delay(1000)
  capture('android-native-terminal-live.png')
  tap(143, 103)
  await until(() => logHas('Paired Terminal selected a split'), 'Native Android selects the extra shell', 15)
  tap(115, 255)
  type('exit')
  adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  await until(() => logHas('Paired Terminal returned to the primary pane'), 'Native Android closes the exited split', 15)
  await delay(350)
  capture('android-native-terminal-after-exit.png')
  const marker = path.join(share, 'android-probe.txt')
  tap(115, 255)
  adb('shell', "input text 'echo%sANDROID_NATIVE_FIXTURE>>android-probe.txt'")
  adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  await until(() => readFile(marker, 'utf8').catch(() => undefined), 'Native Android terminal input', 12)
  assert.equal((await readFile(marker, 'utf8')).trim(), 'ANDROID_NATIVE_FIXTURE')
  const keyboardLog = adb('logcat', '-d', '--pid=' + pid, '-s', 'gti.InputConnection:D').toString()
  assert(!keyboardLog.includes('ANDROID_NATIVE_FIXTURE'), 'The Android keyboard logged typed terminal input')
  const visibleOutput = 'ANDROID_VISIBLE_OUTPUT'
  tap(115, 255)
  type('echo%s' + visibleOutput)
  adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  await until(async () => {
    const screen = await local.call('screen', {session})
    return screen.data?.frame?.rows.some(row => row.map(cell => cell.text).join('').trim() === visibleOutput)
  }, 'the Android terminal accessibility fixture output', 12)
  await until(() => seeTerminalText(visibleOutput), 'Android accessibility reads the terminal document', 15)
  await background()
  // Let the background terminal lease end so this check exercises reconnect.
  await delay(6500)
  await foreground()
  await tapLabel('Reconnect Terminal')
  await until(() => seeTerminalText(visibleOutput), 'Android accessibility reads the same terminal after HOME', 15)
  assert(!seeLabel(split.data.label ?? 'Terminal 2'), 'Android still hides the exited split after reconnect')
  assert(seeLabel('Select') && seeLabel('Paste'), 'Terminal controls are still available after HOME')
  capture('android-native-terminal-accessible-after-resume.png')
  console.log('Native Android restored accessible output from the same shell after reconnecting. The exited split stayed closed.')
  if (verifyClipboard) {
    // Fill the visible CMD fixture with selectable text at the fixed portrait test dimensions.
    const clipboardMarker = 'TOGLE_CLIPBOARD_FIXTURE'
    await writeFile(path.join(share, 'clipboard-source.txt'), (clipboardMarker + '\r\n').repeat(24))
    tap(115, 255)
    adb('shell', "input text 'type%sclipboard-source.txt'")
    adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
    await until(async () => {
      const screen = await local.call('screen', {session})
      return screen.data?.frame?.rows.some(row => row.map(cell => cell.text).join('').trim() === clipboardMarker)
    }, 'selectable terminal output', 12)
    await tapLabel('Select')
    tap(115, 244)
    capture('android-native-terminal-selection.png')
    await tapLabel('Copy')
    tap(115, 255)
    adb('shell', "input text 'echo%s'")
    await tapLabel('Paste')
    adb('shell', "input text '>>android-clipboard-probe.txt'")
    const pasted = path.join(share, 'android-clipboard-probe.txt')
    await delay(650)
    assert.equal(await readFile(pasted, 'utf8').catch(() => undefined), undefined)
    adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
    await until(() => readFile(pasted, 'utf8').catch(() => undefined), 'pasted Android terminal text', 12)
    assert.equal((await readFile(pasted, 'utf8')).trim(), clipboardMarker)
    console.log('Native Android copied selected terminal output through the system clipboard. Paste waited for Enter.')
  }
  assert.equal((await local.call('set_device_chat', {device: guest, enabled: false})).result, 'device_setup')
  const grantSetup = enabled => local.call('set_device_workspace', {device: guest, view: 'agent_setup', enabled})
  const canSetUp = reply => reply.data.phones.find(phone => phone.device === guest)?.can_start_here
  assert.equal(canSetUp(await local.call('device_setup')), false)
  assert.equal(canSetUp(await grantSetup(true)), true)
  await tapLabel('‹')
  const before = sessionReports()
  await tapLabel('Refresh agents')
  await until(() => sessionReports() > before, 'the refreshed Android agent permissions', 15)
  await tapLabel('New session')
  await until(() => logHas('Paired agent setup loaded'), 'the permitted Android agent inventory', 15)
  capture('android-native-agent-setup.png')
  assert.equal(canSetUp(await grantSetup(false)), false)
  await until(() => logHas('Paired agent setup unavailable'), 'Android clears agent setup after revocation', 18)
  const grantCalendar = enabled => local.call('set_device_workspace', { device: guest, view: 'calendar', enabled })
  assert.equal((await grantCalendar(true)).result, 'device_setup')
  const beforeCalendar = sessionReports()
  await tapLabel('Refresh agents')
  await until(() => sessionReports() > beforeCalendar, 'the refreshed Android calendar permission', 15)
  await tapLabel('Meetings')
  await until(() => logHas('Paired project Meetings loaded'), 'the shared Android calendar', 15)
  await until(() => seeLabel('Fixture planning'), 'the Android calendar event', 15)
  capture('android-native-shared-calendar.png')
  assert(!seeLabel('Ask Geni') && !seeLabel('Start live captions'))
  assert.doesNotMatch(adb('shell', 'dumpsys', 'package', androidFixture).toString(),
    /android\.permission\.RECORD_AUDIO/)
  const meeting = (await local.call('meeting', {id: 1})).data
  assert.equal(meeting.geni_history.at(-1).text, 'Review the test agenda.')
  assert.equal(meeting.share_chat || meeting.device_captions, false)
  const sharing = await local.call('share_meeting_chat', {id: 1, version: meeting.version, share: true})
  assert.equal(sharing.result, 'error')
  assert.match(sharing.data, /available on desktop/)
  if (verifyPreparation) {
    assert.equal(canSetUp(await grantSetup(true)), true)
    const beforePreparation = sessionReports()
    await tapLabel('Refresh agents')
    await until(() => sessionReports() > beforePreparation, 'the Android preparation grant', 18)
    capture('android-native-prepare-meeting.png')
    await tapLabel('Prepare meeting')
    const result = await until(async () => {
      const reply = await local.call('meeting', {id: 1})
      return reply.data?.preparation === preparationText && reply.data
    }, 'Codex to prepare the meeting requested from Android', 22)
    assert.equal(model.calls.length, 1)
    assert.equal(result.share_preparation, false)
    assert.equal(await local.call('share_meeting_preparation', {id: 1, version: result.version, share: true})
      .then(reply => reply.data?.share_preparation), true)
    console.log('Native Android started approved meeting preparation through the named Codex profile. The result stayed private until shared.')
    await tapLabel('Preparation')
    await until(() => seeLabel(preparationText), 'the shared prepared agenda on Android', 15)
  }
  await background()
  await foreground('Meetings')
  await until(() => seeLabel('Fixture planning'), 'the resumed Android accessibility tree with the Calendar event', 15)
  capture('android-native-calendar-after-resume.png')
  await background()
  assert.equal((await grantCalendar(false)).result, 'device_setup')
  await foreground('Agents')
  await until(() => seeLabel('Refresh agents'), 'accessible Android navigation after Calendar revocation', 15)
  assert(!seeLabel('Fixture planning') && !seeLabel('Prepare meeting'),
    'Android must clear revoked Calendar content and controls on resume')
  capture('android-native-calendar-revoked-after-resume.png')
  const thread = await local.call('start_acp', {
    program: process.execPath, args: [path.resolve('native/tests/acp-fixture.cjs')], folder: share,
  })
  assert.equal(thread.result, 'started')
  const chatId = thread.data.id
  await until(async () => (await local.call('codex_chat', {session: chatId})).data.ready,
    'the Android resume Chat fixture')
  const grantChat = enabled => local.call('set_device_chat', {device: guest, enabled})
  assert.equal((await grantChat(true)).result, 'device_setup')
  assert.equal((await local.call('codex_send', {session: chatId, text: 'Check foreground review'})).result, 'queued')
  await until(async () => (await local.call('codex_chat', {session: chatId})).data.pending.length === 1,
    'the Android resume approval fixture')
  const beforeChat = sessionReports()
  await tapLabel('Refresh agents')
  await until(() => sessionReports() > beforeChat, 'the Android session list with the ACP fixture', 15)
  await tapLabel(thread.data.label ?? 'Project terminal')
  await until(() => logHas('Paired Chat loaded'), 'the Android Chat before leaving', 15)
  await until(() => seeLabel('Approve once'), 'the accessible Android command approval before leaving', 15)
  const phoneReply = 'NativePhoneReplyFixture'
  if (verifyChatReceipts) {
    await tapReply()
    type(phoneReply)
    await tapLabel('Send')
    await until(() => seeLabel('Queued') && seeLabel(phoneReply), 'the Android host receipt and queued reply', 15)
    capture('android-native-phone-reply-queued.png')
  }
  capture('android-native-chat-approval-before-resume.png')
  await background()
  assert.equal((await grantChat(false)).result, 'device_setup')
  await foreground('read-only Chat')
  await until(() => seeLabel('Back to Agents'), 'accessible Android Chat after resuming', 15)
  assert(!seeLabel('Approve once') && !seeLabel('Deny') && !seeLabel('Send'),
    'Android must clear the revoked command decision and composer on resume')
  capture('android-native-chat-read-only-after-resume.png')
  assert.equal((await local.call('codex_chat', {session: chatId})).data.pending.length, 1)
  await tapLabel('Back to Agents')
  await until(() => seeLabel('Refresh agents'), 'touch navigation after Android recreated the window', 15)
  if (verifyChatReceipts) {
    const blocked = (await local.call('codex_chat', {session: chatId})).data.pending[0]
    assert.equal((await grantChat(true)).result, 'device_setup')
    const beforeDelivery = sessionReports()
    await tapLabel('Refresh agents')
    await until(() => sessionReports() > beforeDelivery, 'the Android grants before checking delivery', 15)
    await tapLabel(thread.data.label ?? 'Project terminal')
    await until(() => seeLabel('Queued'), 'the queued reply after the grant returns', 15)
    assert.equal((await local.call('codex_decide', {session: chatId, request: blocked.id, allow: true})).result, 'queued')
    await until(() => seeLabel(phoneReply) && !seeLabel('Queued'), 'Android replaces the queued reply with its delivered row', 15)
    capture('android-native-phone-reply-delivered.png')
    console.log('Native Android displayed the host receipt, then replaced the queued reply when the agent received it.')
    await tapLabel('Back to Agents')
    assert.equal((await grantChat(false)).result, 'device_setup')
  }
  assert.equal((await local.call('stop_acp', {session: chatId})).result, 'ok')
  assert.equal((await readFile(marker, 'utf8')).trim(), 'ANDROID_NATIVE_FIXTURE')
  console.log('Native Android paired, closed an exited shell split, returned to the primary pane and typed into the same shared shell.')
  console.log('Native Android displayed project Tasks with its own grant, then cleared them when the host revoked it.')
  console.log('Native Android opened agent setup for the selected Windows host after its own grant was enabled.')
  console.log('Native Android refreshed Calendar access on resume and showed the event only while Calendar access was granted.')
  console.log('Native Android reopened Chat as read-only and cleared a command decision revoked while the app was away.')
  console.log('Native Android restored accessibility labels and accepted touch after recreating its window.')
}

function ipc(endpointPath = socketPath) {
  return new Promise((resolve, reject) => {
    const socket = forwardedPort
      ? net.createConnection(forwardedPort, '127.0.0.1')
      : net.createConnection(endpointPath)
    let result = null
    let stream = Buffer.alloc(0)
    socket.once('error', reject)
    socket.on('data', (part) => {
      stream = Buffer.concat([stream, part])
      if (stream.length < 4 || stream.length < 4 + stream.readUInt32LE()) return
      const bytes = stream.readUInt32LE()
      const body = JSON.parse(stream.subarray(4, 4 + bytes))
      stream = stream.subarray(4 + bytes)
      result?.(body)
      result = null
    })
    socket.once('connect', () => resolve({
      close: () => socket.destroy(),
      call: (action, args = {}) => new Promise((complete, fail) => {
        const timer = setTimeout(() => fail(new Error(`No reply to ${action}`)), 5000)
        result = (response) => { clearTimeout(timer); complete(response) }
        const value = Buffer.from(JSON.stringify({version: 1, action: {action, ...args}}))
        const header = Buffer.alloc(4)
        header.writeUInt32LE(value.length)
        socket.write(Buffer.concat([header, value]))
      }),
    }))
  })
}

async function recoverGroup(recovery, onRecovered) {
  const isolated = path.join(root, 'replacement')
  await mkdir(isolated)
  const name = endpoint + '-replacement'
  const address = windows ? socketPath + '-replacement' : name
  const replacement = spawn(executable, [name, 'serve'], {
    env: { ...env, TOGLE_NATIVE_DEV_DATA: isolated }, windowsHide: true,
    stdio: ['ignore', 'ignore', 'ignore'],
  })
  const closed = new Promise(resolve => {
    replacement.once('exit', resolve)
    replacement.once('error', () => resolve(-1))
  })
  let next
  try {
    next = await until(() => ipc(address).catch(() => undefined), 'replacement host')
    const seen = new Set((await mailboxRows()).map(row => row.ID))
    assert.equal((await next.call('send_device_code', {email})).result, 'device_setup')
    const code = await codeFromMail(seen)
    assert.equal((await next.call('verify_device_code', {email, code})).result, 'device_setup')
    await until(async () => (await next.call('device_setup')).data?.email === email, 'replacement account sign-in')
    assert.equal((await next.call('recover_device_group', {name: 'Replacement fixture computer', recovery})).result, 'device_setup')
    await until(async () => {
      const {data} = await next.call('device_setup')
      if (!data.busy && !data.paired && data.notice) throw new Error(data.notice)
      return data.manager?.online
    }, 'the recovered managing computer')
    const rotated = await next.call('device_recovery_key')
    assert.equal(rotated.result, 'device_recovery_key')
    assert(rotated.data !== recovery, 'Recovery must rotate the key')
    assert.equal((await next.call('device_setup')).data.phones.length, 0)
    if (onRecovered) await onRecovered(next)
    await until(async () => (await next.call('shutdown')).result === 'ok', 'replacement host finishes pairing')
    assert.equal(await closed, 0)
  } finally {
    next?.close()
    if (replacement.exitCode === null) replacement.kill()
    await closed
  }
}

const account = new StudioAccount({ url: settings.accountUrl, publicKey: settings.key, store: storage() })
const legacyTask = {key: 'codex:desktop-fixture', id: 'desktop-fixture', runner: 'codex', agent: 'Codex',
  title: 'Desktop fixture', folder: share, state: 'idle', updatedAt: Date.now(), mine: false,
  line: 'Idle', commandsRunning: false, pending: []}
const tasks = {
  list: async () => [legacyTask],
  phone: {
    detail: async () => ({task: legacyTask, log: []}),
    history: async () => ({entries: [{id: 1, at: Date.now(), kind: 'agent', text: 'Paired desktop fixture'}]}),
    model: async () => null,
    usage: async () => ({kind: 'unavailable', reason: 'unsupported'}),
    limits: () => [],
  },
}
const desktop = new Reach({ courier: settings.relay, kind: 'computer', account, tasks, name: () => 'Fixture manager', store: storage() })
const phone = new PhoneReach({ courier: settings.relay, kind: 'phone', account, name: () => 'Fixture phone', store: storage() })
const env = { ...process.env, TOGLE_NATIVE_DEV_DATA: root, TOGLE_NATIVE_SHARED_FOLDER: share,
  TOGLE_NATIVE_ACCOUNT_URL: settings.accountUrl, TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY: settings.key, TOGLE_NATIVE_RELAY_URL: settings.relay }
delete env.TOGLE_NATIVE_HEADLESS
delete env.TOGLE_NATIVE_UPDATE_GATE
const model = verifyPreparation || verifyChatPictures || verifyChatImageReply ? await preparationModel() : null
const localFixtureHost = () => spawn(executable, [endpoint, 'serve'], {env, windowsHide: true, stdio: ['ignore', 'ignore', 'pipe']})
let host = ssh ? spawn('ssh', [...sshOptions, '-o', 'ExitOnForwardFailure=yes',
  '-L', `127.0.0.1:${forwardedPort}:${endpoint}`, ssh, 'sh -s'
], {windowsHide: true, stdio: ['pipe', 'ignore', 'pipe']})
  : localFixtureHost()
if (ssh) {
  assert.match(settings.key, /^[a-zA-Z0-9_.-]+$/)
  host.stdin.end(`set -eu
fixture='${remoteRoot}'
test -d "$fixture"
trap 'rm -rf -- "$fixture"' EXIT
mkdir "$fixture/shared" "$fixture/outside-share"
base="\${XDG_DATA_HOME:-$HOME/.local/share}/togle-native-dev"
version=$(cat "$base/current")
case "$version" in ''|*[!a-f0-9]*) exit 1 ;; esac
bin="$base/versions/$version/togle-native-host"
export TOGLE_NATIVE_DEV_DATA="$fixture" TOGLE_NATIVE_SHARED_FOLDER="$fixture/shared" TOGLE_NATIVE_HEADLESS=1
export XDG_CONFIG_HOME="$fixture/config"
export TOGLE_NATIVE_ACCOUNT_URL='${settings.accountUrl}' TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY='${settings.key}'
export TOGLE_NATIVE_RELAY_URL='${settings.relay}' TOGLE_NATIVE_TRACE_DEVICES=1
export TOGLE_GHOSTTY_VT="$base/versions/$version/libghostty-vt.so"
timeout 300 "$bin" '${endpoint}' serve
`)
}
function waitForHost(child) {
  if (env.TOGLE_NATIVE_TRACE_DEVICES) child.stderr.pipe(process.stderr, {end: false})
  else child.stderr.resume()
  return new Promise((resolve) => {
    child.once('exit', resolve)
    child.once('error', () => resolve(-1))
  })
}
let exit = waitForHost(host)
let client
try {
  client = await until(async () => {
    const connection = await ipc().catch(() => undefined)
    if (!connection || !ssh) return connection
    if ((await connection.call('host_info').catch(() => undefined))?.result === 'host_info') return connection
    connection.close()
  }, 'isolated Rust host')
  await account.sendCode(email)
  await account.verify(email, await codeFromMail())
  assert((await account.plan())?.reachBeta)
  if (!nativeOwner) {
    await desktop.start()
    await desktop.connectAccount()
    await until(() => desktop.state().connection === 'on', 'local test group')
  }
  const seen = new Set((await mailboxRows()).map((item) => item.ID))
  await delay(1200)
  const issuedCode = await client.call('send_device_code', {email})
  assert.equal(issuedCode.result, 'device_setup', JSON.stringify(issuedCode))
  const code = await codeFromMail(seen)
  await until(async () => (await client.call('device_setup')).data?.busy === false,
    'the Rust host to finish sending its fixture code')
  const verifiedCode = await client.call('verify_device_code', {email, code})
  assert.equal(verifiedCode.result, 'device_setup',
    typeof verifiedCode.data === 'string' ? verifiedCode.data : 'Rust host did not verify the fixture code')
  await until(async () => {
    const reply = await client.call('device_setup')
    assert.equal(reply.result, 'device_setup', JSON.stringify(reply))
    if (reply.data.email === email) return true
    if (!reply.data.busy && reply.data.notice) throw new Error(reply.data.notice)
  }, 'Rust sign-in')
  if (nativeOwner) {
    const state = async () => {
      const result = await client.call('device_setup')
      assert.equal(result.result, 'device_setup', JSON.stringify(result))
      return result.data
    }
    const manage = (operation, fields = {}) => client.call('manage_devices', {request: {operation, ...fields}})
    assert.equal((await client.call('create_device_group', {name: 'Native fixture manager'})).result, 'device_setup')
    await until(async () => {
      const result = await state()
      if (!result.busy && !result.paired && result.notice) throw new Error(result.notice)
      return result.manager?.online
    }, 'Native managing computer')
    if (verifyDesktopChat) {
      const peerEndpoint = endpoint + '-paired-chat'
      const connectComputer = check => withPairedComputer({ root, env, executable, owner: () => client, until,
        ipc, email, mailboxRows, codeFromMail, endpoint: peerEndpoint,
        address: windows ? socketPath + '-paired-chat' : peerEndpoint }, check)
      const restartReceiver = async update => {
        client.close()
        if (host.exitCode === null) host.kill()
        await exit
        await update()
        host = localFixtureHost()
        exit = waitForHost(host)
        client = await until(() => ipc().catch(() => undefined), 'the restarted receiver fixture')
        return client
      }
      await pairedDesktopChat({ root, share, client, connectComputer, restartReceiver, until })
    }
    assert.equal((await manage('invite')).result, 'device_setup')
    const code = await until(async () => (await state()).manager?.invite?.code, 'Native invitation')
    await phone.start()
    await phone.joinInvitation(code)
    const candidate = await until(async () => {
      const info = (await state()).manager?.invite
      return info?.stage === 'review' && info
    }, 'the Native manager reviews the phone')
    assert.equal(candidate.name, 'Fixture phone')
    assert(!(await state()).phones.some(device => device.device === candidate.device))
    assert.equal((await manage('approve', {device: candidate.device})).result, 'device_setup')
    await until(() => phone.state().connection === 'on', 'approval from the Native manager')
    await until(async () => !(await state()).manager?.invite, 'the invitation closes after acknowledgement')
    const paired = (await state()).phones.find(device => device.device === candidate.device)
    assert(paired)
    assert(!paired.chat && !paired.terminal && !paired.calendar)
    assert.equal((await manage('remove', {device: candidate.device})).result, 'device_setup')
    await until(async () => !(await state()).phones.some(device => device.device === candidate.device), 'Native membership revocation')
    await until(() => phone.state().connection !== 'on', 'phone loses its removed membership')
    const app = android ? await androidDevice() : null
    const pairAndroid = async (manager, replacing) => {
      const state = async () => (await manager.call('device_setup')).data
      const manage = (operation, fields = {}) => manager.call('manage_devices', {request: {operation, ...fields}})
      assert.equal((await manage('invite')).result, 'device_setup')
      const code = await until(async () => (await state()).manager?.invite?.code, 'the Android invitation')
      await app.enterInvitation(code, replacing)
      const offer = await until(async () => {
        const entry = (await state()).manager?.invite
        return entry?.stage === 'review' && entry
      }, 'Android appears in the invitation review')
      assert.equal((await manage('approve', {device: offer.device})).result, 'device_setup')
      const member = await until(async () => (await state()).phones.find(row => row.device === offer.device),
        'Android verifies and saves the group')
      await until(async () => !(await state()).manager?.invite, 'the Android pairing acknowledgement')
      assert(!member.chat && !member.terminal && !member.calendar)
    }
    if (app) await pairAndroid(client, false)
    const recovery = await client.call('device_recovery_key')
    assert.equal(recovery.result, 'device_recovery_key')
    await until(async () => (await client.call('shutdown')).result === 'ok', 'idle Rust host shutdown')
    assert.equal(await exit, 0)
    await recoverGroup(recovery.data, app && (async (replacement) => {
      app.tap(555, 112)
      await delay(400)
      app.capture('android-native-replacement-menu.png')
      app.tap(550, 148)
      await delay(400)
      app.capture('android-native-replacement-form.png')
      await pairAndroid(replacement, true)
      console.log('Native Android accepted the reviewed replacement manager with the existing group recovery proof.')
    }))
    console.log('Native Dev created a disposable group, paired the reviewed phone without any grants, removed it and recovered the managing computer with a rotated key.')
  } else {
  await desktop.openInvite()
  assert.equal((await client.call('join_device_group', {invitation: desktop.state().invite.code, name: 'Native fixture computer'})).result, 'device_setup')
  const guest = await until(() => desktop.state().adding?.device, 'managing computer reviews the Rust invitation')
  await desktop.confirmAdd(guest)
  await until(async () => {
    const {data} = await client.call('device_setup')
    return data?.paired && !data.busy
  }, 'Rust pairing saved')
  console.log('The Rust host signed in and saved its approved enrollment.')
  const managerId = desktop.state().me.device
  assert((await client.call('device_setup')).data.hosts.some(host => host.device === managerId))
  async function readDesktop(task, richChat = false) {
    const issued = await client.call('start_device_read', {device: managerId, task,
      ...(richChat ? {rich_chat: true} : {})})
    assert.equal(issued.result, 'device_read_ticket', JSON.stringify(issued))
    const other = await ipc()
    try {
      assert.equal((await other.call('device_read', {ticket: issued.data})).result, 'error')
    } finally {
      other.close()
    }
    return until(async () => {
      const result = await client.call('device_read', {ticket: issued.data})
      if (result.result !== 'device_read_pending') return result
    }, 'scoped desktop read')
  }
  if (!ssh) {
    const catalog = await readDesktop()
    assert.equal(catalog.result, 'device_sessions', JSON.stringify(catalog))
    assert.deepEqual(catalog.data.map(task => task.key), [legacyTask.key])
    const chat = await readDesktop(legacyTask.key)
    assert.equal(chat.result, 'shared_chat', JSON.stringify(chat))
    assert.equal(chat.data.at(-1)?.text, 'Paired desktop fixture')
    const rich = await readDesktop(legacyTask.key, true)
    assert.equal(rich.result, 'paired_chat', JSON.stringify(rich))
    assert.equal(rich.data.messages.at(-1)?.text, 'Paired desktop fixture')
    assert.equal(rich.data.can_send, false)
    console.log('The Rust desktop listed sessions and read Chat on the existing desktop. A second local client could not read either ticket.')
  }

  const shell = async (folder) => {
    const reply = await client.call('start', {program, args: windows ? ['/D'] : [], folder})
    assert.equal(reply.result, 'started', JSON.stringify(reply))
    return reply.data.id
  }
  const sharedSession = await shell(share)
  const privateSession = await shell(privateFolder)
  await desktop.openInvite()
  await phone.start()
  await phone.joinInvitation(desktop.state().invite.code)
  const phoneId = await until(() => desktop.state().adding?.device, 'managing computer reviews fixture phone')
  await desktop.confirmAdd(phoneId)
  await until(() => phone.state().connection === 'on', 'fixture phone connection')
  const report = await until(() => {
    const item = phone.remoteTasks().find((device) => device.device === guest)
    return item?.tasks.some((row) => row.key === String(sharedSession)) && item
  }, 'the old phone receives the scoped Rust host report', 65)
  assert.equal(report.canAct, false)
  assert.deepEqual(report.tasks.map((task) => task.key), [String(sharedSession)])
  const stop = {what: 'stop', task: String(sharedSession)}
  await assert.rejects(phone.act(guest, stop), /only view/)
  const granted = await client.call('set_device_chat', {device: phoneId, enabled: true})
  assert.equal(granted.result, 'device_setup')
  assert.equal(granted.data.phones.find((item) => item.device === phoneId)?.chat, true)
  await phone.wantTasks(guest, {})
  await until(() => phone.remoteTasks().find((device) => device.device === guest)?.canAct, 'new phone Chat grant')
  await assert.rejects(phone.act(guest, stop), /conversation is unavailable/)
  const show = {op: 'open', task: String(sharedSession), size: {cols: 40, rows: 16}, screenCompression: true}
  await assert.rejects(phone.terminalWatch.ask(guest, show), /Terminal access is unavailable/)
  assert.equal((await client.call('set_device_yolo', {device: phoneId, enabled: true})).result, 'error')
  const terminal = await client.call('set_device_terminal', {device: phoneId, enabled: true})
  assert.equal(terminal.data.phones.find((item) => item.device === phoneId)?.terminal, true)
  assert.equal(terminal.data.phones.find((item) => item.device === phoneId)?.yolo, false)
  const yolo = await client.call('set_device_yolo', {device: phoneId, enabled: true})
  assert.equal(yolo.data.phones.find((item) => item.device === phoneId)?.yolo, true)
  await assert.rejects(phone.terminalWatch.ask(guest, {...show, task: String(privateSession)}), /outside the shared folder/)
  const frame = await phone.terminalWatch.ask(guest, show)
  assert.equal(frame.reset, true)
  assert.equal(frame.nativeYolo, undefined, 'a project shell must not be given a Codex approval switch')
  assert.match(frame.lease, /^[\w-]{22}$/)
  const type = {op: 'sync', lease: frame.lease, from: frame.next, sequence: 1,
    input: ssh ? 'echo TOGLE_DEVICE_FIXTURE\r' : 'echo TOGLE_DEVICE_FIXTURE>>device-probe.txt\r'}
  await phone.terminalWatch.ask(guest, type)
  await assert.rejects(phone.terminalWatch.ask(guest, type), /Stale terminal input/)
  if (verifyHostProtocol) {
    const review = await client.call('review_host_update')
    assert.equal(review.result, 'host_update_review')
    const blocker = review.data.blockers.find(item => item.title === `Terminal ${sharedSession}`)
    assert(blocker && blocker.terminal === null, 'An open paired terminal offered a close action')
    const session = (await client.call('list')).data.find(item => item.id === sharedSession)
    const closed = await client.call('stop_update_terminal', {
      host: review.data.host, target: {session: session.id, pid: session.pid},
    })
    assert.equal(closed.result, 'error')
    assert.match(closed.data, /paired device is using/)
    console.log('The update review preserved the terminal held by the paired device.')
    const send = phone.send
    assert.equal(typeof send, 'function')
    phone.send = function (device, note, ...args) {
      const request = device === guest && note.kind === 'terminal-request'
        ? {...note, nativeProtocol: 2} : note
      return send.call(this, device, request, ...args)
    }
    try {
      await assert.rejects(phone.terminalWatch.ask(guest, {
        ...type, sequence: 2, input: 'echo TOGLE_NATIVE_INCOMPATIBLE_FIXTURE\r',
      }, 1800), /disconnected/i)
    } finally {
      phone.send = send
    }
    await phone.terminalWatch.ask(guest, {
      ...type, sequence: 2, input: 'echo TOGLE_NATIVE_COMPATIBLE_FIXTURE\r',
    })
    const terminalOutput = async () => {
      const report = await client.call('read', {session: sharedSession, after: 0})
      return Buffer.from(report.data.bytes).toString()
    }
    await until(async () => (await terminalOutput()).includes('TOGLE_NATIVE_COMPATIBLE_FIXTURE'),
      'the compatible terminal input')
    assert(!(await terminalOutput()).includes('TOGLE_NATIVE_INCOMPATIBLE_FIXTURE'))
    console.log('The Native host blocked incompatible terminal input and kept the same sequence available.')
  }
  if (ssh) {
    await until(async () => {
      const output = await client.call('read', {session: sharedSession, after: 0})
      return Buffer.from(output.data.bytes).toString().split(/\r?\n/).includes('TOGLE_DEVICE_FIXTURE')
    }, 'the granted phone types on the headless shell', 12)
  } else {
    const marker = path.join(share, 'device-probe.txt')
    await until(() => readFile(marker, 'utf8').catch((error) => {
      if (error.code !== 'ENOENT') throw error
    }), 'the granted phone types on the shared shell', 12)
    assert.deepEqual((await readFile(marker, 'utf8')).trim().split(/\r?\n/), ['TOGLE_DEVICE_FIXTURE'])
  }
  const revoked = await client.call('set_device_chat', {device: phoneId, enabled: false})
  assert.equal(revoked.data.phones.find((item) => item.device === phoneId)?.chat, false)
  assert.equal(revoked.data.phones.find((item) => item.device === phoneId)?.yolo, false)
  await assert.rejects(phone.act(guest, stop), /only view/)
  await assert.rejects(phone.terminalWatch.ask(guest, {...type, sequence: 2}), /Terminal access is unavailable/)
  if (android) await androidTerminal(sharedSession, desktop, {native: guest}, client)
  if (verifyChatPictures && !android) await pairedChatPicture(client, guest, phoneId, sharedSession)
  if (!ssh) {
    const opened = await client.call('start_acp', {
      program: process.execPath, args: [path.resolve('native/tests/acp-fixture.cjs')], folder: share,
    })
    assert.equal(opened.result, 'started', JSON.stringify(opened))
    const session = opened.data.id
    const task = String(session)
    await until(async () => (await client.call('codex_chat', {session})).data.ready, 'the shared ACP fixture')
    const reply = {what: 'send-message', task, id: randomUUID().replaceAll('-', '').slice(0, 24),
      createdAt: Date.now(), text: 'Review the project fixture'}
    const repeated = {...reply, id: randomUUID().replaceAll('-', '').slice(0, 24)}
    const receiptQuery = {kind: 'session', task, view: 'chat', native_history: true, native_receipts: true}
    await assert.rejects(phone.act(guest, reply), /only view/)
    await phone.wantTasks(guest, {})
    await until(() => phone.remoteTasks().find(device => device.device === guest)?.tasks
      .some(row => row.key === task && row.canRead), 'the view-only ACP conversation')
    assert.equal((await phone.readPhoneReport(guest, receiptQuery)).receipts, undefined)
    assert.equal((await client.call('set_device_chat', {device: phoneId, enabled: true})).result, 'device_setup')
    await phone.wantTasks(guest, {})
    await until(() => phone.remoteTasks().find(device => device.device === guest)?.tasks
      .some(row => row.key === task && row.canSend), 'the scoped ACP conversation with Chat control')
    assert.equal(await phone.act(guest, reply), 'queued')
    const pending = await until(async () => (await client.call('codex_chat', {session})).data.pending[0], 'the ACP command review')
    assert.equal(await phone.act(guest, repeated), 'queued')
    await assert.rejects(phone.act(guest, repeated), /already received/)
    const report = await phone.readPhoneReport(guest, receiptQuery)
    const first = report.receipts.find(receipt => receipt.id === reply.id)
    assert.equal(first.state, 'delivered')
    assert(report.activity.some(row => row.cursor === first.cursor && row.text === reply.text))
    assert.deepEqual(report.receipts.find(receipt => receipt.id === repeated.id), {
      id: repeated.id, state: 'queued', text: repeated.text,
    })
    const review = report.pending.find(item => item.id === String(pending.id))
    assert.equal(review.command, 'echo ACP fixture')
    const decision = {what: 'allow-once', task, request: review.id, token: review.approval}
    await phone.act(guest, decision)
    await assert.rejects(phone.act(guest, decision), /already resolved|review the current/i)
    await until(async () => {
      const state = (await client.call('codex_chat', {session})).data
      return state.pending.some(request => request.id !== pending.id) && state.messages
        .some(message => message.text.includes('Approved once.'))
    }, 'the first ACP approval and the next queued prompt')
    const latest = await phone.readPhoneReport(guest, receiptQuery)
    assert.equal(latest.history_allowed, true)
    const second = latest.receipts.find(receipt => receipt.id === repeated.id)
    assert.equal(second.state, 'delivered')
    assert.notEqual(second.cursor, first.cursor)
    assert(latest.activity.some(row => row.cursor === second.cursor && row.text === repeated.text))
    const cursor = latest.activity.at(-1).cursor
    assert.match(cursor, /^[a-zA-Z0-9_-]+$/)
    const earlierQuery = {kind: 'session', task, view: 'chat', native_history: true, before: cursor}
    const earlier = await phone.readPhoneReport(guest, earlierQuery)
    assert.equal(earlier.history_allowed, true)
    assert(earlier.activity.some(item => item.text === reply.text))
    assert(!earlier.activity.some(item => item.cursor === cursor))
    assert.equal((await client.call('stop_acp', {session})).result, 'ok')
    assert.equal((await client.call('set_device_chat', {device: phoneId, enabled: false})).result, 'device_setup')
    const revokedHistory = await phone.readPhoneReport(guest, earlierQuery)
    assert.equal(revokedHistory.history_allowed, false)
    assert.equal(revokedHistory.activity.length, 0)
    assert.equal((await phone.readPhoneReport(guest, receiptQuery)).receipts, undefined)
    console.log('The paired phone distinguished two identical prompts by host and agent receipts, rejected a duplicate send, and applied one approval.')
    console.log('The paired phone could page through Chat with its grant and lost history access on revocation.')
  }
  for (const session of [sharedSession, privateSession]) {
    assert.equal((await client.call('acquire', {session})).result, 'acquired')
    assert.equal((await client.call('stop', {session})).result, 'ok')
  }
  await until(async () => (await client.call('shutdown')).result === 'ok', 'idle Rust host shutdown')
  assert.equal(await exit, 0)
  console.log('The legacy phone paired, listed only the shared shell, required a separate Terminal grant to type, rejected a duplicate batch, and lost the open lease when access was revoked.')
  }
} finally {
  model?.server.close()
  desktop.stop()
  await phone.stop()
  client?.close()
  if (host.exitCode === null) host.kill()
  await exit
  assert.equal(path.dirname(root), temp)
  assert(path.basename(root).startsWith('togle-reach-fixture-'))
  await rm(root, {recursive: true, force: true, maxRetries: 20, retryDelay: 150})
}
