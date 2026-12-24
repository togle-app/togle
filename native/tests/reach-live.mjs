// Loopback Dev only. The account email is delivered to the local test mailbox.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash, randomBytes, randomUUID } from 'node:crypto'
import { appendFile, constants, copyFile, mkdtemp, mkdir, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { crc32, deflateSync } from 'node:zlib'
import { devConfig } from '../../scripts/dev-config.mjs'
import { PhoneReach, Reach, StudioAccount } from './old-peers.mjs'
import {removeDeviceKeys} from './device-keys.mjs'
import { checkPairedGoals } from './paired-goals.mjs'
import { checkPairedChecks } from './paired-checks.mjs'
import { checkAssistant } from './paired-assistant.mjs'
import { checkMemory } from './paired-memory.mjs'
import { checkHistory } from './paired-history.mjs'
import { testDesktopScheduleChat, testPhoneScheduleChat } from './schedule-chat.mjs'
import { testAndroidStartTask } from './android-start-task.mjs'
import { checkTerminalBlink } from './android-terminal-blink.mjs'
import { checkLocalTerminal } from './paired-terminal.mjs'
import { testAndroidSchedules, testScheduleShortcuts } from './android-schedules.mjs'
import { testPhoneServiceAgents } from './service-setup.mjs'
import { testAndroidHistory } from './android-history.mjs'
import { checkInboxUpdate } from './paired-inbox.mjs'
import { testAndroidChecks } from './android-checks.mjs'
import { testAndroidMemory } from './android-memory.mjs'
import { pairedDesktopChat, withPairedComputer } from './paired-desktop-chat.mjs'
import { mailboxFixture, checkPairedServices } from './paired-services.mjs'
import { pairedContinuation, savedSession } from './paired-continuation.mjs'
import { reviewServer } from './paired-server.mjs'
import { checkFound, checkFoundOnAndroid, checkFoundOnComputer, checkFoundOnPhone, checkPreviousTasks, madeUpHome } from './found-sessions.mjs'

const settings = devConfig(process.cwd())
assert.equal(settings.accountUrl, 'http://127.0.0.1:55431')
assert.equal(settings.relay, 'ws://127.0.0.1:18787/v1')
const mailbox = 'http://127.0.0.1:55434/api/v1'
const android = process.env.TOGLE_NATIVE_TEST_ANDROID
const androidSerial = process.env.TOGLE_NATIVE_TEST_ANDROID_SERIAL ?? 'emulator-5564'
assert(!android || /^emulator-\d+$/.test(androidSerial), 'Select a disposable Android emulator')
const verifyPersonalTasks = process.env.TOGLE_NATIVE_TEST_PERSONAL_TASKS === '1'
const personalTitle = 'Test local task'
const personalLabel = done => `${personalTitle}, ${done ? 'Done' : 'To do'}, on this phone`
const androidFixture = 'app.togle.native.dev.fixture'
// The phone names its reply box after the agent. Every CLI here is Claude Code.
const replyBox = 'Message Claude Code'
const verifyPreparation = process.env.TOGLE_NATIVE_TEST_PREPARATION === '1'
const calendarOnly = process.env.TOGLE_NATIVE_TEST_CALENDAR_ONLY === '1'
const verifyClipboard = process.env.TOGLE_NATIVE_TEST_CLIPBOARD === '1'
const verifyPairedProtocol = process.env.TOGLE_NATIVE_TEST_PAIRED_PROTOCOL === '1'
const verifyHostProtocol = process.env.TOGLE_NATIVE_TEST_HOST_PROTOCOL === '1'
const verifyChatOnly = process.env.TOGLE_NATIVE_TEST_CHAT_ONLY === '1'
const verifyChatReceipts = verifyChatOnly || process.env.TOGLE_NATIVE_TEST_CHAT_RECEIPTS === '1'
const verifyChatPictures = process.env.TOGLE_NATIVE_TEST_CHAT_PICTURES === '1'
const verifyChatImageReply = process.env.TOGLE_NATIVE_TEST_CHAT_IMAGE_REPLY === '1'
const verifyAgentLaunch = process.env.TOGLE_NATIVE_TEST_AGENT_LAUNCH === '1'
const verifyPhoneAgentTask = process.env.TOGLE_NATIVE_TEST_AGENT_PHONE_TASK === '1'
const verifyTerminalReload = process.env.TOGLE_NATIVE_TEST_TERMINAL_RELOAD === '1'
const verifyTerminalResume = verifyTerminalReload || process.env.TOGLE_NATIVE_TEST_TERMINAL_RESUME === '1'
const verifyDesktopChat = process.env.TOGLE_NATIVE_TEST_DESKTOP_CHAT === '1'
const verifyLocalTerminal = process.env.TOGLE_NATIVE_TEST_LOCAL_TERMINAL === '1'
const verifyDesktopTasks = process.env.TOGLE_NATIVE_TEST_DESKTOP_TASKS === '1'
const verifyGeni = process.env.TOGLE_NATIVE_TEST_GENI === '1'
const desktopScheduleChat = process.env.TOGLE_NATIVE_TEST_SCHEDULE_DESKTOP === '1'
const androidGeni = process.env.TOGLE_NATIVE_TEST_ANDROID_GENI === '1'
const androidSchedules = process.env.TOGLE_NATIVE_TEST_ANDROID_SCHEDULES === '1'
assert(!androidSchedules || (android && !process.env.TOGLE_NATIVE_TEST_SSH && !androidGeni && !verifyPreparation), 'Use LDPlayer and the local print-only fixture')
const goalModel = process.env.TOGLE_NATIVE_TEST_GOAL_MODEL
assert(!verifyPreparation || (android && process.env.TOGLE_NATIVE_CODEX), 'Use LDPlayer and an installed Codex for preparation')
const preparationText = 'Fixture agenda from the approved meeting preparation.'
const ssh = process.env.TOGLE_NATIVE_TEST_SSH
const serverAlias = process.env.TOGLE_NATIVE_TEST_VPS_AGENT
const groupModel = process.env.TOGLE_NATIVE_TEST_VPS_GOAL_MODEL
assert(!groupModel || (serverAlias && path.basename(groupModel)==='geni-goal-fixture'),
  'Use the disposable Linux Geni model for the paired VPS')
assert(!goalModel || ((!ssh && (verifyGeni || verifyDesktopTasks || androidGeni || desktopScheduleChat || serverAlias)) && /^geni-goal-fixture(?:\.exe)?$/.test(path.basename(goalModel))),
  'Only the local disposable Geni goal peer is supported')
const nativeOwner = process.env.TOGLE_NATIVE_TEST_OWNER === '1'
assert(!serverAlias || (nativeOwner && !ssh && !verifyGeni && !verifyDesktopChat && !verifyDesktopTasks && !androidGeni),
  'For the paired VPS check use a disposable Native owner and the watched server alias')
assert(!verifyDesktopTasks || (nativeOwner && !android && !ssh && !verifyDesktopChat && !verifyGeni &&
  !verifyPreparation && !verifyChatPictures && !verifyChatImageReply),
  'Use the disposable Native owner for the standalone paired Computer Tasks check')
assert(!verifyGeni || (nativeOwner && !android && !verifyDesktopChat),
  'Use the disposable Native owner and fixture phone for the no-provider Geni check')
assert(!verifyDesktopChat || (nativeOwner && !android),
  'Use the disposable Native managing computer for paired desktop Chat')
assert(!verifyChatPictures || (!ssh && !(android && nativeOwner)),
  'Use local pairing for Chat pictures')
assert(!verifyChatImageReply || (android && !ssh && !nativeOwner && !verifyChatPictures),
  'Use LDPlayer and the Android image reply fixture alone')
assert(!androidGeni || (android && !ssh && !nativeOwner && !verifyAgentLaunch && !verifyPreparation),
  'Use a separate local Native Android Geni fixture')
assert(!verifyPhoneAgentTask || verifyAgentLaunch, 'Use the Android agent launch fixture for phone task links')
assert(!verifyAgentLaunch || (android && !ssh && !nativeOwner && !verifyChatPictures && !verifyChatImageReply),
  'Use LDPlayer and the Android agent fixture alone')
assert(!verifyTerminalResume || (android && !ssh && !nativeOwner && !verifyChatPictures && !verifyChatImageReply),
  'Use LDPlayer and the Android Terminal resume fixture alone')
assert(!nativeOwner || !ssh, 'Use a disposable local computer for the group owner')
// The program that fills a home folder with made-up accounts and conversations.
const homeBuilder = process.env.TOGLE_NATIVE_TEST_MADE_UP_HOME
assert(!verifyLocalTerminal || (nativeOwner && !android && !ssh && !serverAlias &&
  !verifyDesktopChat && !verifyDesktopTasks && !verifyGeni && !homeBuilder), 'Use the two local terminal hosts alone')
assert(!homeBuilder || (nativeOwner && /^made-up-home(?:\.exe)?$/.test(path.basename(homeBuilder)) && !goalModel &&
  !serverAlias && !verifyGeni && !verifyDesktopChat && !verifyDesktopTasks && !verifyPreparation && !verifyChatPictures),
  'Use the disposable Native owner alone for conversations from outside Togle')
assert(!ssh || /^[a-zA-Z][a-zA-Z0-9.-]{0,63}$/.test(ssh), 'Use a configured SSH host alias')
assert(!(ssh && android), 'Run the headless and LDPlayer fixtures separately')
const run = randomUUID()
const email = `native-${run}@dev.example.com`
const temp = await realpath(os.tmpdir())
assert(!desktopScheduleChat || (!ssh && !android && !nativeOwner && goalModel && !verifyPreparation))
assert(!androidGeni || goalModel,'Pair the test phone with the disposable desktop model only')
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
if (android || verifyDesktopTasks || groupModel) {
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
  if (verifyPreparation || verifyDesktopTasks) {
    meeting.preparation_job = 2
    meeting.preparation_current = true
    meeting.device_preparation = true
    jobs.push({ ...calendar, id: 2, schedule: {
      ...schedule, title: 'Prepare fixture planning', instructions: 'Prepare the fixture planning agenda.',
      profile: verifyPreparation ? 'profile-1' : 'claude:profile-1', repeat: 'once', service: null, meeting: 1,
    } })
  }
  const reports = { 1: { job: 1, updated_at: at, rows: { kind: 'calendar', events: [event], complete: true } } }
  const workspace = {
    format: 1, next_task: 0, tasks: [], next_job: jobs.length, jobs, reports,
    next_meeting: 1, meetings: [meeting],
  }
  if (verifyDesktopTasks || groupModel) mailboxFixture(workspace, share, privateFolder)
  await writeFile(path.join(root,'workspace.json'), JSON.stringify(workspace))
}
if (verifyGeni && !ssh) {
  if (goalModel) {
    const home = path.join(root, 'codex', 'fixture-mail')
    await mkdir(home, {recursive:true})
    await writeFile(path.join(home, 'togle-profile.json'), JSON.stringify({
      provider:'codex', id:'fixture-mail', name:'Inbox update test'
    }), {flag:'wx'})
  }
  const at = Math.trunc(Date.now() / 1000)
  const jobs = [share, privateFolder].map((folder, index) => ({
    id: index + 1, version: 1, enabled: false, latest: null, next_at: null,
    schedule: {
      title: 'Test mailbox', profile: 'fixture-mail', service: 'email', instructions: 'Fixture check',
      folder, time: '09:00', timezone: 'UTC', first_day: '2026-12-21', repeat: 'daily'
    }
  }))
  const reports = Object.fromEntries(jobs.map(({id}) => [id, {
    job: id, updated_at: at, published_run: id, rows: { kind: 'inbox', items: [{
      title: id === 1 ? 'Reviewed project update' : 'Outside the shared project',
      next: 'Review this item', urgent: false, sender: null, due: null,
      draft: id === 1 ? 'Draft for review only' : 'Do not disclose', thread: 'local-thread-reference'
    }] }
  }]))
  await writeFile(path.join(root, 'workspace.json'), JSON.stringify({
    format: 1, next_task: 0, tasks: [], jobs, next_job: jobs.length, reports, bindings: {1: 'first', 2: 'second'}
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
const builtHost = process.env.TOGLE_NATIVE_TEST_HOST ??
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

async function verifyDeliveredImage(session, message, png) {
  const stored = JSON.parse(await readFile(path.join(root, 'terminal-sessions', session + '.json'), 'utf8'))
  const asset = path.join(root, 'attachments', stored.native_images[message.images[0].id])
  assert.deepEqual(stored.messages.find(row => row.id === message.id).images, message.images)
  assert.deepEqual(await readFile(asset), png)
  return asset
}

async function createPictureSession(local, checkDraft) {
  const {session, label, log} = await launchTerminalFixture(local, share, 'Chat picture fixture')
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
  }, 'exact image-only CLI delivery')
  const asset = await verifyDeliveredImage(session, delivered, png)
  await until(async () => (await readFile(log, 'utf8')).includes(asset), 'the CLI receives the exact reviewed file')
  assert.equal((await local.call('codex_send', {session, text: 'After the picture'})).result, 'queued')
  return {session, label, png}
}

async function pairedChatPicture(local, hostId, phoneId, otherSession) {
  const readChat = query => phone.readPhoneReport(hostId, query)
  const grant = enabled => local.call('set_device_chat', {device: phoneId, enabled})
  const {session, png} = await createPictureSession(local, async session => {
    const task = String(session)
    await phone.wantTasks(hostId, {})
    await until(() => phone.remoteTasks().find(device => device.device === hostId)?.tasks
      .some(row => row.key === task && row.canRead), 'the view-only CLI conversation')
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
  await stopFixture(local, session)
  console.log('A paired legacy phone read an image-only CLI message in several chunks and lost the earlier image offer when Chat control was revoked.')
}

// ADB shell may not have file access to /storage/emulated/<secondary user>.
// Let that user's media provider create the image, then remove only its own row.
function stageAndroidPicture(adb, user, file, name, bytes) {
  assert.match(name, /^Togle-Image-[a-f0-9]{8}\.png$/)
  assert.match(user, /^\d+$/)
  const sdk = Number(adb('shell', 'getprop', 'ro.build.version.sdk').toString().trim())
  const target = `/storage/emulated/${user}/Download/${name}`
  const transfer = '/data/local/tmp/togle-picker-' + randomUUID() + '.png'
  const media = 'content://media/external/images/media'
  const clause = sdk >= 29 ? `_display_name='${name}'` : `_data='${target}'`
  const where = `--where "${clause}"`
  const shell = command => adb('shell', command + ' 2>&1').toString().trim()
  const query = () => shell(`content query --user ${user} --uri ${media} --projection _id ${where}`)
  assert.match(query(), /^No result found\.?$/, 'The test picture must be unique in the selected media library')
  const location = sdk >= 29 ? 'relative_path:s:Pictures/' : '_data:s:' + target
  const inserted = shell(`content insert --user ${user} --uri ${media} --bind ${location} --bind _display_name:s:${name} --bind mime_type:s:image/png`)
  assert.equal(inserted, '', 'Could not stage the test picture for the selected Android user')
  const row = query()
  const id = row.match(/^Row: 0 _id=(\d+)$/)?.[1]
  assert(id, 'Could not identify the new image in MediaStore')
  const uri = media + '/' + id
  const remove = () => {
    assert.equal(query(), row, 'The test picture changed while the document picker was open')
    assert.equal(shell(`content delete --user ${user} --uri ${uri} ${where}`), '')
    assert.match(query(), /^No result found\.?$/)
  }
  try {
    adb('push', file, transfer)
    assert.equal(shell(`content write --user ${user} --uri ${uri} < ${transfer}`), '')
    assert.equal(Number(shell(`content read --user ${user} --uri ${uri} | wc -c`)), bytes)
    return remove
  } catch (error) {
    remove()
    throw error
  } finally {
    adb('shell', 'rm', '-f', transfer)
  }
}

async function androidDevice() {
  const adb = (...args) => {
    const run = () => execFileSync(android, ['-s', androidSerial, ...args],
      { windowsHide: true, timeout: 15_000, stdio: ['ignore', 'pipe', 'pipe'] })
    try {
      return run()
    } catch (error) {
      // An in-place APK update can stall the activity manager briefly.
      // Repeat only these reads. An uncertain tap or paste must never run twice.
      const readOnly = args[0] === 'logcat' && args[1] === '-d' ||
        args.length === 3 && args[0] === 'shell' && args[1] === 'am' && args[2] === 'get-current-user'
      if (error.code === 'ETIMEDOUT' && readOnly) return run()
      throw error
    }
  }
  const currentUser = () => adb('shell', 'am', 'get-current-user').toString().trim()
  const user = process.env.TOGLE_NATIVE_TEST_ANDROID_USER ?? currentUser()
  assert.match(user, /^\d+$/)
  assert.equal(currentUser(), user, 'Select the intended LDPlayer user before testing')
  const startApp = () => {
    assert.equal(currentUser(), user, 'The LDPlayer user changed during the test')
    adb('shell', 'am', 'start', '--user', user, '-W', '-n', androidFixture + '/app.togle.devhost.TogleActivity')
  }
  const tap = (x, y) => adb('shell', 'input', 'tap', String(x), String(y))
  const type = value => {
    const foreground = adb('shell', 'dumpsys', 'window', 'windows').toString()
      .split('\n').find(row => row.includes('mCurrentFocus='))
    assert(foreground?.includes(`u${user} ${androidFixture}/`), 'The fixture is no longer in the foreground')
    // Android's input command accepts one argument and expands %s to a
    // space. adb shell can split a multi-word prompt into separate arguments.
    adb('shell', 'input', 'text', value.replaceAll(' ', '%s'))
  }
  const remoteUi = '/data/local/tmp/togle-native-' + run + '.xml'
  const readScreen = packageName => {
    try {
      const dump = adb('shell', 'uiautomator', 'dump', remoteUi).toString()
      if (!dump.includes(`dumped to: ${remoteUi}`)) return []
      return Array.from(adb('shell', 'cat', remoteUi).toString().matchAll(/<node\s+([^>]+)>/g), row => row[1])
        .filter(attributes => !packageName || attributes.includes(`package="${packageName}"`))
    } catch (error) {
      // LDPlayer can terminate uiautomator while the activity recreates its surface.
      if (error.status === 137 && error.stderr?.includes('call killProcess callstack')) return []
      throw error
    } finally {
      adb('shell', 'rm', '-f', remoteUi)
    }
  }
  // Android can fail to read a screen that is changing. An empty answer would
  // also pass every check that something is gone, so read it again first.
  const labels = (packageName = androidFixture) => {
    for (let attempt = 1; attempt < 4; attempt += 1) {
      const nodes = readScreen(packageName)
      if (nodes.length) return nodes
    }
    return readScreen(packageName)
  }
  const named = (attributes, label) => attributes.includes(`text="${label}"`) ||
    attributes.includes(`content-desc="${label}"`)
  const seeLabel = (label) => labels().some(attributes => named(attributes, label))
  const seeSummary = text => labels().some(attributes => attributes.includes(text))
  const countLabel = (label) => labels().filter(attributes => named(attributes, label)).length
  const seeTerminalText = (marker, nodes = labels()) => nodes.some(attributes =>
    attributes.includes('content-desc=""') && attributes.includes('class="android.widget.TextView"')
    && attributes.match(/(?:^|\s)text="([^"]*)"/)?.[1].includes(marker))
  const tapControl = async (description, matches, clickable = true, bottommost = false) => {
    const bounds = await until(() => {
      let lowest
      for (const attributes of labels()) {
        if ((clickable && !attributes.includes('clickable="true"')) || !attributes.includes('enabled="true"') ||
            !matches(attributes)) continue
        const match = attributes.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/)
        if (!match) continue
        const rect = match.slice(1).map(Number)
        if (!bottommost) return rect
        if (!lowest || rect[1] > lowest[1]) lowest = rect
      }
      return lowest
    }, `Android control "${description}"`, 18)
    const [left, top, right, bottom] = bounds
    tap(Math.floor((left + right) / 2), Math.floor((top + bottom) / 2))
  }
  const tapLabel = label => tapControl(label, attributes => named(attributes, label))
  // The review header's back button and the bottom tab both say Tasks.
  const tapTab = label => tapControl(label, attributes => named(attributes, label), true, true)
  const tapEditor = label => tapControl(label, attributes =>
    attributes.includes('class="android.widget.EditText"') && named(attributes, label), false)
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
  assert.match(adb('shell', 'pm', 'path', '--user', user, androidFixture).toString(), /^package:/m,
    'Install the APK built with -Fixture for this test')
  assert.match(adb('shell', 'pm', 'clear', '--user', user, androidFixture).toString(), /Success/)
  startApp()
  const pid = await until(() => {
    try { return adb('shell', 'pidof', androidFixture).toString().trim() }
    catch { return undefined }
  }, 'the Native Android activity', 15)
  assert.match(pid, /^\d+$/)
  const logHas = (message) => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString().includes(message)
  await until(() => logHas('Native workspace loaded'), 'the Native Android sign-in screen')
  await delay(350)
  capture('sign-in.png')
  async function signIn() {
    const previous = new Set((await mailboxRows()).map(row => row.ID))
    await tapEditor('Email address')
    await delay(250)
    for (const part of email.match(/.{1,12}/g)) {
      type(part)
      await delay(230)
    }
    await until(() => labels().some(row => named(row, 'Email address') && row.includes(`text="${email}"`)),
      'the complete Android test email address', 6)
    await tapLabel('Email me a code')
    const code = await codeFromMail(previous)
    await delay(300)
    await tapEditor('Code from the email')
    try { type(code) } catch { throw new Error('Android did not accept the fixture code') }
    await tapLabel('Sign in')
    await until(() => seeLabel('Connect this phone'), 'the signed-in Android pairing screen')
  }
  await signIn()
  if (verifyPersonalTasks) {
    await tapLabel('Tasks on this phone')
    await tapEditor('Add a task')
    type(personalTitle.replaceAll(' ', '%s') + '%s')
    await tapLabel('Add')
    const row = personalLabel(false)
    const completed = personalLabel(true)
    await until(() => seeLabel(row), 'the saved local task')
    capture('personal-tasks.png')
    await tapLabel(row)
    await tapLabel('Mark as done')
    await tapLabel('Resolved, 1 tasks')
    await tapLabel(completed)
    await tapLabel('Reopen task')
    await until(() => seeLabel(row), 'the reopened local task')
    await tapLabel('Togle account')
    await tapLabel('Sign out')
    await until(() => seeLabel('Sign in to Togle Dev'), 'Android returned to sign-in after signing out')
    assert(!seeLabel(row), 'Signed-out view does not show personal tasks')
    await signIn()
    await tapLabel('Tasks on this phone')
    await until(() => seeLabel(row), 'personal task restored after signing in again')
    await tapLabel('Connect this phone')
    console.log('Android created, completed, and reopened a local task without project access, then restored it after sign-out and sign-in.')
  }
  async function enterInvitation(invite, replacing = false) {
    assert.match(invite, /^togle-pair:v2:[a-zA-Z0-9_.:-]+$/)
    await until(() => seeLabel(replacing ? 'Reconnect this phone' : 'Connect this phone'),
      'the Android invitation screen')
    await tapLabel('Paste invitation')
    await tapEditor('Pairing invitation')
    // Let LDPlayer finish switching focus before typing into the masked field.
    await delay(300)
    try {
      for (const part of invite.match(/.{1,20}/g)) {
        type(part)
        await delay(180)
      }
    } catch { throw new Error('Android did not accept the fixture invitation') }
    await tapLabel('Use invitation')
    await until(() => seeLabel('Approve this phone on your computer when prompted.'),
      'the Android pairing confirmation')
  }
  const sessionControl = label => attributes => attributes.includes(label + ' on ')
  const seeSession = label => labels().some(sessionControl(label))
  const tapControlForSession = label => tapControl(label, sessionControl(label))
  const isMeeting = row => ['text', 'content-desc'].some(key => row.includes(key + '="Fixture planning, '))
  const seeMeeting = () => labels().some(isMeeting)
  const openMeeting = () => tapControl('Fixture planning', isMeeting)
  return {labels, named, adb, user, seeMeeting, openMeeting, tapEditor, startApp, pid, tap, tapLabel, tapTab, tapReply, tapControlForSession, seeSession, seeLabel, countLabel, seeTerminalText, seeSummary, type, capture, logHas,
    enterInvitation, systemBounds, tapSystemLabel}
}

async function androidTerminal(session, manager, ids, local) {
  const split = !androidSchedules && !calendarOnly && !verifyChatOnly && !androidGeni && !verifyAgentLaunch && !verifyChatPictures && !verifyChatImageReply && await local.call('open_shell', {parent: session})
  if (split) assert.equal(split.result, 'started', JSON.stringify(split))
  const profile = await local.call('save_profile', {provider: androidSchedules ? 'claude' : 'codex', name: 'Project task fixture'})
  assert.equal(profile.result, 'profile', JSON.stringify(profile))
  if (verifyPreparation) {
    assert.equal(profile.data.id, 'profile-1')
    const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')))
    execFileSync('git', ['init', '--quiet', '--template=', share], {env, windowsHide: true})
    await writeFile(path.join(root, 'codex', profile.data.id, 'config.toml'), [
      'model = "gpt-5.1-codex"', 'model_provider = "meeting_fixture"',
      'check_for_update_on_startup = false', 'analytics.enabled = false', 'feedback.enabled = false',
      'projects.' + JSON.stringify(share) + '.trust_level = "trusted"',
      'approval_policy = "never"', 'sandbox_mode = "read-only"',
      '[model_providers.meeting_fixture]', 'name = "Native fixture"', 'wire_api = "responses"',
      'supports_websockets = false', 'request_max_retries = 0', 'stream_max_retries = 0',
      `base_url = "http://127.0.0.1:${model.server.address().port}/v1"`, '',
    ].join('\n'))
  }
  const schedule = await local.call('save_scheduled_job', {schedule: {
    title: 'Check native project build', instructions: 'Inspect the isolated fixture',
    profile: androidSchedules ? 'claude:' + profile.data.id : profile.data.id, folder: share, first_day: new Date(Date.now() + 86400_000).toISOString().slice(0, 10),
    timezone: 'UTC', time: '09:00', repeat: 'daily',
  }})
  assert.equal(schedule.result, 'scheduled_job', JSON.stringify(schedule))
  const {labels, named, adb, user, seeMeeting, openMeeting, tapEditor, startApp, pid, tap, tapLabel, tapTab, tapReply, tapControlForSession, seeSession, seeLabel, countLabel, seeTerminalText, seeSummary, type, capture, logHas,
    enterInvitation, systemBounds, tapSystemLabel} = await androidDevice()
  const reloadState = (command = 'togle-reload') => adb('shell', 'dumpsys', 'activity',
    androidFixture + '/app.togle.devhost.TogleActivity', command).toString()
  const restartDevView = async () => {
    const before = adb('shell', 'pidof', androidFixture).toString().trim()
    await until(() => reloadState().includes('TogleDevReload=ready'), 'the view to be idle before Dev reload', 16)
    assert.match(reloadState('togle-prepare-reload'), /TogleDevReload=ready/)
    assert.equal(adb('shell', 'am', 'get-current-user').toString().trim(), user)
    adb('shell', 'am', 'force-stop', '--user', user, androidFixture)
    startApp()
    const next = await until(() => {
      try { return adb('shell', 'pidof', androidFixture).toString().trim() }
      catch { return undefined }
    }, 'the replacement Dev process', 15)
    assert.match(next, /^\d+$/)
    assert.notEqual(next, before)
    return next
  }
  const refreshAgents = async () => { await tapLabel('Devices'); await tapLabel('Refresh agents') }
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
    startApp()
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
  const nativeComputer = 'Native fixture computer'
  const fixtureManager = 'Fixture manager'
  const firstComputer = index === 0 ? nativeComputer : fixtureManager
  await tapLabel('Agents')
  if (verifyPairedProtocol) {
    assert.equal(choices.length, 2)
    const send = manager.send
    assert.equal(typeof send, 'function')
    manager.send = function (device, note, ...args) {
      const response = device === guest && note.kind === 'tasks' ? {...note, nativeProtocol: 2} : note
      return send.call(this, device, response, ...args)
    }
    try {
      if (firstComputer !== fixtureManager) {
        await tapLabel('Devices')
        await tapLabel(fixtureManager)
      }
      await refreshAgents()
      await until(() => seeLabel('Update required'), 'an incompatible paired host notice on Android')
      assert(!seeLabel('Desktop fixture'), 'Android showed sessions from the incompatible host')
      console.log('Native Android showed Update required for an incompatible paired host.')
    } finally {
      manager.send = send
    }
  }
  if (verifyPairedProtocol || index > 0) {
    await tapLabel('Devices')
    await tapLabel(nativeComputer)
  }
  await refreshAgents()
  await until(() => logHas('Paired session list loaded'), 'the Native phone session list', 28)
  if (androidSchedules) {
    assert.equal(env.TOGLE_NATIVE_CLAUDE, path.join(root, windows ? 'terminal-fixture.exe' : 'terminal-fixture'))
    const home = path.join(root, 'claude', profile.data.id)
    try {
      assert.equal(env.TOGLE_NATIVE_CODEX,env.TOGLE_NATIVE_CLAUDE)
      if (process.env.TOGLE_NATIVE_TEST_ANDROID_START_TASK === '1') {
        return await testAndroidStartTask({
          local, guest, profile: profile.data, home, share, until, tapLabel, tapEditor, type, capture,
          labels, named, seeLabel, stopFixture, reloadState, restartDevView,
        })
      }
      return await testAndroidSchedules({local, guest, root, home, schedule: schedule.data, until, tapLabel, tapEditor, type, capture, labels, named})
    } catch (error) {
      capture('android-native-schedule-missed.png')
      throw error
    }
  }
  const grantSetup = enabled => local.call('set_device_workspace', {device: guest, view: 'agent_setup', enabled})
  const canSetUp = reply => reply.data.phones.find(phone => phone.device === guest)?.can_start_here
  async function checkCalendar() {
    const grantCalendar = enabled => local.call('set_device_workspace', { device: guest, view: 'calendar', enabled })
    assert.equal((await grantCalendar(true)).result, 'device_setup')
    const beforeCalendar = sessionReports()
    await refreshAgents()
    await until(() => sessionReports() > beforeCalendar, 'the refreshed Android calendar permission', 15)
    await tapLabel('Meetings')
    await until(() => logHas('Paired project Meetings loaded'), 'the shared Android calendar', 15)
    await until(seeMeeting, 'the Android calendar event', 15)
    capture('android-native-shared-calendar.png')
    await tapLabel('Next week')
    await until(() => !seeMeeting() && seeLabel('No meetings on the selected dates.'), 'a week without the event', 12)
    await tapLabel('All dates')
    await until(seeMeeting, 'the full shared agenda', 12)
    await tapLabel('Manage calendars')
    await until(() => seeLabel('Fixture calendar'), 'the available shared calendar', 10)
    await tapLabel('Fixture calendar')
    await tapLabel('Back to Meetings')
    await until(() => !seeMeeting() && seeLabel('Show a calendar to see its meetings.'), 'the filtered shared calendar', 10)
    await tapLabel('Calendars')
    await tapLabel('Fixture calendar')
    await tapLabel('Back to Meetings')
    await tapLabel('Search meetings')
    await tapEditor('Meeting, calendar or brief')
    type('AbsentTest')
    await until(() => seeLabel('No matching meetings.'), 'a query excludes the event', 10)
    await tapLabel('Close search')
    await openMeeting()
    await until(() => seeLabel('Fixture planning'), 'the meeting detail', 10)
    capture('android-native-meeting-detail.png')
    assert(!seeLabel('Prepare meeting') && !seeLabel('Update preparation'))
    console.log('LDPlayer navigated weeks, calendars and search and opened the shared meeting without preparation access.')
    assert(countLabel('Ask Geni') <= 1,
      'Calendar access does not add a meeting-specific Ask Geni action')
    assert(!seeLabel('Ask Geni about this meeting'))
    assert(!labels().some(row => /captions/i.test(row)), 'live meetings stay on the desktop')
    assert.doesNotMatch(adb('shell', 'dumpsys', 'package', androidFixture).toString(),
      /android\.permission\.RECORD_AUDIO/)
    const meeting = (await local.call('meeting', {id: 1})).data
    assert.equal(meeting.geni_history.at(-1).text, 'Review the test agenda.')
    assert.equal(meeting.share_chat || meeting.device_captions, false)
    const sharing = await local.call('share_meeting_chat', {id: 1, version: meeting.version, share: true})
    assert.equal(sharing.result, 'error')
    assert.match(sharing.data, /available on desktop/)
    if (verifyPreparation) {
      assert.equal(meeting.device_preparation, false, 'old grants cannot identify a reviewed CLI setup')
      const access = await local.call('allow_device_preparation', {id: 1, version: meeting.version, allow: true})
      assert.equal(access.result, 'meeting', JSON.stringify(access))
      assert.equal(canSetUp(await grantSetup(true)), true)
      await tapLabel('Agents')
      const originalAgents = (await local.call('list')).data.map(row => row.id)
      const beforePreparation = sessionReports()
      await refreshAgents()
      await until(() => sessionReports() > beforePreparation, 'the Android preparation grant', 18)
      await tapLabel('Meetings')
      await openMeeting()
      // This event already has a shared brief. A transient empty Android
      // hierarchy during a refresh must never select a different action.
      await until(() => seeLabel('Update preparation'), 'the granted preparation action', 18)
      capture('android-native-prepare-meeting.png')
      await tapLabel('Update preparation')
      await until(() => logHas('Paired meeting preparation requested'), 'the preparation control to issue its request', 5)
      let lastState
      const result = await until(async () => {
        assert(!logHas('Paired meeting preparation declined'), 'Host declined the preparation request')
        assert(!logHas('Paired meeting preparation unavailable'), 'Meeting sources unavailable on this phone')
        const state = (await local.call('scheduled_jobs')).data.jobs.find(job => job.id === 2).latest?.state
        if (state !== lastState) {
          console.log('Android meeting preparation job', state, 'local model requests', model.calls.length)
          lastState = state
        }
        const reply = await local.call('meeting', {id: 1})
        return reply.data?.preparation === preparationText && reply.data
      }, 'Codex to prepare the meeting requested from Android', 25).catch(error => {
        capture('android-native-meeting-pending.png')
        throw error
      })
      assert.equal(model.calls.length, 1)
      assert.match(JSON.stringify(model.calls[0]), /Prepare the fixture planning agenda/)
      assert.deepEqual((await local.call('list')).data.map(row => row.id), originalAgents)
      const preparationJob = (await local.call('scheduled_jobs')).data.jobs.find(job => job.id === 2)
      assert.equal(preparationJob.latest.state, 'finished')
      assert(!preparationJob.latest.session)
      assert.equal(result.share_preparation, false)
      await until(() => {
        const nodes = labels()
        return nodes.some(a => named(a, 'Preparation is ready for review on ' + nativeComputer + '.')) &&
          nodes.some(a => named(a, 'Prepare again')) && !nodes.some(a => named(a, preparationText))
      }, 'the private draft status', 18)
        .catch(error => {
          capture('android-native-draft-status.png')
          throw error
        })
      assert(!seeLabel(preparationText), 'Private meeting preparation must not appear on the phone')
      capture('android-native-preparation-private.png')
      assert.equal(await local.call('share_meeting_preparation', {id: 1, version: result.version, share: true})
        .then(reply => reply.data?.share_preparation), true)
      console.log('Native Android started approved meeting preparation through the named Codex profile. The result stayed private until shared.')
      await until(() => {
        const nodes = labels()
        return nodes.some(a => named(a, preparationText)) && nodes.some(a => named(a, 'Update preparation')) &&
          !nodes.some(a => named(a, 'Prepare again'))
      }, 'the shared prepared agenda on Android', 18)
      capture('android-native-preparation-shared.png')
    }
    await background()
    await foreground('Meetings')
    await until(seeMeeting, 'the resumed Android accessibility tree with the Calendar event', 15)
    capture('android-native-calendar-after-resume.png')
    await background()
    assert.equal((await grantCalendar(false)).result, 'device_setup')
    await foreground('Agents')
    await until(() => seeLabel('Devices'), 'accessible Android navigation after Calendar revocation', 15)
    assert(!seeMeeting() && !seeLabel('Fixture planning') && !seeLabel('Prepare meeting') && !seeLabel('Update preparation'),
      'Android must clear revoked Calendar content and controls on resume')
    capture('android-native-calendar-revoked-after-resume.png')
  }
  const terminalLine = (text) => {
    assert.match(text, /^[a-zA-Z0-9_.%> -]+$/)
    tap(115, 420)
    adb('shell', `input text '${text}'`)
    adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  }
  if (androidGeni) {
    const permit = async enabled => {
      const changed = await local.call('set_device_geni', {device:guest, enabled})
      assert.equal(changed.result, 'device_setup')
      assert.equal(changed.data.phones.find(row => row.device === guest)?.geni, enabled)
    }
    // The phone sends each question to the desktop's isolated model. The
    // open agent below is an independent print-only terminal fixture.
    const chosen = await local.call('use_geni_profile', {profile:profile.data.id})
    assert.equal(chosen.result, 'geni_connection', JSON.stringify(chosen))
    await permit(true)
    const {session: master, log, label} = await launchTerminalFixture(local, share, 'Geni activity fixture')
    const shell = await local.call('open_shell', {parent:master})
    assert.equal(shell.result, 'started')
    // The page names the agent below the title.
    const openUpdate = 'Open session ' + label.replace(/ · Claude Code$/, '')
    const ask = async (command, name = 'Geni') => {
      await until(() => seeLabel(`Ask ${name} a question`), 'the phone Geni composer', 35)
      await tapEditor(`Ask ${name} a question`)
      type(command)
      await until(() => labels().some(attributes =>
        attributes.includes('class="android.widget.EditText"') && named(attributes, command)),
        'the exact draft in the Geni composer', 12)
      if (command === '/activity') capture('android-native-geni-composer.png')
      await tapLabel(`Send to ${name}`)
      if (command === '/activity') {
        await delay(650)
        capture('android-native-geni-sent.png')
      }
    }
    // A row of the list above the composer opens its page without a question.
    const openShortcut = async row => {
      await until(() => seeLabel('Ask Geni a question'), 'the phone Geni composer', 35)
      await tapEditor('Ask Geni a question')
      type(row.split(',')[0])
      await until(() => seeLabel(row), `the shortcut "${row}"`, 35)
      await tapLabel(row)
    }
    const goal = async () => {
      const reply = await local.call('geni_goal', {context:chosen.data.context,command:{op:'view'}})
      assert.equal(reply.result,'geni_goal',JSON.stringify(reply))
      return reply.data.view
    }
    const checkDraft = async () => {
      const text = 'PRIVATEQUESTION'
      const before = (await local.call('list')).data.map(({id,pid}) => [id,pid])
      await tapEditor('Ask Geni a question')
      type(text)
      await until(() => seeSummary(text), 'an unsent private question')
      await tapLabel('Geni runs on ' + nativeComputer + ', Computer · Codex · ChatGPT account, change Geni host')
      await until(() => seeSummary('Changing hosts clears unsent drafts.') && seeLabel('Back to Geni'),
        'the warning before switching desktops')
      assert(!seeSummary(text))
      capture('android-native-geni-desktops.png')
      await tapLabel('Back to Geni')
      await until(() => seeSummary(text) && seeLabel('Ask Geni a question'), 'the draft on the same desktop')
      const changed = await local.call('use_geni_profile',{profile:profile.data.id})
      assert.equal(changed.result,'geni_connection')
      assert.notEqual(changed.data.context,chosen.data.context)
      await until(() => seeLabel('Review draft'), 'a private draft after a connection change', 24)
      assert(!seeSummary(text) && !seeLabel('Ask Geni a question') && !seeLabel('Use draft here'))
      assert.match(reloadState(), /TogleDevIssue=geni/)
      await tapLabel('Review draft')
      await until(() => seeLabel('Use draft here') && seeSummary(text), 'the local review')
      assert(!seeLabel('Send to Geni'))
      capture('android-native-geni-draft.png')
      await tapLabel('Use draft here')
      await until(() => seeLabel('Ask Geni a question') && seeSummary(text), 'an explicit restore without sending')
      await permit(false)
      await until(() => seeLabel('Phone access is off') && seeLabel('Review draft'), 'the grant was withdrawn', 28)
      assert(!seeSummary(text) && !seeLabel('Ask Geni a question'))
      await tapLabel('Review draft')
      await until(() => seeSummary(text) && seeLabel('Discard draft'), 'an offline local draft')
      await tapLabel('Check again')
      await until(() => seeLabel('Phone access is off') && seeSummary(text), 'the local review survives a repeat denial')
      assert(!seeLabel('Use draft here') && !seeLabel('Send to Geni'))
      await permit(true)
      // The phone also checks by itself, so the button may already be gone.
      const regranted = () => seeLabel('Review draft') && seeSummary('Computer · Codex · ChatGPT account')
      const next = await until(() => {
        if (regranted()) return 'ready'
        if (labels().some(row => named(row, 'Check again') && row.includes('enabled="true"'))) return 'check'
      }, 'the returned access or a way to check it')
      if (next === 'check') await tapLabel('Check again').catch(error => { if (!regranted()) throw error })
      await until(regranted, 'a regrant needs a fresh review')
      assert(!seeSummary(text))
      await tapLabel('Discard draft')
      await until(() => seeLabel('Ask Geni a question') && !seeSummary(text), 'the cleared editor')
      await until(() => /TogleDevReload=ready/.test(reloadState()), 'the discarded draft releases Dev reload')
      assert.deepEqual((await local.call('list')).data.map(({id,pid}) => [id,pid]),before)
      assert.deepEqual((await readFile(log,'utf8')).trim().split(/\r?\n/).slice(3),[])
      await assert.rejects(readFile(path.join(root,'goal-models.jsonl')), {code:'ENOENT'})
      console.log('The phone kept its draft on Back and required a new review on account and permission changes. Discard released Dev reload without sending.')
    }
    const testGoal = async () => {
      await openShortcut('/goal, Set a goal')
      await tapEditor('What should the agents accomplish?')
      type('Check%sactivity')
      await until(() => seeLabel('1 of 12 selected'), 'the matching agent suggested by its title', 16)
      assert.match(reloadState(), /TogleDevReload=busy/)
      capture('android-native-goal-editor.png')
      await tapLabel('Save goal')
      const active = await until(async () => {
        const view = await goal()
        return view.title === 'Check activity' && view
      }, 'goal saved by the phone', 15)
      assert.deepEqual(active.linked.map(row => row.session), [master])
      assert.equal(active.sessions.length,1)
      assert.equal(active.sessions[0].state,'waiting')
      await until(() => seeLabel('Review blocker'), 'the live goal blocker', 16)
      capture('android-native-goal-card.png')
      await tapLabel('1 session')
      await until(() => seeLabel('Linked sessions'), 'the list of linked agents', 12)
      await tapLabel('Back to Ask Geni')
      await tapLabel('Review blocker')
    }
    const testSkills = async () => {
      const library = async command => {
        const reply = await local.call('geni_skills', {command})
        assert.equal(reply.result, 'geni_skills')
        return reply.data
      }
      const list = async () => (await library({op:'list'})).skills
      assert.deepEqual(await list(), [])
      await openShortcut('/skills, My skills')
      await tapLabel('New skill')
      await tapEditor('Name')
      type('Phone%sskill')
      await tapEditor('Instructions')
      type('Check%sprogress')
      await until(() => reloadState().includes('TogleDevReload=busy'), 'the unsaved skill prevents a Dev reload', 10)
      capture('android-native-skill-create.png')
      await tapLabel('Save skill')
      const [first] = await until(async () => {
        const rows = await list()
        return rows.length === 1 && rows
      }, 'phone-created skill on the desktop', 15)
      assert.equal(first.key, 'phone-skill')
      assert.equal(first.at.version, 1)
      const original = await library({op:'read', at:first.at})
      assert.equal(original.skill.instructions, 'Check progress')
      await tapLabel('Edit /phone-skill')
      await until(() => seeLabel('Edit skill'), 'phone editing a saved skill', 10)
      await tapEditor('Instructions')
      type('now')
      const newer = await library({op:'save', at:first.at, skill:{...original.skill, instructions:'Get updates for {input}'}})
      const next = newer.skills[0].at
      assert.deepEqual(next, {...first.at, version:2})
      await tapLabel('Save skill')
      await until(() => seeSummary('That skill changed.') && seeLabel('Edit skill'), 'the phone keeps an out-of-date draft', 16)
      assert.match(reloadState(), /TogleDevReload=busy/)
      assert.deepEqual(await list(), newer.skills)
      await tapLabel('Back to skills')
      await tapLabel('Back to Ask Geni')
      await tapEditor('Ask Geni a question')
      type('/hone')
      await until(() => seeLabel('/phone-skill, Phone skill'), 'the saved skill by a partial name', 12)
      await tapLabel('/phone-skill, Phone skill')
      await until(() => seeLabel('Send to Geni'), 'the chosen skill in the composer', 12)
      await tapLabel('Send to Geni')
      await until(() => seeSummary('Add a detail after /phone-skill.'), 'prompt for the missing detail', 12)
      capture('android-native-skill-argument.png')
      await tapEditor('Ask Geni a question')
      adb('shell', 'input', 'keyevent', 'KEYCODE_MOVE_END')
      adb('shell', 'input', 'keyevent', ...Array(14).fill('KEYCODE_DEL'))
      await openShortcut('/skills, My skills')
      await tapLabel('Edit /phone-skill')
      await tapEditor('Name')
      type('2')
      await tapLabel('Save skill')
      const [edited] = await until(async () => {
        const rows = await list()
        return rows[0]?.at.version === 3 && rows
      }, 'the edit acknowledged on both devices', 15)
      assert.equal(edited.at.id, first.at.id)
      assert.equal(edited.needs_input, true)
      await tapLabel('Edit /phone-skill')
      await tapLabel('Delete skill')
      await tapLabel('Keep')
      assert.deepEqual(await list(), [edited])
      await tapLabel('Delete skill')
      await tapLabel('Confirm delete')
      await until(async () => (await list()).length === 0, 'the confirmed removal on the host', 15)
      await tapLabel('Back to Ask Geni')
      console.log('LDPlayer created and edited a shared skill, kept a stale draft, required its argument and confirmed deletion.')
    }
    try {
      if (process.env.TOGLE_NATIVE_TEST_ANDROID_HISTORY === '1') {
        assert(goalModel,'The history check requires the disposable model')
        try {
          return await testAndroidHistory({local,guest,folder:share,root,context:chosen.data.context,tapEditor,tapLabel,type,until,
            ask,openShortcut,seeLabel,seeSummary,capture,reloadState})
        } catch (error) {
          capture('android-native-geni-history-missed.png')
          throw error
        }
      }
      if (process.env.TOGLE_NATIVE_TEST_ANDROID_CHECKS === '1') {
        return await testAndroidChecks({local, guest, master, shell:shell.data, root, grantSetup, ask, openShortcut,
          tapLabel, tapEditor, adb, type, until, seeSummary, seeLabel, capture, stopFixture, reloadState})
      }
      if (process.env.TOGLE_NATIVE_TEST_SCHEDULE_CHAT === '1') {
        try {
          return await testPhoneScheduleChat({local,guest,folder:share,root,context:chosen.data.context,
            until,ask,tapLabel:tapTab,seeLabel,seeSummary,labels,named,capture})
        } catch (error) {
          capture('android-native-schedule-chat-missed.png')
          throw error
        }
      }
      await tapLabel('Ask Geni')
      await until(() => seeLabel('Choose skill'), 'the phone Geni shortcut control', 35)
      if (process.env.TOGLE_NATIVE_TEST_SERVICE_AGENTS === '1') {
        assert(goalModel, 'Use the disposable model with LDPlayer for Geni service setup')
        try {
          return await testPhoneServiceAgents({local,guest,root,folder:share,ask,until,tapLabel,tapTab,
            seeLabel,seeSummary,labels,named,capture,nativeComputer})
        } catch (error) {
          capture('android-native-service-missed.png')
          throw error
        }
      }
      if (process.env.TOGLE_NATIVE_TEST_SCHEDULE_SHORTCUTS === '1') {
        try {
          return await testScheduleShortcuts({local,guest,ask,tapLabel,tapEditor,type,until,labels,named,capture,reloadState})
        } catch (error) {
          capture('android-native-schedule-shortcut-missed.png')
          throw error
        }
      }
      if (process.env.TOGLE_NATIVE_TEST_ANDROID_MEMORY === '1') {
        try {
          return await testAndroidMemory({local,root,context:chosen.data.context,ask,openShortcut,tapEditor,tapLabel,type,until,
            seeLabel,seeSummary,capture,reloadState,end:()=>adb('shell','input','keyevent','KEYCODE_MOVE_END')})
        } catch (error) {
          capture('android-native-geni-memory-missed.png')
          throw error
        }
      }
      if (process.env.TOGLE_NATIVE_TEST_ANDROID_DRAFT === '1') {
        try {
          return await checkDraft()
        } catch (error) {
          capture('android-native-geni-draft-missed.png')
          throw error
        }
      }
      await tapLabel('Choose skill')
      await until(() => seeLabel('/updates, Get updates') && seeLabel('Close skills'), 'local shortcuts in the shared composer', 14)
      capture('android-native-geni-shortcuts.png')
      await tapLabel('Close skills')
      await until(() => !seeLabel('/updates, Get updates') && seeLabel('Choose skill'), 'the empty draft after closing shortcuts', 10)
      try {
        await testSkills()
      } catch (error) {
        capture('android-native-skill-missed.png')
        throw error
      }
      await ask('/activity')
      await until(() => seeSummary('AI report · 0 working · 0 waiting for you · 1 idle'), 'the desktop model activity reply', 26)
      const workspace = (await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).map(JSON.parse)
      assert.equal(workspace.at(-1).view,'paired project')
      assert.equal(workspace.at(-1).activity.jobs.enabled,1)
      assert(seeSummary('Computer · Codex · ChatGPT account'))
      capture('android-native-geni-activity.png')
      try {
        await ask('Get updates from idle agents')
        // Count rows in the exact same accessibility snapshot as the
        // header. A second dump may observe the next screen refresh.
        const visibleUpdates = await until(() => {
          const snapshot = labels()
          const has = label => snapshot.some(attributes => named(attributes,label))
          if (has('Latest updates') && has('Recent · 1') && has(openUpdate)) return snapshot
        }, 'one master in Latest updates independent of the shell and schedule', 16)
        assert.equal(visibleUpdates.filter(attributes => named(attributes,openUpdate)).length, 1)
        capture('android-native-agent-updates.png')
        await tapEditor('Find sessions')
        type('NoSuchProject')
        await until(() => seeLabel('No matching sessions are available.') && !seeLabel(openUpdate),
          'the private filter hides all sessions', 12)
        await tapLabel('Back to Ask Geni')
      } catch (error) {
        capture('android-native-agent-updates-missed.png')
        throw error
      }
      await ask('/inbox')
      await until(() => seeLabel('See your updates in one place') && seeLabel('Set up email with Geni'),
        'an Inbox no device shares offers setup', 18)
      capture('android-native-inbox-unshared.png')
      await tapTab('Ask Geni')
      await ask('/scheduled')
      await until(() => seeLabel('Check native project build') && seeSummary('Device · '), 'the selected desktop’s schedule', 28)
      capture('android-native-geni-schedule.png')
      await tapLabel('Filter tasks')
      await tapLabel('Paused')
      await until(() => seeLabel('No matching schedules.') && seeLabel('Clear filter · Paused') &&
        !seeLabel('Check native project build'), 'an active schedule stays out of Paused', 16)
      await tapLabel('Filter tasks')
      await tapLabel('Active')
      await until(() => seeLabel('Check native project build') && seeLabel('Clear filter · Active'),
        'a single tap restores the active schedule', 16)
      await tapLabel('Clear filter · Active')
      await until(() => seeSummary('Device · ') && !seeLabel('Clear filter · Active'),
        'removing a status keeps the selected device', 16)
      await tapLabel('Ask Geni')
      await ask('/agents')
      await until(() => seeLabel('Devices') && seeSession(label), 'the same desktop’s agent in Agents', 28)
      assert.deepEqual((await readFile(log, 'utf8')).trimEnd().split(/\r?\n/).slice(3), [])
      const live = async () => (await local.call('list')).data
        .filter(row => !row.ended && (row.id === master || row.parent === master)).map(row => [row.id, row.pid])
      const original = await live()
      assert.equal(original.length, 2)
      const notices = async () => (await local.call('attention')).data.filter(row => row.id.session === master)
      const trace = async () => (await readFile(log, 'utf8')).trimEnd().split(/\r?\n/).slice(3)
      await tapControlForSession(label)
      await until(() => seeLabel('Terminal 2') && seeLabel('Paste'), 'the original CLI and its shell', 20)
      terminalLine('trust')
      await until(() => seeTerminalText('Do you trust this folder?'), 'a decision in the master terminal', 15)
      const first = await until(async () => (await notices()).find(item => item.unread), 'the unread desktop notice', 10)
      await tapLabel('Stop typing')
      await tapLabel('Terminal 2')
      await until(() => seeLabel('Close terminal') && !seeTerminalText('Do you trust this folder?'), 'the separate shell selected', 14)
      await tapTab('Agents')
      await refreshAgents()
      await until(() => seeSession(label) && seeSummary('Waiting'), 'the waiting CLI in Agents', 18)
      capture('android-native-waiting-badges.png')
      await tapTab('Ask Geni')
      await until(() => seeSummary('Review, Claude Code is waiting, '), 'the master’s live notice in Geni', 25)
      await until(async () => (await notices()).some(item => !item.unread && item.id.request === first.id.request),
        'reading the notice on the phone also clears its desktop unread count', 18)
      assert.deepEqual(await trace(), ['trust'], 'seeing the notice must not answer or send input')
      capture('android-native-geni-review.png')
      try {
        await testGoal()
      } catch (error) {
        capture('android-native-goal-missed.png')
        throw error
      }
      try {
        await until(() => seeTerminalText('Do you trust this folder?') && seeLabel('Terminal 2') && !seeLabel('Close terminal'),
          'Review focuses the matching CLI even with a previously selected shell', 22)
      } catch (error) {
        capture('android-native-geni-review-missed.png')
        throw error
      }
      assert.deepEqual(await live(), original)
      assert.deepEqual(await trace(), ['trust'])
      terminalLine('yes')
      await until(async () => (await trace())[1] === 'confirmation yes' && (await notices()).length === 0, 'the person resolved the notice in Terminal', 14)
      await tapLabel('Stop typing')
      await tapTab('Ask Geni')
      await until(() => seeLabel('Ask Geni a question') && !seeSummary('is waiting'), 'the resolved notice disappeared', 24)
      await until(() => seeSummary('Check the results before finishing.'), 'the goal waits for human verification after the CLI is idle', 18)
      try {
        await tapLabel('1 session')
        await until(() => seeLabel('Linked sessions') && seeLabel(openUpdate), 'the linked idle CLI', 15)
        await tapLabel(openUpdate)
        await until(() => seeLabel('Terminal 2') && !seeLabel('Close terminal') && !seeLabel('Linked sessions'),
          'the idle goal opens the master directly', 20)
        await tapLabel('Terminal 2')
        await until(() => seeLabel('Close terminal'), 'the additional terminal selected again', 12)
        await tapTab('Ask Geni')
        await ask('/updates')
        await until(() => seeLabel('Latest updates') && seeLabel(openUpdate), 'the idle master in the shared report', 15)
        await tapLabel(openUpdate)
        await until(() => seeLabel('Terminal 2') && !seeLabel('Close terminal') && !seeLabel('Latest updates'),
          'Latest updates overrides only this device’s selected shell', 20)
        assert.deepEqual(await trace(), ['trust','confirmation yes'])
        assert.deepEqual(await live(), original)
        await tapTab('Ask Geni')
        await until(() => seeSummary('Check the results before finishing.'), 'the saved goal after opening the session', 18)
        console.log('LDPlayer filtered live agent updates and opened the original idle CLI over its shell without sending input.')
      } catch (error) {
        capture('android-native-goal-open-missed.png')
        throw error
      }
      const reviewed = 'Review the pricing page. Check mobile.'
      const expected = ['trust','confirmation yes']
      if (goalModel) {
        try {
          const beforeChoice = await goal()
          await ask('/models')
          await until(() => seeLabel('Chat model') && seeLabel('Planning') && seeLabel('Automatic'),
            'the active connection’s chat models', 20)
          assert(!seeLabel('fixture-hidden') && !seeLabel('Duplicate'))
          capture('android-native-chat-models.png')
          await tapLabel('Planning')
          await until(() => seeLabel(`Geni runs on ${nativeComputer}, Computer · fixture-plan, change Geni host`) && seeLabel('Plan next steps'), 'the saved model on the chosen Geni host', 17)
          const selected = (await local.call('geni_connection')).data
          assert.equal(selected.chat_model.id,'fixture-plan')
          assert.equal(selected.profile,chosen.data.profile)
          assert.equal(selected.context,chosen.data.context)
          assert.equal((await goal()).at,beforeChoice.at)
          assert.deepEqual(await live(),original)
          assert.deepEqual(await trace(),expected)
          const originalDraft = await local.call('codex_draft',{session:master,text:'Private desktop draft',version:0})
          assert.equal(originalDraft.result,'draft')
          await tapLabel('Plan next steps')
          await until(() => seeLabel('Check the pricing layout.') && seeLabel('Send to agent'), 'the proposed next step', 22)
          assert.equal(countLabel('Send to agent'),1)
          assert.deepEqual(await trace(),expected)
          const sent = await readFile(path.join(root,'goal-requests.jsonl'),'utf8')
          assert(!/Private desktop draft|\/activity|\/scheduled|\/inbox|\/agents/.test(sent))
          assert.equal(JSON.parse((await readFile(path.join(root,'goal-models.jsonl'),'utf8')).trim()), 'fixture-plan')
          const request = JSON.parse(sent.trim())
          assert.equal(request.sessions.length,1)
          assert.equal(request.goal,'Check activity')
          assert.equal(request.sessions[0].state,'Idle')
          await tapEditor('Message to agent')
          adb('shell','input','keyevent','KEYCODE_MOVE_END')
          type('%sCheck%smobile.')
          await until(() => reloadState().includes('TogleDevReload=busy'), 'an edited message prevents a Dev reload',10)
          const draftStatus = reloadState()
          assert.match(draftStatus,/TogleDevIssue=goal/)
          assert(!draftStatus.includes(reviewed))
          capture('android-native-goal-review.png')
          await tapLabel('Back to Ask Geni')
          await until(() => seeLabel('Review plan') && reloadState().includes('TogleDevIssue=goal'), 'the edited message stays protected on the Geni home page', 16)
          await tapLabel('Review plan')
          await until(() => seeLabel('Reset message') && seeSummary('Check mobile.'), 'the same reviewed text after navigation', 12)
          // Another device can edit the goal while this phone reviews a message.
          const beforeChange = await goal()
          const changed = await local.call('geni_goal', {
            context: chosen.data.context,
            command: {op:'save',at:beforeChange.at,title:'Check activity on mobile',sources:beforeChange.linked},
          })
          assert.equal(changed.result, 'geni_goal')
          assert.notEqual(changed.data.view.at, beforeChange.at)
          await until(() => seeLabel('Copy edit') && seeSummary('Check mobile.') && !seeLabel('Send to agent'),
            'the updated goal leaves a copy-only edit without a send action', 24)
          assert.match(reloadState(), /TogleDevIssue=goal/)
          assert.deepEqual(await trace(), expected)
          capture('android-native-goal-recovered.png')
          await tapLabel('Back to Ask Geni')
          await tapLabel('Review edits')
          await tapLabel('Discard edits')
          await tapLabel('Keep edits')
          await until(() => {
            const controls = labels()
            assert(!controls.some(row => named(row, 'Send to agent')))
            return controls.some(row => named(row, 'Copy edit')) &&
              controls.some(row => named(row, 'Discard edits')) &&
              controls.some(row => row.includes('Check mobile.')) &&
              !controls.some(row => named(row, 'Confirm discard'))
          }, 'Keep edits returns to the same copy-only review', 12)
          assert.match(reloadState(), /TogleDevIssue=goal/)
          assert.deepEqual(await trace(), expected)
          await tapLabel('Discard edits')
          await tapLabel('Confirm discard')
          await until(() => seeLabel('Plan next steps') && !seeLabel('Review edits'), 'the updated goal', 16)
          assert.deepEqual(await trace(), expected)
          await tapLabel('Plan next steps')
          await until(() => seeLabel('Send to agent') && !seeSummary('Check mobile.'), 'a fresh unedited suggestion', 22)
          await tapEditor('Message to agent')
          adb('shell','input','keyevent','KEYCODE_MOVE_END')
          type('%sCheck%smobile.')
          await until(() => seeLabel('Reset message') && seeSummary('Check mobile.'), 'a new explicit review', 12)
          console.log('A desktop goal edit retired the phone’s authorization, preserved edited text and sent nothing.')
          await tapLabel('Send to agent')
          await until(async () => (await trace())[3] === reviewed && seeSummary('Sent to '),'the edited handoff reaches the waiting master',20)
          expected.push('Geni · on your behalf', reviewed)
          assert.deepEqual(await trace(),expected)
          const chat = await local.call('codex_chat',{session:master})
          assert.equal(chat.data.draft.text,'Private desktop draft')
          await tapLabel('Back to Ask Geni')
          console.log('The LDPlayer plan excluded earlier Geni messages and local drafts. Editing blocked reload until one approved send reached the original master.')
          await ask('/models')
          await until(() => seeLabel('Planning') && seeLabel('Automatic'), 'the saved chat preference', 18)
          capture('android-native-chat-model-selected.png')
          await tapLabel('Automatic')
          await until(() => seeSummary('Computer · Codex · ChatGPT account') && seeLabel('Edit goal'), 'the connection default', 18)
          assert.equal((await local.call('geni_connection')).data.chat_model.id,null)
          assert.deepEqual(await live(), original)
          assert.deepEqual(await trace(), expected)
          console.log('LDPlayer used the selected model for planning and reset to Automatic. The agent, its shell and the profile were unchanged.')
        } catch (error) {
          capture('android-native-goal-review-missed.png')
          throw error
        }
      }
      await tapLabel('Edit goal')
      await tapLabel('Clear goal')
      await tapLabel('Confirm clear')
      await until(async () => !(await goal()).title && !seeLabel('Current goal'), 'the shared goal clears while the agent stays open', 18)
      assert.deepEqual(await live(), original)
      console.log('LDPlayer saved a goal for the master, opened the exact waiting terminal over its shell and cleared the goal without ending either session.')
      await terminalInput(local, master, 'trust')
      const next = await until(async () => (await notices()).find(item => item.unread), 'a new unread request on the same CLI', 12)
      assert.notEqual(next.id.request, first.id.request)
      await until(() => seeSummary('is waiting'), 'the second request while the phone stays on Geni', 25)
      await until(async () => (await notices()).some(item => !item.unread && item.id.request === next.id.request), 'the next request is read independently', 15)
      assert.deepEqual(await live(), original)
      assert.deepEqual(await trace(), [...expected,'trust'])
      await tapTab('Agents')
      await permit(false)
      await tapTab('Ask Geni')
      await until(() => seeLabel('Phone access is off'), 'Geni closes the conversation after revocation', 28)
      assert(!seeSummary('AI report') && !seeLabel('Ask Geni a question') && !seeSummary('is waiting'))
      assert.deepEqual(await trace(), [...expected,'trust'])
      console.log('Phone Geni counted one master and one schedule, honored Inbox access and opened the selected computer’s pages.')
      console.log('Geni read both requests independently, opened the master over the selected shell without sending input and withdrew the notice on revocation.')
    } finally {
      await stopFixture(local, shell.data.id)
      await stopFixture(local, master)
    }
    return
  }
  if (calendarOnly) return checkCalendar()
  const reloadSplit = async splitOutput => {
    await until(() => reloadState().includes('TogleDevReload=ready'), 'an idle terminal is ready for a Dev update', 15)
    await tapLabel('Select')
    await until(() => reloadState().includes('TogleDevReload=busy'), 'the terminal selection blocks reload', 5)
    await tapLabel('Cancel')
    await until(() => reloadState().includes('TogleDevReload=ready'), 'the finished selection releases the reload guard', 7)
    const next = await restartDevView()
    await until(() => adb('logcat', '-d', '--pid=' + next, '-s', 'TogleNative').toString()
      .includes('Paired Terminal restored a split') && seeTerminalText(splitOutput), 'Dev restores the selected terminal', 38)
    return next
  }
  if (verifyAgentLaunch) {
    const name = 'Phone CLI'
    const saved = await local.call('save_profile', {provider: 'claude', name})
    assert.equal(saved.result, 'profile')
    const home = path.join(root, 'claude', saved.data.id)
    const project = path.join(home, 'projects', 'mobile-test')
    const sessionId = randomUUID()
    await mkdir(project, {recursive:true})
    await writeFile(path.join(project, sessionId + '.jsonl'), JSON.stringify({
      sessionId, type:'assistant', timestamp: new Date(Date.now() - 3000).toISOString(),
      message:{id:'msg_mobile', model:'fixture', usage:{input_tokens:9700, output_tokens:2300}},
    }) + '\n')
    const permit = async (view, enabled) => {
      const reply = await local.call('set_device_workspace', {device: guest, view, enabled})
      assert.equal(reply.result, 'device_setup')
      return reply.data.phones.find(phone => phone.device === guest)
    }
    await tapLabel('Agent usage')
    const privateLabel = 'This device isn’t sharing agent usage.'
    await until(() => seeLabel(privateLabel), 'private usage before sharing')
    assert(!seeLabel('12,000 tokens'))
    assert.equal((await permit('agent_usage', true)).agent_usage, true)
    await refreshAgents()
    await until(() => seeLabel('12,000 tokens'), 'the shared Android total', 32)
    await tapLabel('By agent')
    await until(() => seeLabel('1 device') && countLabel('12,000 tokens') === 2, 'the phone provider summary', 15)
    capture('android-native-shared-usage.png')
    assert.equal((await permit('agent_usage', false)).agent_usage, false)
    await until(() => !seeLabel('12,000 tokens') && seeLabel(privateLabel), 'Android usage revocation', 30)
    await tapLabel('Agent usage')
    console.log('The paired phone displayed the granted seven-day usage and cleared it after revocation.')
    const list = async () => (await local.call('list')).data
    const initial = new Set((await list()).map(row => row.id))
    assert.equal((await permit('agent_setup', true)).can_start_here, true)
    await refreshAgents()
    await tapLabel('New session on this device')
    await tapLabel('Claude Code')
    await until(() => seeLabel('Open ' + name + ' in Terminal'), 'the paired profile in the phone agent picker')
    capture('android-native-profile-choice.png')
    await tapLabel('Open ' + name + ' in Terminal')
    const started = await until(async () => (await list()).find(row => row.cli?.id === saved.data.id
      && row.cli.provider === 'claude'), 'a new Claude CLI process from Android', 20).catch(error => {
        capture('android-native-agent-launch-failed.png')
        throw error
      })
    const filename = path.join(home, 'fixture-' + started.pid + '.txt')
    const trace = async () => (await readFile(filename, 'utf8')).trimEnd().split(/\r?\n/)
    await until(async () => {
      const screen = await local.call('screen', {session: started.id})
      return screen.data?.frame?.rows.some(row =>
        row.map(cell => cell.text).join('').includes('Terminal ready CLAUDE_CONFIG_DIR PID ' + started.pid))
    }, 'the exact CLI process to draw its first prompt on the host', 12)
    await until(() => seeTerminalText('CLAUDE_CONFIG_DIR') && seeLabel('Paste'), 'the first CLI prompt in the phone Terminal', 28)
    const [cwd, variable, args] = await trace()
    assert.equal(await realpath(cwd), await realpath(share))
    assert.equal(variable, 'CLAUDE_CONFIG_DIR')
    assert.match(args, /^--session-id [0-9a-f-]{36}$/)
    assert.deepEqual((await list()).filter(row => !initial.has(row.id)).map(row => row.id), [started.id])
    capture('android-native-agent-terminal.png')
    const cliPermissions = async () => {
      await tapLabel('YOLO off')
      await until(() => seeLabel('YOLO mode') && seeSummary('handles permission requests in its own terminal'),
        'a direct CLI explains where permission prompts are handled', 15)
      assert(!seeLabel('Enable YOLO'))
      await tapLabel('Done')
      await until(() => !seeLabel('YOLO mode'), 'the permission explanation closed', 12)
      assert.deepEqual((await trace()).slice(3), [], 'viewing the permission explanation must not type into the CLI')
    }
    await cliPermissions()
    assert(!seeLabel('Open task'), 'an unlinked session must not open a different task')
    await tapLabel('Session details')
    await until(() => seeLabel('Make task') && seeLabel('Done'), 'Make task for an unlinked agent', 12)
    await tapLabel('Done')
    await until(() => !seeLabel('Done') && seeLabel('Add terminal'), 'the unlinked master after details', 12)
    const linkedTitle = verifyPhoneAgentTask ? started.label : 'Review the mobile CLI launch'
    if (!verifyPhoneAgentTask) {
      const task = await local.call('save_task', {title:linkedTitle, done:false, notes:'Keep these notes on the host'})
      assert.equal(task.result,'task')
      const linked = await local.call('link_task_session', {
        task:task.data.id, version:task.data.version, links_version:task.data.links_version, session:started.id, linked:true,
      })
      assert.equal(linked.result,'task')
    }
    const shells = async () => (await list()).filter(row => row.parent === started.id && !row.ended)
    const checkMaster = async () => {
      const opened = (await list()).filter(row => !initial.has(row.id) && !row.ended)
      assert.deepEqual(opened.filter(row => !row.parent).map(row => [row.id, row.pid]), [[started.id, started.pid]])
      assert(opened.every(row => row.id === started.id || (row.parent === started.id && !row.cli && !row.sign_in)))
      assert.deepEqual((await trace()).slice(3), [], 'No shell text reached the agent')
    }
    await until(() => seeLabel('Add terminal'), 'the host to offer a split on the master', 15)
    assert(!seeLabel('Close terminal'))
    await tapLabel('Add terminal')
    const child = await until(async () => (await shells())[0], 'the first phone-created terminal', 12)
    assert.equal(await realpath(child.folder), await realpath(share))
    await until(() => seeLabel('Close terminal') && seeLabel('Terminal 2'), 'the focused second tab', 16)
    await checkMaster()
    await tapLabel('Add terminal')
    await until(async () => (await shells()).length === 2 && seeLabel('Terminal 3') && seeLabel('Close terminal'),
      'a sibling shell created while a split is selected', 18)
    await checkMaster()
    capture('android-native-agent-three-terminals.png')
    await tapLabel('Session details')
    await until(() => seeLabel('Done') && seeLabel('Terminal 3'), 'session details for the selected shell', 12)
    capture('android-native-agent-details.png')
    await tapLabel('Done')
    await until(() => seeLabel('Close terminal') && !seeLabel('Done'), 'the active tab when details close', 12)
    await checkMaster()
    // A narrow Windows prompt can wrap exactly after "echo ", displaying the
    // marker alone twice. Verify execution via an append-only fixture file,
    // then display that file in just the selected shell.
    const markerFile = async file => (await readFile(path.join(share, file), 'utf8').catch(() => ''))
      .replaceAll('\0', '').match(/TOGLE(?:SECOND|AFTER)/g) ?? []
    const writeMarker = async (marker, file) => {
      terminalLine('echo ' + marker + ' >> ' + file)
      await until(async () => (await markerFile(file)).length > 0, 'the selected terminal executed ' + marker, 12)
      terminalLine((windows ? 'type ' : 'cat ') + file)
    }
    await writeMarker('TOGLESECOND', 'first-pane.txt')
    await until(() => seeTerminalText('TOGLESECOND'), 'the second extra shell receives its input', 12)
    const checkAccount = !verifyPhoneAgentTask && !verifyTerminalReload
    // The provider appears as a separate badge on the phone. Keep the full
    // session label above for the linked task, which has no such badge.
    const agentLabel = checkAccount ? 'Check export layout' : name
    assert.equal(started.label.replace(/ · Claude Code$/, ''), name)
    if (checkAccount) {
      const {version} = (await local.call('agent_groups')).data
      const changed = await local.call('change_agent_groups', {
        version, change:{kind:'title', session:started.id, name:agentLabel},
      })
      assert.equal(changed.result, 'agent_groups')
    }
    await tapLabel('Back to Agents')
    await refreshAgents()
    await until(() => seeSession(agentLabel), 'the original agent in its device card', 20)
    capture('android-native-device-agent.png')
    await tapLabel('By priority')
    await until(() => seeLabel('By device') && seeSession(agentLabel), 'the same item in priority order', 15)
    capture('android-native-priority-agent.png')
    await checkMaster()
    await tapLabel('By device')
    await until(() => seeLabel('By priority') && seeSession(agentLabel), 'the same item in device order', 15)
    await tapControlForSession(agentLabel)
    if (checkAccount) {
      await until(() => seeSummary('Claude Code · Phone CLI'), 'the original nickname beside the new title', 16)
      capture('android-native-renamed-agent.png')
    }
    await until(() => seeTerminalText('TOGLESECOND') && seeLabel('Close terminal'),
      'the selected tab on reopening the original agent', 22)
    await checkMaster()
    const linkedPids = (await shells()).map(row => [row.id, row.pid])
    if (verifyPhoneAgentTask) {
      await tapLabel('Session details')
      await until(() => seeLabel('Make task') && seeLabel('Terminal 3'), 'Make task on the selected sibling shell', 12)
      await tapLabel('Make task')
    } else {
      await tapLabel('Open task')
    }
    await until(() => seeLabel(linkedTitle) && seeLabel('Open agent'), 'the matching task and the link back to the CLI', 26)
    if (verifyPhoneAgentTask) {
      assert(seeLabel('Task options'), 'the local task keeps its editing controls')
      assert(!(await local.call('tasks')).data.some(row => row.sessions.includes(started.id)))
      console.log('Make task on Terminal 3 saved a local task tied to the master without modifying the host.')
    }
    assert(!seeLabel('Keep these notes on the host'))
    capture('android-native-linked-task.png')
    await until(() => seeLabel(replyBox) && seeLabel('Back to Tasks'), 'the linked task conversation', 20)
    capture('android-native-task-conversation.png')
    if (verifyPhoneAgentTask) {
      await tapLabel('Mark as done')
      await until(() => seeLabel('Reopen task'), 'completion stays in the linked review', 10)
      await tapLabel('Reopen task')
      await until(() => seeLabel('Mark as done') && seeLabel('Open agent'), 'the same linked task reopened', 12)
      await checkMaster()
    }
    if (verifyTerminalReload) {
      await restartDevView()
      await until(() => seeLabel(linkedTitle) && seeLabel('Open agent'), 'the reviewed task after a fresh Dev authorization check', 35)
      assert.deepEqual((await shells()).map(row => [row.id,row.pid]), linkedPids)
      await checkMaster()
      capture('android-native-linked-task-reloaded.png')
    }
    if (verifyPhoneAgentTask) {
      await until(() => seeLabel(replyBox), 'the restored task composer', 18)
      await tapReply()
      type('UNSENTNOTE')
      await until(() => seeSummary('UNSENTNOTE'), 'a task reply draft on the master', 12)
    } else {
      assert.equal((await local.call('set_device_project_tasks', {device:guest,enabled:false})).result,'device_setup')
      await until(() => !seeLabel(linkedTitle) && !seeLabel('Open agent') && !seeLabel(replyBox),
        'revocation clears both the task and its conversation', 30)
      assert.equal((await local.call('set_device_project_tasks', {device:guest,enabled:true})).result,'device_setup')
      await tapLabel('Agents')
      await refreshAgents()
      await until(() => seeSession(agentLabel), 'the same session after restoring access', 18)
      await tapControlForSession(agentLabel)
      await until(() => seeLabel('Open task') && seeTerminalText('TOGLESECOND'), 'the restored task on the same shell', 25)
      await tapLabel('Open task')
      await until(() => seeLabel(linkedTitle) && seeLabel(replyBox), 'the freshly authorized task conversation', 24)
      console.log('Revoking project Tasks cleared the linked review and composer. A new grant reopened the same agent.')
    }
    await tapLabel('Open agent')
    await until(() => seeTerminalText('TOGLESECOND') && seeLabel('Close terminal') && seeLabel('Terminal 3'),
      'opening the linked agent restores the original third tab', 30)
    assert.deepEqual((await shells()).map(row => [row.id, row.pid]), linkedPids)
    await checkMaster()
    if (verifyPhoneAgentTask) {
      await until(() => seeLabel('Open task'), 'the newly created task on its original terminal', 15)
      await tapLabel('Session details')
      await until(() => seeLabel('Open task') && seeLabel('Done'), 'the task already exists', 12)
      assert(!seeLabel('Make task'), 'the same agent never offers a duplicate phone task')
      await tapLabel('Done')
      await until(() => !seeLabel('Done') && seeLabel('Close terminal'), 'the third shell after session details', 12)
    }
    console.log('The task link kept the original CLI, both shells and the selected third tab.')
    if (verifyTerminalReload) {
      const liveIds = async () => (await shells()).map(row => [row.id, row.pid])
      const before = await liveIds()
      await reloadSplit('TOGLESECOND')
      await until(() => seeLabel('Close terminal') && seeLabel('Terminal 3'), 'the selected third pane after dev reload', 18)
      assert.deepEqual(await liveIds(), before)
      await checkMaster()
      await writeMarker('TOGLEAFTER', 'after-pane.txt')
      await until(() => seeTerminalText('TOGLEAFTER'), 'the original second shell accepts new input after reload', 12)
      assert.deepEqual(await markerFile('first-pane.txt'), ['TOGLESECOND'])
      assert.deepEqual(await markerFile('after-pane.txt'), ['TOGLEAFTER'])
      for (const row of await shells()) {
        const {data} = await local.call('screen', {session: row.id})
        const lines = data.frame.rows.map(cells => cells.map(cell => cell.text).join('').trim())
        for (const marker of ['TOGLESECOND', 'TOGLEAFTER']) {
          assert.equal(lines.some(line => line.includes(marker)), row.id !== child.id, marker + ' reached the wrong shell')
        }
      }
      await tapLabel('Stop typing')
      await until(() => seeLabel('Terminal 3'), 'the selected shell tabs after hiding the keyboard', 12)
      capture('android-native-agent-dev-reload.png')
      console.log('The reloaded phone kept the original agent and both shells, with input confined to the selected tab.')
    }
    await tapTab('Tasks')
    await until(() => seeLabel(linkedTitle) && seeLabel('Open agent'), 'Tasks follows the current shell to the master task', 22)
    await tapTab('Tasks')
    await until(() => seeLabel('Scheduled') && !seeLabel('Open agent'), 'a second Tasks tap returns to the list', 14)
    if (verifyPhoneAgentTask) {
      const readyRow = linkedTitle + ', Ready for review, on this phone'
      await until(() => seeLabel(readyRow), 'the linked phone task showing its current master status', 18)
      capture('android-native-task-feed.png')
      await tapLabel('Filter tasks')
      await until(() => seeLabel('All statuses') && seeLabel('Working'), 'the task status filters', 12)
      capture('android-native-task-filters.png')
      await tapLabel('Working')
      await until(() => seeLabel('No matching tasks.') && !seeLabel('All statuses') && !seeLabel(readyRow),
        'a single tap applies Working and closes the sheet', 16)
      await tapLabel('Filter tasks')
      await until(() => seeLabel('All statuses') && seeLabel('Ready for review'), 'ready choice after reopening', 12)
      capture('android-native-task-choices.png')
      await tapLabel('Ready for review')
      const statusChip = 'Clear filter · Ready for review'
      const projectChip = 'Project · shared'
      try {
        await until(() => {
          const rows = labels()
          return [readyRow, statusChip].every(label => rows.some(row => named(row, label)))
        }, 'the idle agent after changing status', 16)
      } finally {
        capture('android-native-task-status.png')
      }
      await tapLabel('Filter tasks')
      await until(() => seeLabel('All projects') && seeLabel('shared'), 'project tags from the folder name', 10)
      await tapLabel('shared')
      await until(() => seeLabel(readyRow) && seeLabel(statusChip) && seeLabel(projectChip),
        'the matching project and status', 18)
      capture('android-native-task-filtered.png')
      await tapLabel(projectChip)
      await until(() => seeLabel(readyRow) && seeLabel(statusChip) && !seeLabel(projectChip),
        'removing a project keeps the status', 16)
      await tapLabel('Filter tasks')
      await tapLabel('Cancel')
      await until(() => seeLabel(readyRow) && seeLabel(statusChip), 'cancel leaves the selection intact', 14)
      await tapLabel(statusChip)
      await until(() => seeLabel(readyRow) && !seeLabel(statusChip), 'the unfiltered list', 14)
      await checkMaster()
      console.log('The phone filtered a linked task by status and project without sending input or opening another agent.')
    }
    await tapTab('Agents')
    await until(() => seeSession(agentLabel), 'the original item in Agents', 20)
    await tapControlForSession(agentLabel)
    await until(() => seeTerminalText('TOGLESECOND') && seeLabel('Terminal 3'), 'the same third shell after Tasks', 18)
    assert.deepEqual((await shells()).map(row => [row.id,row.pid]), linkedPids)
    await checkMaster()
    console.log('Tasks followed the active shell back to its master task. Tapping Tasks again returned to the list.')
    // A tab press dismisses the keyboard just like Stop typing. No held
    // modifier or input target may follow us out of this session.
    tap(115, 420)
    await tapLabel('Control')
    await until(() => reloadState().includes('TogleDevReload=busy'), 'Dev sees Ctrl before leaving a shell', 6)
    await tapLabel('Agents')
    await until(() => seeLabel('Devices') && !seeLabel('Stop typing'), 'the Agents list without a held key', 14)
    await refreshAgents()
    await until(() => seeSession(agentLabel), 'reselect the same session after leaving a shell', 18)
    await tapControlForSession(agentLabel)
    await until(() => seeLabel('Terminal 3') && seeTerminalText('TOGLESECOND'), 'the selected shell after a tab press', 16)
    terminalLine('echo NAVCLEAR > nav-clear.txt')
    await until(async () => (await readFile(path.join(share, 'nav-clear.txt'), 'utf8').catch(() => '')).replaceAll('\0', '').includes('NAVCLEAR'),
      'the next unmodified shell command to execute', 12)
    await tapLabel('Stop typing')
    await checkMaster()
    console.log('Leaving the shell from the tab bar cleared held Ctrl and restored the selected shell by ID.')
    await tapLabel('Terminal 2')
    await until(() => !seeTerminalText('TOGLESECOND') && seeLabel('Close terminal'), 'the first extra shell to regain focus', 12)
    await tapLabel('Close terminal')
    await until(async () => (await shells()).length === 1 && seeTerminalText('CLAUDE_CONFIG_DIR'),
      'closing a sibling returns to the same master', 20)
    assert(!seeLabel('Close terminal'))
    assert.notEqual((await shells())[0].id, child.id)
    await checkMaster()
    assert(!seeLabel('Terminal 2'), 'the first shell closed')
    await tapLabel('Terminal 3')
    await until(() => seeTerminalText('TOGLESECOND'), 'the surviving shell kept its label and screen', 15)
    await tapLabel('Close terminal')
    await until(async () => !(await shells()).length && seeTerminalText('CLAUDE_CONFIG_DIR'), 'the master to remain after all extra terminals close', 18)
    assert(!seeLabel('Close terminal'))
    await checkMaster()
    console.log('The Android agent item kept one master PID and two sibling shells. Each shell closed independently and never received another tab’s input.')
    await tapLabel('Chat')
    await until(() => seeLabel('Open terminal') && seeLabel(replyBox), 'the conversation for this same CLI', 18)
    capture('android-native-agent-chat-header.png')
    await cliPermissions()
    if (!verifyPhoneAgentTask) {
      await tapReply()
      type('UNSENTNOTE')
    }
    await until(() => seeSummary('UNSENTNOTE'), 'the local draft shared by task and Chat', 12)
    await tapLabel('Agents')
    await until(() => seeLabel('Devices') && !seeSummary('UNSENTNOTE'), 'the Agents tab from Chat', 16)
    await refreshAgents()
    await until(() => seeSession(agentLabel), 'the original session after leaving Chat', 18)
    await tapControlForSession(agentLabel)
    await until(() => seeTerminalText('CLAUDE_CONFIG_DIR') && seeLabel('Chat'), 'the same CLI before checking the draft', 18)
    await tapLabel('Chat')
    await until(() => seeSummary('UNSENTNOTE') && seeLabel('Open terminal'), 'the original unsent Chat draft', 18)
    await checkMaster()
    console.log('The phone kept the unsent Chat draft through an Agents tab round trip without sending terminal input.')
    await tapLabel('Session details')
    await until(() => seeLabel('Done') && seeLabel('Open task'), 'the same linked task in Chat', 12)
    assert(!seeLabel('Make task'), 'Chat must use the existing master link')
    await tapLabel('Done')
    await until(() => seeLabel('Open terminal') && !seeLabel('Done'), 'the same Chat after details', 12)
    await checkMaster()
    await tapLabel('Open terminal')
    await until(() => seeLabel('Back to conversation') && seeTerminalText('CLAUDE_CONFIG_DIR'), 'the same CLI after switching views', 18)
    assert.equal((await list()).find(row => row.id === started.id)?.pid, started.pid)
    tap(115, 420)
    await until(() => seeLabel('Stop typing'), 'the keys above the terminal keyboard', 12)
    const keys = labels()
    for (const name of ['Escape', 'Tab', 'Shift Tab', 'Up', 'Down', 'Control']) {
      assert(keys.some(item => named(item, name)), 'missing terminal key ' + name)
    }
    assert(!keys.some(item => item.includes('class="android.widget.EditText"')), 'typing has no duplicate terminal text editor')
    capture('android-native-agent-keyboard.png')
    await tapLabel('Control')
    await until(() => reloadState().includes('TogleDevReload=busy'), 'Dev keeps a held Ctrl key on this pane', 5)
    await tapLabel('Control')
    await delay(450)
    adb('shell', 'input', 'keyevent', 'KEYCODE_DPAD_LEFT')
    await delay(1150)
    capture('android-native-agent-physical-arrow.png')
    await until(() => seeSummary('This terminal stays on its agent session'), 'an empty Left arrow stays on this agent', 12)
    await checkMaster()
    capture('android-native-agent-protected.png')
    assert.deepEqual((await trace()).slice(3), [])
    await tapLabel('Control C')
    await until(() => seeSummary('The agent is idle'), 'Ctrl+C keeps an idle agent open', 14)
    await checkMaster()
    terminalLine('trust')
    await until(() => seeTerminalText('Do you trust this folder?'), 'the CLI trust screen', 15)
    assert.deepEqual((await trace()).slice(3), ['trust'])
    terminalLine('yes')
    await until(async () => (await trace())[4] === 'confirmation yes', 'only the typed answer reaches the CLI')
    await tapLabel('Stop typing')
    const remaining = await local.call('open_shell', {parent: started.id})
    assert.equal(remaining.result, 'started', JSON.stringify(remaining))
    // The fixture clears its screen when the trust question is answered.
    await until(() => {
      const controls = labels()
      return controls.some(row => named(row, 'Terminal 2')) && controls.some(row => named(row, 'Paste'))
        && !controls.some(row => named(row, 'Close terminal'))
    }, 'a desktop split appears with the main CLI still selected', 16)
    terminalLine('exit')
    await until(async () => !(await list()).some(row => row.id === started.id && !row.ended), 'the CLI exits')
    await until(() => seeLabel('Agent stopped. You can still use the other terminals.'), 'the read-only master after the CLI exits', 18)
    assert(!seeLabel('Paste') && !seeLabel('Close terminal') && !seeLabel('Add terminal'))
    capture('android-native-agent-stopped.png')
    await tapLabel('Terminal 2')
    await until(() => seeLabel('Paste') && seeLabel('Close terminal'), 'the shell remains writable', 16)
    assert(!seeLabel('Add terminal'))
    terminalLine('echo TOGLEKEPTSHELL')
    await until(() => seeTerminalText('TOGLEKEPTSHELL'), 'shell input with the agent stopped', 16)
    assert.deepEqual((await shells()).map(row => [row.id, row.pid]), [[remaining.data.id, remaining.data.pid]])
    await tapLabel('Stop typing')
    await tapLabel('Close terminal')
    await until(async () => !(await shells()).length, 'the last project shell is still closable', 16)
    await until(() => {
      const controls = labels()
      return controls.some(row => named(row, 'Back to Agents'))
        && !controls.some(row => named(row, 'Reconnect Terminal') || named(row,'Open terminal') || named(row,replyBox))
    }, 'the saved conversation with no stale terminal or input action', 22)
    capture('android-native-agent-conversation-after-exit.png')
    const owners = (await list()).filter(row => row.id === started.id)
    assert.equal(owners.length, 1)
    assert(owners[0].ended && owners[0].cli.id === saved.data.id)
    assert.deepEqual((await trace()).slice(3), ['trust', 'confirmation yes', 'exit'])
    console.log('Android opened exactly one direct CLI in the paired project, answered its trust prompt in Terminal, then exited it.')
    return
  }
  async function checkAndroidChat() {
    const {session: chatId, log, saveTurn} = await launchTerminalFixture(local, share, 'Android foreground review')
    const grantChat = enabled => local.call('set_device_chat', {device: guest, enabled})
    assert.equal((await grantChat(true)).result, 'device_setup')
    assert.equal((await local.call('set_device_terminal', {device: guest, enabled: true})).result, 'device_setup')
    const beforeChat = sessionReports()
    await refreshAgents()
    await until(() => sessionReports() > beforeChat, 'the Android session list with a CLI', 15)
    await tapLabel('View conversation')
    await until(() => logHas('Paired Chat loaded') && seeLabel(replyBox), 'the Android composer for the open terminal', 15)
    const lines = async () => (await readFile(log, 'utf8')).trimEnd().split(/\r?\n/).slice(3)
    const write = async words => {
      await tapReply()
      type(words)
      await until(() => seeSummary(words), 'the whole draft in the Android editor', 10)
    }
    const phoneReply = 'NativePhoneReplyFixture'
    const secondReply = 'PhoneQuoteReply'
    const quoteWords = 'One visible answer'
    const quotedReply = `Replying to “${quoteWords}”: ${secondReply}`
    const joined = 'WrittenDuringTheTurn'
    if (verifyChatReceipts) {
      await write(phoneReply)
      capture('android-native-cli-send.png')
      await tapLabel('Send message')
      await until(async () => (await readFile(log, 'utf8')).includes(phoneReply)
        && seeLabel(phoneReply) && !seeLabel('Queued'), 'the paired CLI receipt', 20).catch(async error => {
        capture('android-native-cli-receipt-timeout.png')
        const saved = (await local.call('codex_chat', {session: chatId})).data
        console.error('Fixture receipt check', {rows: saved.messages.length, ready: saved.ready,
          input: (await readFile(log, 'utf8')).includes(phoneReply), draft: seeSummary(phoneReply), queued: seeLabel('Queued')})
        throw error
      })
      capture('android-native-phone-reply-delivered.png')
      const answer = '**One** [visible](https://hidden.invalid) answer'
      const delivered = await saveTurn(phoneReply, answer, async progress => {
        await until(() => seeSummary(progress), 'a single working update on the paired phone', 22)
        assert(!seeLabel('Quote this reply') && !seeLabel('Copy the answer') && !seeSummary('FixturePrivateToolData'))
        assert(seeLabel('Working') && !seeLabel('Read-only conversation'))
        assert(seeLabel(replyBox) && seeLabel('Stop task'), 'the composer stays while the CLI works, and offers Stop')
        capture('android-native-cli-working.png')
      })
      assert.deepEqual(delivered.map(row => row.text), [phoneReply, answer])
      assert.equal(delivered[0].delivery, 'delivered')
      await until(() => seeLabel('Message options') && seeLabel('visible'), 'the agent reply and its actions', 18)
      assert(!seeLabel('Quote this reply') && !seeLabel('Copy the answer') && !seeLabel('Stop task'))
      assert(!seeSummary('hidden.invalid') && !seeSummary('FixturePrivateToolData') && !seeSummary('Checking saved files'))
      capture('android-native-cli-answer.png')
      await tapLabel('visible')
      await until(() => seeSummary('https://hidden.invalid/') && seeLabel('Open link') && seeLabel('Copy link'),
        'an explicit preview of the link in the reply', 12)
      capture('android-native-cli-link.png')
      await tapLabel('Cancel')
      await until(() => !seeSummary('hidden.invalid') && seeLabel('Message options'), 'the original reply without its address', 12)
      assert(!seeLabel('1 tool call'))
      await tapLabel('Activity')
      await until(() => seeLabel('1 tool call') && seeLabel('Message options'), 'one collapsed activity summary for the original answer', 14)
      assert(!seeSummary('FixturePrivateToolData') && !seeSummary('Checking saved files'))
      assert.equal(countLabel('Message options'), 1)
      capture('android-native-cli-steps.png')
      await tapLabel('Activity')
      await until(() => !seeLabel('1 tool call'), 'activity can be collapsed', 10)
      await tapLabel('Message options')
      await until(() => seeLabel('Quote this reply') && seeLabel('Copy the answer'), 'the actions for the answer', 12)
      capture('android-native-cli-actions.png')
      await tapLabel('Quote this reply')
      await until(() => seeLabel('Remove quote') && seeLabel(quoteWords), 'the visible words in the reply excerpt', 14)
      capture('android-native-cli-quote.png')
      await tapLabel('Remove quote')
      await until(() => !seeLabel('Remove quote') && !seeLabel('Quote this reply'), 'the removed excerpt', 12)
      await tapLabel('Message options')
      await tapLabel('Quote this reply')
      await until(() => seeLabel('Remove quote'), 'the reselected quote', 12)
      await write(secondReply)
      await tapLabel('Send message')
      await until(async () => (await readFile(log, 'utf8')).includes(quotedReply)
        && seeLabel(secondReply) && !seeLabel('Remove quote'), 'the quoted reply in the same CLI', 20)
      const saved = (await local.call('codex_chat', {session: chatId})).data.messages
      assert.deepEqual(saved.map(row => row.text), [phoneReply, answer, quotedReply])
      console.log('Android displayed one saved CLI reply, removed and restored its excerpt, and quoted only its visible words.')
      await stopAndQueue()
    }
    // A message goes into the box of a working CLI. One that is too short for
    // that waits on the computer, and Stop keeps it there for a person.
    async function stopAndQueue() {
      const sent = [phoneReply, quotedReply, joined]
      const queued = 'Queued on Native fixture computer'
      await terminalInput(local, chatId, '__fixture_progress__')
      await until(() => seeLabel('Stop task') && seeLabel(replyBox), 'Stop beside the reply box of a working CLI', 25)
      await write(joined)
      await tapLabel('Send message')
      await until(async () => (await lines()).at(-1) === joined && seeLabel('Stop task'),
        'the message in the CLI’s own box', 20)
      assert(!seeLabel(queued))
      await write('ok')
      await tapLabel('Send message')
      await until(() => seeLabel(queued) && seeLabel('Remove queued message 1') && seeLabel('Stop task'),
        'the short message waiting on the computer', 20)
      assert.deepEqual(await lines(), sent)
      assert(!seeLabel('Send now'), 'it goes in by itself when the CLI is back at its prompt')
      capture('android-native-cli-queue.png')
      await tapLabel('Stop task')
      await until(async () => (await lines()).at(-1) === 'interrupted' && seeLabel('Send now') && !seeLabel('Stop task'),
        'Stop ends the turn and leaves the message to a person', 25)
      await delay(4000)
      assert.deepEqual(await lines(), [...sent, 'interrupted'], 'one Stop presses one key, and what waits stays')
      assert(seeLabel(queued))
      capture('android-native-cli-stopped.png')
      await tapLabel('Send now')
      await until(async () => (await lines()).at(-1) === 'ok' && !seeLabel(queued), 'the queued message at the prompt', 20)
      await terminalInput(local, chatId, 'trust')
      await until(() => seeSummary('Claude Code needs approval in Terminal.') && seeLabel('Open Terminal') && !seeLabel(replyBox),
        'a question that only the terminal can answer', 25)
      capture('android-native-cli-question.png')
      await terminalInput(local, chatId, 'no')
      await until(() => seeLabel(replyBox) && !seeLabel('Open Terminal'), 'the reply box after the answer', 25)
      assert.deepEqual(await lines(), [...sent, 'interrupted', 'ok', 'trust', 'confirmation no'])
      console.log('Android sent words into a working CLI, stopped it once, kept a queued message until Send now and left a question to Terminal.')
    }
    if (verifyChatOnly) {
      const unsent = 'KeepMyLocalDraft'
      await write(unsent)
      const item = await savedSession({client:local, session:chatId, log, until, stopFixture})
      await until(() => seeLabel('Continue session') && seeLabel('Open terminal') && !seeLabel(replyBox),
        'a saved stopped CLI and surviving shells without leaving Chat', 20)
      assert(seeLabel('Saved conversation') && seeSummary('Continue this session on Native fixture computer'))
      capture('android-native-continue-with-shells.png')
      await tapLabel('Continue session')
      await item.checkResumed()
      await until(() => seeSummary(unsent) && seeLabel(replyBox) && !seeLabel('Continue session'),
        'the unsent draft in the same conversation', 18)
      capture('android-native-continued.png')
      await item.close()
      await stopFixture(local, chatId)
      await until(() => seeLabel('Continue session') && !seeLabel('Open terminal') && !seeLabel(replyBox),
        'the stopped CLI with no remaining shells', 22)
      capture('android-native-continue-alone.png')
      await tapLabel('Continue session')
      await until(async () => (await local.call('codex_chat', {session:chatId})).data.ready
        && seeSummary(unsent) && seeLabel('Open terminal') && seeLabel(replyBox) && !seeLabel('Continue session'),
      'the new terminal becomes available without reopening the Agents list', 22)
      const resumed = await item.current()
      const newLog = path.join(path.dirname(log), 'fixture-' + resumed.pid + '.txt')
      assert.equal((await readFile(newLog, 'utf8')).trimEnd().split(/\r?\n/).length, 3)
      assert.equal((await local.call('codex_chat', {session:chatId})).data.draft.text, item.privateText)
      assert(!seeSummary(item.privateText))
      console.log('Android continued the exact thread with two extra terminals, then without them. Chat kept separate drafts and refreshed its Terminal button.')
    }
    capture('android-native-cli-chat-before-resume.png')
    await background()
    assert.equal((await grantChat(false)).result, 'device_setup')
    await foreground('read-only Chat')
    await until(() => seeLabel('Back to Agents'), 'accessible Android Chat after resuming', 15)
    assert(seeLabel('Read-only conversation'))
    assert(!seeLabel('Approve once') && !seeLabel('Deny') && !seeLabel(replyBox)
      && !seeLabel('Continue session') && !seeLabel('Open terminal'),
      'Android must clear revoked controls and composer on resume')
    if (verifyChatReceipts) {
      await tapLabel('Message options')
      await until(() => seeLabel('Copy the answer'), 'read-only Chat supports Copy', 12)
      assert(!seeLabel('Quote this reply'), 'read-only Chat never offers Quote')
    }
    capture('android-native-chat-read-only-after-resume.png')
    assert.deepEqual(await lines(), verifyChatReceipts
      ? [phoneReply, quotedReply, joined, 'interrupted', 'ok', 'trust', 'confirmation no'] : [])
    await tapLabel('Back to Agents')
    await until(() => seeLabel('Devices'), 'touch navigation after Android recreated the window', 15)
    await stopFixture(local, chatId)
  }
  if (verifyChatOnly) return checkAndroidChat()
  if (verifyChatImageReply) {
    const {session: imageChat, label} = await launchTerminalFixture(local, share, 'Android image reply fixture')
    const desktopDraft = await local.call('codex_draft', {session: imageChat, text: 'A separate desktop draft', version: 0})
    assert.equal(desktopDraft.result, 'draft')
    const grant = enabled => local.call('set_device_chat', {device: guest, enabled})
    const name = `Togle-Image-${run.slice(0, 8)}.png`
    const localImage = path.join(root, name)
    const before = sessionReports()
    const png = fixturePicture()
    const verifier = phone.state().me.device
    const takeAction = action => phone.requestAct(ids.native, action)
    const grantVerifier = async enabled => {
      const chat = await local.call('set_device_chat', {device: verifier, enabled})
      return enabled ? local.call('set_device_terminal', {device: verifier, enabled}) : chat
    }
    const nonce = () => randomUUID().replaceAll('-', '').slice(0, 24)
    const transfer = {task: String(imageChat), id: nonce(), transfer: nonce()}
    const files = [{name, size: png.length, digest: createHash('sha256').update(png).digest('base64url')}]
    const begin = {what: 'attachment-begin', ...transfer, files}
    const chunk = {what: 'attachment-chunk', ...transfer, file: 0, offset: 0,
      data: png.subarray(0, 96 * 1024).toString('base64url')}
    await assert.rejects(takeAction(begin), /only view/)
    assert.equal((await grantVerifier(true)).result, 'device_setup')
    await assert.rejects(takeAction({...begin, task: String(session)}), /open an active Chat|outside the shared folder/i)
    await takeAction(begin)
    await takeAction(chunk)
    assert.equal((await grantVerifier(false)).result, 'device_setup')
    await assert.rejects(takeAction(chunk), /only view/)
    assert.equal((await grantVerifier(true)).result, 'device_setup')
    await assert.rejects(takeAction(chunk), /choose the image again/i)
    assert.equal((await grantVerifier(false)).result, 'device_setup')
    await writeFile(localImage, png)
    const removePicture = stageAndroidPicture(adb, user, localImage, name, png.length)
    try {
      await refreshAgents()
      await until(() => sessionReports() > before, 'Android refreshes the paired agent list', 15)
      await tapLabel('View conversation')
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
      await until(() => seeLabel('Remove image') && !seeLabel(replyBox) && !seeLabel('Send message'),
        'the preserved image draft after Chat revocation', 15)
      assert.equal((await local.call('codex_chat', {session: imageChat})).data.messages.length, 0)
      assert.equal((await grant(true)).result, 'device_setup')
      assert.equal((await local.call('set_device_terminal', {device: guest, enabled: true})).result, 'device_setup')
      await until(() => seeLabel(replyBox), 'the new grant reaches the open conversation', 40)
      await tapLabel('Send message')
      const delivered = await until(async () => {
        const chat = (await local.call('codex_chat', {session: imageChat})).data
        if (!chat.working) {
          const row = chat.messages.find(row => row.user && row.images.length === 1)
          if (row) return { row, chat }
        }
      }, 'the phone’s image-only CLI reply', 35)
      assert.equal(delivered.row.text, '')
      assert.equal(delivered.chat.draft.text, 'A separate desktop draft')
      await verifyDeliveredImage(imageChat, delivered.row, png)
      await until(() => seeLabel('View Image 1') && !seeLabel('Remove image'), 'the delivered paired image replaces the Android draft', 15)
      capture('android-native-outgoing-picture-delivered.png')
      console.log('Android picked and previewed a PNG, preserved the local draft after Chat revocation, and sent a byte-identical image-only reply after access returned.')
    } finally {
      removePicture()
      await stopFixture(local, imageChat)
    }
    return
  }
  if (verifyChatPictures) {
    const revoke = await local.call('set_device_chat', {device: guest, enabled: false})
    assert.equal(revoke.result, 'device_setup')
    const { session: pictureChat, label } = await createPictureSession(local)
    const beforePicture = sessionReports()
    const loadedPictures = () => adb('logcat', '-d', '--pid=' + pid, '-s', 'TogleNative').toString()
      .split('Paired Chat image loaded').length
    const openPicture = async () => {
      const beforeOpen = loadedPictures()
      await tapLabel('View Image 1')
      await until(() => loadedPictures() > beforeOpen && seeLabel('Close image'),
        'Android decoded and displayed a paired image', 25)
    }
    await refreshAgents()
    await until(() => sessionReports() > beforePicture, 'the Android session list with a CLI image', 15)
    await tapControlForSession(label)
    await until(() => seeLabel('View Image 1'), 'the image-only Android Chat row', 15)
    await openPicture()
    capture('android-native-chat-picture.png')
    await background()
    await foreground('read-only Chat')
    await until(() => seeLabel('View Image 1'), 'Android refreshed the image offer after resume', 15)
    assert(!seeLabel('Close image'), 'The prior image viewer survived backgrounding')
    await openPicture()
    await tapLabel('Close image')
    assert(!seeLabel('Close image'), 'Closing the viewer left the image modal open')
    await tapLabel('Back to Agents')
    await stopFixture(local, pictureChat)
    console.log('Native Android opened the paired image, discarded it in the background, and reopened it from the refreshed Chat.')
    return
  }
  await delay(350)
  capture('android-native-terminal-list.png')
  if (!verifyTerminalResume) {
    await tapLabel('Tasks')
    await tapLabel('Scheduled')
    await until(() => seeLabel('Check native project build'), 'the shared schedule in the phone Tasks feed', 25)
    capture('android-native-project-tasks.png')
    assert.equal((await local.call('set_device_project_tasks', {device: guest, enabled: false})).result, 'device_setup')
    await until(() => seeLabel('No shared schedules on the selected devices.'), 'the phone clears revoked project Tasks', 28)
    assert(!seeLabel('Check native project build'))
    await tapLabel('All')
    console.log('LDPlayer showed the shared schedule and removed it when Tasks access was revoked.')
    if (verifyPersonalTasks) {
      await until(() => seeLabel(personalLabel(false)), 'personal tasks after project access is revoked', 8)
    }
    await delay(350)
    capture('android-native-project-tasks-revoked.png')
  }
  await tapLabel('Agents')
  const primaryLabel = (await local.call('list')).data.find(row => row.id === session)?.label ?? 'Project terminal'
  assert(!seeSession(primaryLabel), 'A standalone shell appeared as an agent')
  await tapLabel('Devices')
  await until(() => seeLabel('Standalone terminals'), 'the separate list of project shells', 15)
  await tapControlForSession(primaryLabel)
  await until(() => logHas('Paired Terminal connected'), 'the Native phone Terminal connection', 28)
  await delay(1000)
  capture('android-native-terminal-live.png')
  if (process.env.TOGLE_NATIVE_TEST_TERMINAL_BLINK === '1') {
    await checkTerminalBlink(android, androidSerial, () => {
      const focused = adb('shell', 'dumpsys', 'window', 'windows').toString()
        .split('\n').find(row => row.includes('mCurrentFocus='))
      assert(focused?.includes(' ' + androidFixture + '/'), 'The test terminal must be in front')
    })
  }
  await tapLabel('Session details')
  await until(() => seeLabel('Done'), 'standalone shell details', 12)
  assert(!seeLabel('Make task') && !seeLabel('Open task'), 'a standalone shell has no agent task')
  await tapLabel('Done')
  await until(() => !seeLabel('Done'), 'the standalone shell after details', 12)
  await tapLabel(split.data.label ?? 'Terminal 2')
  await until(() => logHas('Paired Terminal selected a split'), 'Native Android selects the extra shell', 15)
  const terminalPid = async id => (await local.call('list')).data.find(row => row.id === id)?.pid
  const splitPid = await terminalPid(split.data.id)
  const primaryPid = await terminalPid(session)
  assert(splitPid > 0 && primaryPid > 0)
  if (process.env.TOGLE_NATIVE_TEST_TERMINAL_TOUCH === '1') {
    // Exercise the app's actual Android gesture path, including a read from
    // before the current host viewport. Do not change the system clipboard.
    const sample = Array.from({length: 240}, (_, i) => 'TouchScroll ' + String(i).padStart(3, '0'))
    await writeFile(path.join(share, 'rows.txt'), sample.join('\r\n') + '\r\n')
    terminalLine((windows ? 'type' : 'cat') + '%srows.txt')
    await until(() => seeTerminalText('TouchScroll 239'), 'the live tail of the Android terminal', 25)
    const swipe = (...args) => adb('shell', 'input', 'swipe', ...args.map(String))
    swipe(310, 440, 310, 1040, 420)
    await until(() => seeLabel('Jump to latest'), 'dragging into scrollback with one finger', 18)
    capture('android-terminal-scrollback.png')
    swipe(85, 490, 85, 490, 850)
    await until(() => seeLabel('Copy') && seeLabel('Cancel'), 'long press selects text', 12)
    capture('android-terminal-selection.png')
    await tapLabel('Cancel')
    await tapLabel('Jump to latest')
    await until(() => seeTerminalText('TouchScroll 239') && !seeLabel('Jump to latest'),
      'the same live output after selection and scrollback', 20)
    assert.equal(await terminalPid(split.data.id), splitPid)
    console.log('LDPlayer scrolled a live shell, selected text by long press and returned to the same output.')
  }
  const splitOutput = 'ANDROID_NATIVE_RESUME_SPLIT'
  terminalLine('echo%s' + splitOutput)
  if (verifyTerminalReload) {
    await until(() => reloadState().includes('TogleDevReload=busy'), 'the reload guard while typing', 2)
  }
  await until(async () => {
    const screen = await local.call('screen', {session: split.data.id})
    return screen.data?.frame?.rows.some(row => row.map(cell => cell.text).join('').trim() === splitOutput)
  }, 'the selected split prints its fixture output', 12)
  await until(() => seeTerminalText(splitOutput), 'Native Android reads output from the selected split', 15)
  if (verifyTerminalReload) {
    const next = await reloadSplit(splitOutput)
    assert.equal(await terminalPid(session), primaryPid)
    assert.equal(await terminalPid(split.data.id), splitPid)
    const fresh = 'INPUT_AFTER_DEV_RELOAD'
    terminalLine('echo%s' + fresh)
    await until(() => seeTerminalText(fresh), 'input after the Dev update', 12)
    const screen = await local.call('screen', {session: split.data.id})
    const lines = screen.data.frame.rows.map(row => row.map(cell => cell.text).join('').trim())
    for (const marker of [splitOutput, fresh]) assert.equal(lines.filter(line => line === marker).length, 1)
    capture('android-native-dev-reload-terminal.png')
    terminalLine('exit')
    await until(() => adb('logcat', '-d', '--pid=' + next, '-s', 'TogleNative').toString()
      .includes('Paired Terminal returned to the primary pane'), 'the reloaded split to close', 15)
    await tapLabel('Back to Agents')
    assert.equal((await local.call('set_device_terminal', {device: guest, enabled: false})).result, 'device_setup')
    console.log('Dev reloaded the phone on the same split, blocked during typing and selection, and delivered input exactly once.')
    return
  }
  await background()
  await delay(6500)
  await foreground('Terminal')
  await until(() => logHas('Paired Terminal restored a split') && seeTerminalText(splitOutput),
    'Native Android automatically restores the selected split and its output', 22)
  assert.equal(await terminalPid(split.data.id), splitPid, 'resume must keep the original split process')
  assert(!seeLabel('Reconnect Terminal'))
  // A physical keyboard must work immediately after resume and again when
  // the primary pane replaces the exited split, without a touch first.
  type('exit')
  adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  await until(() => logHas('Paired Terminal returned to the primary pane'), 'Native Android closes the exited split', 15)
  await delay(350)
  capture('android-native-terminal-after-exit.png')
  const marker = path.join(share, 'android-probe.txt')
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
  await delay(6500)
  await foreground('Terminal')
  await until(() => seeTerminalText(visibleOutput), 'Android accessibility reads the same terminal after HOME', 22)
  assert(!seeLabel(split.data.label ?? 'Terminal 2'), 'Android still hides the exited split after reconnect')
  assert(seeLabel('Select') && seeLabel('Paste'), 'Terminal controls are still available after HOME')
  assert.equal(await terminalPid(session), primaryPid, 'resume must keep the primary process')
  const resumedInput = 'ANDROID_NATIVE_AFTER_RESUME'
  terminalLine('echo%s' + resumedInput + '>>android-probe.txt')
  await until(async () => (await readFile(marker, 'utf8')).includes(resumedInput), 'one new command reaches the resumed terminal', 15)
  assert.deepEqual((await readFile(marker, 'utf8')).trim().split(/\r?\n/), ['ANDROID_NATIVE_FIXTURE', resumedInput])
  capture('android-native-terminal-accessible-after-resume.png')
  console.log('Native Android restored the selected split and then the primary terminal with their original processes and accessible output. The exited split stayed closed.')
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
  await background()
  const revokedTerminal = await local.call('set_device_terminal', {device: guest, enabled: false})
  assert.equal(revokedTerminal.data.phones.find(phone => phone.device === guest)?.terminal, false)
  await foreground('Agents')
  await until(() => seeLabel('Devices') && !seeLabel('Terminal'), 'the scoped Agents screen after Terminal revocation', 15)
  assert(!seeTerminalText(visibleOutput) && !seeTerminalText(resumedInput) && !seeLabel('Paste') && !seeLabel('Select'),
    'Android must discard terminal content and controls when its grant changed while away')
  assert.equal(await terminalPid(session), primaryPid)
  capture('android-native-terminal-revoked-after-resume.png')
  console.log('Native Android hid terminal content and input when the grant was revoked in the background.')
  if (verifyTerminalResume) return
  assert.equal((await local.call('set_device_chat', {device: guest, enabled: false})).result, 'device_setup')
  assert.equal(canSetUp(await local.call('device_setup')), false)
  assert.equal(canSetUp(await grantSetup(true)), true)
  const before = sessionReports()
  await refreshAgents()
  await until(() => sessionReports() > before, 'the refreshed Android agent permissions', 15)
  await tapLabel('New session on this device')
  await until(() => logHas('Paired agent setup loaded'), 'the permitted Android agent inventory', 15)
  capture('android-native-agent-setup.png')
  assert.equal(canSetUp(await grantSetup(false)), false)
  await until(() => logHas('Paired agent setup unavailable'), 'Android clears agent setup after revocation', 18)
  await checkCalendar()
  await checkAndroidChat()
  assert.deepEqual((await readFile(marker, 'utf8')).trim().split(/\r?\n/), ['ANDROID_NATIVE_FIXTURE', resumedInput])
  console.log('Native Android paired, closed an exited shell split, returned to the primary pane and typed into the same shared shell.')
  console.log('Native Android displayed project Tasks with its own grant, then cleared them when the host revoked it.')
  console.log('Native Android opened agent setup for the selected Windows host after its own grant was enabled.')
  console.log('Native Android refreshed Calendar access on resume and showed the event only while Calendar access was granted.')
  console.log('Native Android reopened Chat as read-only and cleared the terminal composer revoked while the app was away.')
  console.log('Native Android restored accessibility labels and accepted touch after recreating its window.')
}

function ipc(endpointPath = socketPath, replyTimeoutMs = 5000) {
  return new Promise((resolve, reject) => {
    const socket = forwardedPort
      ? net.createConnection(forwardedPort, '127.0.0.1')
      : net.createConnection(endpointPath)
    // Local IPC has no request ID. Never let a late response satisfy a
    // different call, or retry a write after an uncertain result.
    let pending = null
    let stream = Buffer.alloc(0)
    const stop = error => {
      socket.destroy()
      reject(error)
      if (pending) {
        clearTimeout(pending.timer)
        pending.fail(error)
        pending = null
      }
    }
    socket.once('error', stop)
    socket.once('close', () => stop(new Error('IPC closed while waiting for ' + (pending?.action ?? 'connection'))))
    socket.on('data', part => {
      if (!pending) return stop(new Error('Unsolicited IPC reply'))
      stream = Buffer.concat([stream, part])
      if (stream.length < 4) return
      const size = 4 + stream.readUInt32LE()
      if (size > 4 + 1024 * 1024 || stream.length > size) return stop(new Error('Invalid IPC reply size'))
      if (stream.length < size) return
      let body
      try { body = JSON.parse(stream.subarray(4)) } catch (error) { return stop(error) }
      stream = Buffer.alloc(0)
      const current = pending
      pending = null
      clearTimeout(current.timer)
      current.complete(body)
    })
    socket.once('connect', () => resolve({
      close: () => socket.destroy(),
      call: (action, args = {}) => new Promise((complete, fail) => {
        if (socket.destroyed) return fail(new Error('IPC is closed for ' + action))
        if (pending) return fail(new Error(action + ' overlaps ' + pending.action + ' on one IPC client'))
        const error = new Error('No reply to ' + action + ' after ' + replyTimeoutMs + ' ms')
        const value = Buffer.from(JSON.stringify({version: 1, action: {action, ...args}}))
        const header = Buffer.alloc(4)
        header.writeUInt32LE(value.length)
        pending = {action, complete, fail, timer: setTimeout(() => stop(error), replyTimeoutMs)}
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

async function checkPairedGeni(client, phoneId) {
  const connection = await client.call('geni_connection')
  assert.equal(connection.result, 'geni_connection')
  assert.equal(connection.data.available, true)
  assert.equal(connection.data.model, null)
  assert.equal(connection.data.profile, null)
  const host = await until(() => phone.state().devices.find(device =>
    device.name === 'Native fixture manager' && device.role === 'computer' && device.online)?.device,
  'the fixture phone sees the approved Native Ask Geni desktop')
  const sessions = phone.deviceSessions
  assert(sessions, 'Ask Geni requires a verified phone session')
  const open = sessions.open
  const replies = new Map()
  // Observe the normal authenticated application payload before the old phone
  // discards the Native-only reply. The fixture always uses the real peer transport.
  sessions.open = function (box) {
    const payload = open.call(this, box)
    if (payload && box.from === host) {
      try {
        const note = JSON.parse(Buffer.from(payload).toString('utf8'))
        if (['native-geni-report', 'project-inbox-report', 'native-inbox-report'].includes(note.kind)) replies.set(note.n, note)
        if (note.kind === 'tasks' && note.nativeAgentUsage) replies.set('usage',note.nativeAgentUsage)
        if (note.kind === 'tasks' && note.nativeBadges) replies.set('badges', note)
        if (note.kind === 'phone-report' && note.report?.kind === 'native-agent-usage') replies.set(note.n, note.report)
      } catch {}
    }
    return payload
  }
  try {
    const status = async (expected, request = {operation: 'status'}, n = randomBytes(12).toString('hex')) => {
      await phone.send(host, {kind: 'native-geni', nativeProtocol: 1, n, at: Date.now(), request})
      const note = await until(() => replies.get(n), `the paired Geni status ${expected}`)
      replies.delete(n)
      assert.equal(note.nativeProtocol, 1)
      if (expected === 'turn') return note.response
      if (expected === 'identity') {
        assert.equal(note.response.result,'ready')
        return note.response.assistant
      }
      if (expected === 'checks-ready') {
        assert.equal(note.response.result,'ready')
        assert.match(note.response.checks,/^[a-f0-9]{32}$/)
        return note.response.checks
      }
      assert.equal(note.response.result, expected, JSON.stringify(note.response))
      if (expected === 'renamed') return note.response.assistant
      if (expected === 'checks' || expected === 'memory') return note.response.data
      if (expected === 'ready') {
        assert.deepEqual(Object.keys(note.response.scope).sort(), ['connection', 'grant'])
        assert.equal(note.response.model, 'Codex · ChatGPT account')
        assert.equal(note.response.skills, true)
        assert.equal(note.response.goals, true)
        assert.equal(note.response.models, true)
        assert.equal(note.response.memory,true)
        assert.deepEqual(Object.keys(note.response).sort(), ['assistant','goals','history','memory','model','models','result','scope','skills'])
        assert.deepEqual(Object.keys(note.response.assistant).sort(),['at','name'])
        return note.response.scope
      }
      if (expected === 'skills' || expected === 'goal' || expected === 'models') return note.response.data
      if (expected === 'error') {
        assert.deepEqual(Object.keys(note.response).sort(), ['message', 'result'])
        return note.response.message
      }
      if (expected === 'activity') {
        assert.deepEqual(Object.keys(note.response).sort(), ['report', 'result'])
        const {report} = note.response
        const keys = ['idle', 'waiting', 'working']
        if (report.jobs) keys.push('jobs')
        assert.deepEqual(Object.keys(report).sort(), keys.sort())
        for (const key of ['idle','waiting','working']) assert(Number.isSafeInteger(report[key]) && report[key] >= 0)
        return report
      }
      assert.deepEqual(note.response, {result: expected})
    }
    assert.equal((await client.call('device_setup')).data.phones.find(item => item.device === phoneId)?.geni, false)
    const chat = await client.call('set_device_chat', {device: phoneId, enabled: true})
    assert.equal(chat.data.phones.find(item => item.device === phoneId)?.chat, true)
    await status('denied')
    const grant = async enabled => {
      const result = await client.call('set_device_geni', {device: phoneId, enabled})
      assert.equal(result.result, 'device_setup', JSON.stringify(result))
      assert.equal(result.data.phones.find(item => item.device === phoneId)?.geni, enabled)
    }
    await grant(true)
    await status('no_connection')
    // These local reads never ask the provider or send input to a worker.
    const profile = await client.call('save_profile', {provider: 'codex', name: 'Geni test profile'})
    const choose = async () => {
      const selected = await client.call('use_geni_profile', {profile: profile.data.id})
      assert.equal(selected.result, 'geni_connection')
      const scope = await status('ready')
      assert.equal(scope.connection, selected.data.context)
      return scope
    }
    const first = await choose()
    await checkAssistant({client,scope:first,status})
    const localSkills = async command => {
      const reply = await client.call('geni_skills', {command})
      assert.equal(reply.result, 'geni_skills')
      return reply.data
    }
    const skills = (scope, command) => ({operation: 'skills', scope, command})
    const skill = {name: 'Get updates', key: 'progress', instructions: 'Read progress for {input}'}
    assert.equal((await client.call('host_info')).data.geni_skills, true)
    assert.deepEqual(await localSkills({op:'list'}), {view:'catalog', skills:[]})
    const saved = await localSkills({op:'save', skill})
    assert.equal(saved.skills.length, 1)
    const initial = saved.skills[0].at
    assert.equal(initial.version, 1)
    assert.deepEqual(saved.skills[0], {at:initial, key:'progress', name:skill.name, needs_input:true})
    assert.deepEqual(await status('skills', skills(first, {op:'list'})), saved)
    assert.deepEqual(await status('skills', skills(first, {op:'read', at:initial})), {view:'edit', at:initial, skill})
    const edited = {...skill, name:'Project report', key:'project-report'}
    const saveEdit = skills(first, {op:'save', at:initial, skill:edited})
    const receipt = randomBytes(12).toString('hex')
    const refreshed = await status('skills', saveEdit, receipt)
    const current = refreshed.skills[0].at
    assert.deepEqual(current, {...initial, version:2})
    assert.match(await status('error', saveEdit, receipt), /already received/)
    assert.match(await status('error', saveEdit), /changed/)
    assert.equal((await client.call('geni_skills', {command:{op:'delete', at:initial}})).result, 'error')
    assert.deepEqual(await localSkills({op:'read', at:current}), {view:'edit', at:current, skill:edited})
    const trySkill = (at, text) => status('error', {operation:'ask_skill', scope:first, at, messages:[{user:true, text}]})
    assert.match(await trySkill(initial, '/progress Claude'), /changed/)
    assert.match(await trySkill(current, '/project-report'), /missing detail/)
    assert.match(await status('error', skills(first, {op:'save', skill:{...skill, instructions:'password=fixture'}})), /credentials/)
    const activity = scope => status('activity', {operation: 'activity', scope})
    const total = report => report.working + report.waiting + report.idle
    const before = await activity(first)
    assert.equal(before.jobs, undefined)
    if (!ssh) {
      const {session, log, saveTurn} = await launchTerminalFixture(client, share, 'Private CLI label')
      const {session: outside} = await launchTerminalFixture(client, privateFolder, 'Private outside label')
      let goals
      const shells = []
      try {
        for (let index = 0; index < 2; index++) {
          const shell = await client.call('open_shell', {parent: session})
          assert.equal(shell.result, 'started', JSON.stringify(shell))
          shells.push(shell.data)
        }
        assert.equal(total(await activity(first)), total(before) + 1)
        goals = await checkPairedGoals({client, status, scope:first, session, outside, phoneId, log, saveTurn, root, until, goalModel})
        const tasks = enabled => client.call('set_device_project_tasks', {device: phoneId, enabled})
        assert.equal((await tasks(true)).result, 'device_setup')
        assert.deepEqual((await activity(first)).jobs, {enabled: 0, next: null})
        assert.equal((await tasks(false)).result, 'device_setup')
        assert.equal((await activity(first)).jobs, undefined)
      } finally {
        await stopFixture(client, outside)
        await stopFixture(client, session)
      }
      try {
        await until(async () => total(await activity(first)) === total(before), 'the stopped item disappears from Geni activity')
        const offline = await goals.read()
        assert.equal(offline.missing,1)
        assert.deepEqual(offline.linked,[])
        assert.deepEqual(offline.sessions,[])
        assert.equal((await goals.host({op:'clear',at:offline.at})).title,null)
        const rows = (await client.call('list')).data
        for (const shell of shells) {
          assert(rows.some(row => row.parent === session && row.id === shell.id && row.pid === shell.pid && !row.ended))
        }
      } finally {
        for (const {id} of shells) await stopFixture(client, id)
      }
    }
    if (!ssh) await checkPairedChecks({client, phoneId, status, scope:first, folder:share, root, stopFixture, until})
    await checkMemory({client,scope:first,status,goalModel,until})
    if (goalModel && !ssh) await checkHistory({client,phoneId,status,scope:first,root,until})
    const readMemory = scope => ({operation:'memory',scope,command:{op:'open'}})
    const oldName = await status('identity')
    const second = await choose()
    const currentName = await status('identity')
    assert.equal(currentName.name,'Nora')
    assert.notEqual(oldName.at,currentName.at)
    await status('unavailable',{operation:'rename_assistant',scope:first,change:{at:oldName.at,name:'Another'}})
    assert.notEqual(second.connection, first.connection)
    await status('unavailable',readMemory(first))
    await status('unavailable', {operation: 'ask', scope: first, messages: []})
    await status('unavailable', {operation: 'activity', scope: first})
    await status('unavailable', skills(first, {op:'read', at:current}))
    await grant(false)
    await status('denied', {operation:'rename_assistant',scope:second,change:{at:currentName.at,name:'Another'}})
    await status('denied', skills(second, {op:'list'}))
    await status('denied',readMemory(second))
    await status('denied', {operation: 'activity', scope: second})
    await status('denied')
    await grant(true)
    const regranted = await status('ready')
    assert.notEqual(regranted.grant, second.grant)
    await status('unavailable',readMemory(second))
    await status('unavailable', {operation: 'ask', scope: second, messages: []})
    await status('unavailable', {operation: 'activity', scope: second})
    const deletion = {op:'delete', at:current}
    await status('unavailable', skills(second, deletion))
    assert.deepEqual(await localSkills({op:'list'}), refreshed)
    assert.deepEqual(await status('skills', skills(regranted, deletion)), {view:'catalog', skills:[]})
    assert.deepEqual(await localSkills({op:'list'}), {view:'catalog', skills:[]})
    console.log('Desktop and phone shared the skill library. Stale, duplicate, incomplete and revoked requests failed without a model call.')
    await grant(false)
    await status('denied')
    if (!ssh) {
      const request = async (kind, request) => {
        const n = randomBytes(12).toString('hex')
        await phone.send(host, {kind, n, nativeProtocol: 1, at: Date.now(), request})
        const note = await until(() => replies.get(n), 'the paired Inbox reply')
        replies.delete(n)
        assert.equal(note.kind, kind + '-report')
        return note
      }
      const permit = async (view, enabled) => {
        const reply = await client.call('set_device_workspace', {device: phoneId, view, enabled})
        assert.equal(reply.result, 'device_setup', JSON.stringify(reply))
        return reply.data.phones.find(row => row.device === phoneId)
      }
      const feed = () => request('project-inbox')
      const inboxCount = async () => {
        replies.delete('badges')
        await phone.send(host, {kind:'want', greeting:true, at:Date.now(), nativeBadges:true, nativeProtocol:1})
        const report = await until(() => replies.get('badges'), 'an authorized phone navigation report')
        assert(!JSON.stringify(report).includes('Draft for review'))
        assert(!JSON.stringify(report).includes('local-thread-reference'))
        return report.nativeOpenInbox
      }
      const privateUsage = async () => {
        const n = randomBytes(12).toString('hex')
        await phone.send(host, {kind:'phone-read', n, at:Date.now(), nativeProtocol:1, query:{kind:'native-agent-usage'}})
        const reply = await until(() => replies.get(n), 'the private agent usage check')
        assert.equal(reply.usage, null)
        replies.delete(n)
      }
      await privateUsage()
      assert.equal((await permit('agent_usage', true)).agent_usage, true)
      const usage = await until(async () => {
        replies.delete('usage')
        await phone.send(host, {kind:'want', greeting:true, at:Date.now(), nativeAgentUsage:true, nativeProtocol:1})
        const reading = await until(() => replies.get('usage'), 'a permitted phone usage report')
        return !reading.pending && reading
      }, 'the phone receives current profile totals')
      assert(usage.profiles.some(profile => profile.provider === 'codex'))
      assert(usage.profiles.every(profile => !('id' in profile) && !('folder' in profile)))
      assert.equal((await permit('agent_usage', false)).agent_usage, false)
      await privateUsage()
      console.log('Agent usage stayed private with Chat access, appeared with a separate grant, and disappeared after revocation.')
      const chat = async (access, command = {operation:'read'}) =>
        (await request('native-inbox', {access, command})).response
      assert.equal((await feed()).allowed, false)
      assert.equal(await inboxCount(), undefined)
      assert.equal((await client.call('set_device_workspace', {device: phoneId, view: 'inbox_chat', enabled: true})).result, 'error')
      await permit('inbox', true)
      const summary = await feed()
      assert.equal(summary.items.length, 1)
      assert.equal(await inboxCount(), 1)
      assert.equal(summary.items[0].access, undefined)
      assert.equal(summary.agents, undefined)
      assert(!JSON.stringify(summary).includes('Draft for review'))
      assert.equal((await permit('inbox_chat', true)).inbox_chat, true)
      const opened = await feed()
      const access = opened.items[0].access
      assert.equal(opened.agents.length, 1)
      assert.equal(opened.items.length, 1)
      assert(!JSON.stringify(opened).includes('local-thread-reference'))
      assert(!JSON.stringify(opened).includes('Draft for review'))
      const source = await chat(opened.agents[0].access)
      assert.equal(source.result, 'discussion')
      assert(!JSON.stringify(source).includes('Draft for review'))
      const view = await chat(access)
      assert.equal(view.result, 'discussion')
      assert.equal(view.data.turns.at(-1).text, 'Draft for review only')
      assert.notEqual(view.data.channel, source.data.channel)
      const target = {job:2, version:1, update:null}
      assert.equal((await chat({...access, target})).result, 'denied')
      const {revision} = goalModel
        ? await checkInboxUpdate({client, chat, access, source:opened.agents[0].access, view:view.data, root, until})
        : view.data
      assert.equal((await chat(access, {operation:'create_task', revision})).result, 'denied')
      assert.equal((await chat(access, {operation:'set_handled', revision, handled:true})).result, 'discussion')
      assert.equal((await feed()).items[0].handled, true)
      assert.equal(await inboxCount(), 0)
      assert.equal((await chat(access)).result, 'denied')
      const changed = (await feed()).items[0].access
      const now = await chat(changed)
      assert.equal((await chat(changed, {operation:'set_handled', revision:now.data.revision, handled:false})).result, 'discussion')
      assert.equal((await feed()).items[0].handled, false)
      const valid = (await feed()).items[0].access
      assert.equal(await inboxCount(), 1)
      assert.equal((await permit('inbox', false)).inbox_chat, false)
      assert.equal(await inboxCount(), undefined)
      console.log('The Inbox badge counted only authorized, unhandled items and disappeared after revocation.')
      assert.equal((await chat(valid)).result, 'denied')
      await permit('inbox', true)
      await permit('inbox_chat', true)
      assert.equal((await chat(valid)).result, 'denied')
      assert.notEqual((await feed()).items[0].access.grant, valid.grant)
      await permit('inbox', false)
      console.log('Inbox summaries, private turns, handling, project boundaries and revocation passed over a real paired connection.')
    }
    console.log('The paired test phone saw the selected Codex connection. Changing it or revoking access invalidated earlier requests without contacting a provider.')
  } finally {
    sessions.open = open
  }
}

// A disposable CLI runs under the real PTY. It never connects to a provider.
async function launchTerminalFixture(client, folder, name = 'Terminal fixture', dataRoot = root) {
  const saved = await client.call('save_profile', {provider: 'claude', name})
  assert.equal(saved.result, 'profile', JSON.stringify(saved))
  const opened = await client.call('launch_profile', {provider: 'claude', id: saved.data.id, folder})
  assert.equal(opened.result, 'started', JSON.stringify(opened))
  const {id, pid, cli} = opened.data
  assert.equal(cli.provider, 'claude')
  const log = path.join(dataRoot, 'claude', saved.data.id, 'fixture-' + pid + '.txt')
  await until(async () => {
    const reply = await client.call('codex_chat', {session:id})
    if (reply.data?.disconnected) throw Error('The disposable terminal program exited before the prompt')
    return reply.data?.ready
  }, 'a CLI prompt in the disposable terminal')
  const initial = (await readFile(log, 'utf8')).split(/\r?\n/)
  assert.equal(await realpath(initial[0]), await realpath(folder))
  assert.equal(initial[1], 'CLAUDE_CONFIG_DIR')
  assert.match(initial[2], /^--session-id [0-9a-f-]{36}$/)
  const saveTurn = async (prompt, answer, during) => {
    const cwd = initial[0]
    const sessionId = initial[2].split(' ')[1]
    const directory = path.join(path.dirname(log), 'projects', cwd.normalize('NFC').replace(/[^A-Za-z0-9]/g, '-'))
    await mkdir(directory, {recursive: true})
    const entry = (role, content, flags = {}) => ({
      type: role, sessionId, cwd, uuid: randomUUID(), timestamp: new Date().toISOString(),
      message: {role, content}, ...flags,
    })
    const hidden = 'FixturePrivateToolData'
    const filename = path.join(directory, sessionId + '.jsonl')
    const append = rows => appendFile(filename, rows.map(item => JSON.stringify(item)).join('\n') + '\n')
    const records = [
      entry('user', prompt),
      entry('assistant', hidden, {isSidechain: true}),
      entry('user', '<system-reminder>' + hidden + '</system-reminder>', {isMeta: true}),
      entry('user', [{type: 'tool_result', content: hidden}]),
    ]
    const chat = async () => (await client.call('codex_chat', {session: id})).data
    if (during) {
      await terminalInput(client, id, '__fixture_progress__')
      await until(async () => (await chat()).working, 'the working CLI')
      const progress = 'Checking saved files'
      records.push(entry('assistant', [
        {type: 'text', text: 'Checking\n saved  files'},
        {type: 'tool_use', name: hidden, input: {text: hidden}},
      ]))
      await append(records)
      const current = await until(async () => {
        const state = await chat()
        return state.working && state.progress === progress && state
      }, 'CLI progress without a saved answer')
      assert(!current.messages.some(row => !row.user && row.text.includes('Checking')))
      assert(!JSON.stringify(current).includes(hidden))
      await during(progress)
      records.length = 0
    }
    records.push(entry('assistant', [{type: 'thinking', thinking: hidden}, {type: 'text', text: answer}]))
    records.at(-1).message.stop_reason = 'end_turn'
    await append(records)
    if (during) {
      await until(async () => {
        const state = await chat()
        return state.working && !state.progress && state.messages.some(row => !row.user && row.text === answer)
      }, 'the final answer replacing CLI progress')
      await terminalInput(client, id, '__fixture_finished__')
      await until(async () => (await chat()).ready, 'the same CLI back at the prompt')
    }
    return until(async () => {
      const {data} = await client.call('codex_chat', {session: id})
      if (!data.messages.some(card => !card.user && card.text === answer)) return false
      assert(!JSON.stringify(data.messages).includes(hidden))
      return data.messages
    }, 'the exact saved CLI response in the current Chat')
  }
  return {session:id, log, label: opened.data.label, saveTurn}
}

async function terminalInput(client, session, text) {
  const owned = await client.call('acquire', {session})
  assert.equal(owned.result, 'acquired')
  try {
    const sent = await client.call('input', {session, bytes: [...Buffer.from(text + '\r')], sequence: owned.data.next_input})
    assert.equal(sent.result, 'queued')
  } finally {
    assert.equal((await client.call('release', {session})).result, 'ok')
  }
}

async function stopFixture(client, session) {
  assert.equal((await client.call('acquire', {session})).result, 'acquired')
  assert.equal((await client.call('stop', {session})).result, 'ok')
}

// The paired device can type only with both grants. What the CLI can't take yet
// waits on its computer. A receipt records PTY delivery. It never grants
// permission for a CLI choice.
async function checkPhoneTerminal(client, guest, phoneId) {
  const {session, log, saveTurn} = await launchTerminalFixture(client, share, 'Phone terminal')
  const task = String(session)
  const chat = async () => (await client.call('codex_chat', {session})).data
  const permission = async (what, enabled) => {
    const result = await client.call('set_device_' + what, {device: phoneId, enabled})
    assert.equal(result.result, 'device_setup', JSON.stringify(result))
  }
  const send = () => ({what: 'send-message', task, id: randomUUID().replaceAll('-', '').slice(0, 24),
    createdAt: Date.now(), text: 'Review the project fixture'})
  const reply = send()
  const receiptQuery = {kind: 'session', task, view: 'chat', native_history: true, native_receipts: true, native_drafts: true}
  const report = () => phone.readPhoneReport(guest, receiptQuery)
  const sessionRow = () => phone.remoteTasks().find(device => device.device === guest)?.tasks.find(row => row.key === task)
  await assert.rejects(phone.act(guest, reply), /only view/)
  await phone.wantTasks(guest, {})
  await until(() => sessionRow()?.canRead, 'the shared CLI with read-only access')
  assert.equal((await report()).receipts, undefined)
  await permission('chat', true)
  assert(!(await report()).canSend)
  await assert.rejects(phone.act(guest, reply), /Terminal input access/)
  await permission('terminal', true)
  await phone.wantTasks(guest, {})
  await until(() => sessionRow()?.canSend, 'the CLI with both Chat and Terminal access')
  const {conversation, native_quotes: quotes} = await report()
  assert.equal(quotes, true)
  assert.match(conversation, /^[a-f0-9]{64}$/)
  const quote = 'Which section?'
  for (const text of ['/exit --delete', '  /resume', '!command', ':q', '']) {
    await assert.rejects(phone.act(guest, {...send(), text, quote, conversation}))
  }
  await assert.rejects(phone.act(guest, {...send(), quote, conversation: (conversation[0] === 'a' ? 'b' : 'a') + conversation.slice(1)}), /conversation changed/i)
  await assert.rejects(phone.act(guest, {...send(), quote: 'x'.repeat(501), conversation}))
  const lines = async () => (await readFile(log, 'utf8')).trimEnd().split(/\r?\n/).slice(3)
  const deliver = async (message, count, expected = message.text) => {
    assert.equal(await phone.act(guest, message), 'sent')
    await until(async () => (await readFile(log, 'utf8')).split(/\r?\n/).filter(line => line === expected).length === count
      && (await chat()).ready, 'the exact message at the CLI prompt')
    const current = await report()
    const receipt = current.receipts.find(row => row.id === message.id)
    assert.equal(receipt.state, 'delivered')
    const card = current.activity.find(row => row.cursor === receipt.cursor && row.text === expected)
    assert.equal(card.delivery, 'sent')
    assert(Number.isSafeInteger(card.at) && card.at > 0)
    return receipt
  }
  const first = await deliver(reply, 1)
  const repeated = send()
  const second = await deliver(repeated, 2)
  assert.notEqual(second.cursor, first.cursor)
  // A phone that lost the answer sends the message again and gets the same one.
  assert.equal(await phone.act(guest, repeated), 'sent')
  const quoted = {...send(), conversation, quote}
  const words = `Replying to “${quote}”: ${quoted.text}`
  const third = await deliver(quoted, 1, words)
  assert.notEqual(third.cursor, second.cursor)
  assert.equal(await phone.act(guest, quoted), 'sent')
  assert.deepEqual(await lines(), [reply.text, repeated.text, words], 'a repeated message is typed once')
  const latest = await report()
  assert.equal(latest.history_allowed, true)
  const cursor = latest.activity.at(-1).cursor
  assert.match(cursor, /^[a-zA-Z0-9_-]+$/)
  const earlierQuery = {kind: 'session', task, view: 'chat', native_history: true, before: cursor}
  const earlier = await phone.readPhoneReport(guest, earlierQuery)
  assert.equal(earlier.history_allowed, true)
  assert(earlier.activity.some(item => item.text === reply.text))
  assert(!earlier.activity.some(item => item.cursor === cursor))
  const answer = 'The saved **first** reply'
  const received = await saveTurn(reply.text, answer, async progress => {
    const active = await report()
    assert.equal(active.working, true)
    assert.equal(active.state, 'working')
    assert.equal(active.progress, progress)
    assert(!active.activity.some(row => row.text.includes('Checking')))
    assert(!JSON.stringify(active).includes('FixturePrivateToolData'))
    assert.equal(active.canSend, true, 'a CLI at work takes words in its own box')
    assert.equal(active.canStop, true)
    assert.equal(active.native_holds, false)
  })
  assert.deepEqual(received.map(row => row.text), [reply.text, answer, repeated.text, words])
  const response = await report()
  assert.deepEqual(response.activity.map(item => item.text), [reply.text, answer, repeated.text, words])
  assert.equal(response.progress, undefined)
  assert.equal(response.working, false)
  assert.equal(response.state, 'ready', 'a final Claude reply at the prompt is ready for review')
  assert.deepEqual(response.activity.map(row => row.delivery), ['delivered', undefined, 'sent', 'sent'])
  assert.deepEqual(response.activity.map(row => row.nativeSteps?.tools), [undefined, 1, undefined, undefined])
  assert(!JSON.stringify(response.activity).includes('FixturePrivateToolData'))
  assert(response.activity.every(row => Number.isSafeInteger(row.at) && row.at > 0))
  assert.equal(response.receipts.find(row => row.id === reply.id)?.cursor, first.cursor)
  const entered = [reply.text, repeated.text, words]
  const manage = (revision, action, index) => phone.act(guest, {what: 'manage-queue', task, revision, action,
    ...(index === undefined ? {} : {index})})
  await terminalInput(client, session, '__fixture_progress__')
  await until(async () => (await chat()).can_interrupt, 'a turn that can be stopped')
  const joined = {...send(), text: 'Keep the file names as they are'}
  assert.equal(await phone.act(guest, joined), 'sent')
  entered.push(joined.text)
  await until(async () => (await lines()).at(-1) === joined.text, 'the words in the box of the working CLI')
  // These two letters are too short to find again in the box, so they wait.
  const short = {...send(), text: 'ok'}
  assert.equal(await phone.act(guest, short), 'queued')
  assert.equal(await phone.act(guest, short), 'queued', 'a repeated message waits once')
  const held = await report()
  assert.deepEqual(held.queue.messages, [short.text])
  assert.equal(held.queue.canSend, false)
  assert(held.working && held.canStop && held.canSend)
  assert.equal(held.receipts.find(row => row.id === short.id).state, 'queued')
  // Two presses before the first one shows its effect end one turn.
  await Promise.all([1, 2].map(() => phone.act(guest, {what: 'stop', task})))
  entered.push('interrupted')
  await until(async () => (await chat()).ready, 'the prompt after Stop')
  await delay(3_000)
  assert.deepEqual(await lines(), entered, 'one Stop presses one key, and what waits stays')
  const paused = await report()
  assert.deepEqual(paused.queue.messages, [short.text])
  assert.equal(paused.queue.canSend, true)
  assert.equal(paused.canStop, false)
  await manage(paused.queue.revision, 'send')
  entered.push(short.text)
  await until(async () => (await lines()).at(-1) === short.text && (await chat()).ready, 'the queued message at the prompt')
  const drained = await report()
  assert.equal(drained.queue, undefined)
  assert.equal(drained.receipts.find(row => row.id === short.id).state, 'delivered')

  await terminalInput(client, session, 'trust')
  entered.push('trust')
  await until(async () => (await client.call('list')).data.find(row => row.id === session)?.waiting,
    'a decision in the CLI')
  // The host gives an agent a moment to send the request itself.
  const blocked = await until(async () => {
    const row = await report()
    return row.state === 'waiting' && row
  }, 'the decision in the report')
  assert.equal(blocked.waitingFor, 'approval')
  assert.equal(blocked.canSend, true)
  assert.equal(blocked.native_holds, true, 'a message must never answer the question')
  assert.equal(blocked.canStop, false)
  assert.deepEqual(blocked.pending, [], 'only the terminal shows the choices')
  assert.equal(await phone.act(guest, {...send(), text: 'yes', quote, conversation}), 'queued')
  const {queue} = await report()
  assert.deepEqual(queue.messages, [`Replying to “${quote}”: yes`])
  assert.equal(queue.canSend, false)
  await assert.rejects(manage(queue.revision, 'send'), /can’t take it yet/)
  await assert.rejects(manage('a'.repeat(43), 'remove', 0), /queue changed/i)
  await assert.rejects(manage(queue.revision, 'remove', 1), /no longer queued/)
  await manage(queue.revision, 'remove', 0)
  assert.equal((await report()).queue, undefined)
  assert.deepEqual(await lines(), entered)
  await pairedContinuation({phone, guest, permission, receiptQuery, conversation, client, session, log, until, stopFixture})
  await permission('chat', false)
  const revokedHistory = await phone.readPhoneReport(guest, earlierQuery)
  assert.equal(revokedHistory.history_allowed, false)
  assert.equal(revokedHistory.activity.length, 0)
  const readOnly = await report()
  assert.equal(readOnly.receipts, undefined)
  assert.equal(readOnly.conversation, conversation, 'the same chat still owns local drafts while read only')
  assert(!readOnly.canSend)
  console.log('The paired phone delivered repeated text and a quoted reply once per ID, typed into a working CLI, stopped it once, sent and removed what waited, rejected commands and conversation changes, left trust in Terminal and lost history on revocation.')
  return session
}

async function checkQuickTask({ client, peer, hostId, peerId, session, log, asking, hidden }) {
  const png = fixturePicture()
  assert(png.length > 3 * 96 * 1024, 'Exercise multiple acknowledged chunks')
  const image = path.join(root, 'private-source-name.png')
  await writeFile(image, png)
  const local = async () => (await client.call('codex_chat', { session })).data
  const draft = await client.call('codex_draft', {
    session, text: 'Unrelated saved conversation draft', version: (await local()).draft.version,
  })
  assert.equal(draft.result, 'draft')
  const wait = ticket => until(async () => {
    const reply = await peer.call('device_read', { ticket })
    if (reply.result !== 'device_read_pending') return reply
  }, 'the paired Quick Task request completes', 25)
  const read = async () => {
    const begin = await peer.call('start_device_read', { device: hostId, task: String(session), rich_chat: true })
    assert.equal(begin.result, 'device_read_ticket')
    const reply = await wait(begin.data)
    assert.equal(reply.result, 'paired_chat', JSON.stringify(reply))
    return reply.data
  }
  const send = async (text, options = {}) => {
    const begin = await peer.call('start_paired_message', {
      device: hostId, task: String(session), text, ...options,
    })
    assert.equal(begin.result, 'device_chat_ticket', JSON.stringify(begin))
    return wait(begin.data.ticket)
  }
  const verify = async (text, count, picture) => {
    const {messages} = await until(async () => {
      const chat = await local()
      return chat.ready && chat.messages.filter(row => row.user).length >= count && chat
    }, 'the CLI receives input and displays the next prompt')
    const prompts = messages.filter(row => row.user)
    assert.equal(prompts.length, count)
    assert.equal(prompts.at(-1).text, text)
    assert.equal(prompts.at(-1).images.length, Number(picture))
    const raw = await until(async () => {
      const input = await readFile(log, 'utf8')
      return input.includes(text) && input
    }, 'the actual terminal process receives the text')
    if (picture) {
      assert.equal(prompts.at(-1).images[0].name, 'Image.png')
      const paths = [...raw.matchAll(/Use this attached image: "([^"]+)"/g)].map(row => row[1])
      assert.equal(paths.length, count)
      assert.equal(await realpath(path.dirname(paths.at(-1))), await realpath(path.join(root, 'attachments')))
      assert.deepEqual(await readFile(paths.at(-1)), png)
    }
    assert.deepEqual((await local()).draft, draft.data)
  }
  const grant = async enabled => {
    assert.equal((await client.call('set_device_chat', { device: peerId, enabled })).result, 'device_setup')
  }
  assert.equal((await client.call('send_chat_image', { session: asking.session, text: 'Not at a question', source: image })).result, 'error')
  assert.equal((await client.call('send_chat_image', { session, text: 'Local PNG', source: image })).result, 'queued')
  await verify('Local PNG', 1, true)
  assert.equal((await read()).accepts_image, false)
  assert.equal((await send('Denied', { image })).result, 'error')
  await grant(true)
  assert.equal((await read()).accepts_image, false, 'Chat permission must not grant PTY input')
  assert.equal((await send('No PTY grant')).result, 'error')
  assert.equal((await client.call('set_device_terminal', {device: peerId, enabled: true})).result, 'device_setup')
  const { accepts_image, conversation } = await read()
  assert.equal(accepts_image, true)
  assert.match(conversation, /^[0-9a-f]{64}$/)
  assert.equal((await send('Outside the shared folder', { task: String(hidden) })).result, 'error')
  assert.equal((await send('Stale', { image, conversation: '0'.repeat(64) })).result, 'error')
  // A picture for a CLI that asks something waits on its computer. It must
  // never answer the question.
  const later = 'Picture for after the question'
  const waits = async () => (await client.call('codex_chat', { session: asking.session })).data.queued
    .map(({ text, state, images }) => ({ text, state, images: images.length }))
  assert.equal((await send(later, { image, task: String(asking.session) })).result, 'ok')
  assert.deepEqual(await waits(), [{ text: later, state: 'queued', images: 1 }])
  assert.equal((await client.call('control_turn', { session: asking.session, control: 'remove_all' })).result, 'ok')
  assert.deepEqual(await waits(), [])
  assert.deepEqual((await readFile(asking.log, 'utf8')).trimEnd().split(/\r?\n/).slice(3), ['trust'])
  const sent = await send('Remote PNG', { image, conversation })
  assert.equal(sent.result, 'ok', JSON.stringify(sent))
  await verify('Remote PNG', 2, true)
  assert.equal((await send('Only text', { conversation })).result, 'ok')
  await verify('Only text', 3, false)
  await grant(false)
  assert.equal((await send('Revoked', { image, conversation })).result, 'error')
  assert.equal((await local()).messages.filter(row=>row.user).length, 3)
  assert.deepEqual((await local()).draft, draft.data)
  console.log('Quick Task verified local and paired PNG bytes, a picture that waits for an answer, saved draft, text, folder scope, capabilities, and revocation.')
}

async function checkPairedTasks(client, connectComputer) {
  await connectComputer(async ({ peer, peerId, hostId, secondConnection }) => {
    await checkPairedServices({ client, peer, peerId, hostId, secondConnection, until, fixture: goalModel && {root,folder:share,other:privateFolder} })
    const sessions = []
    const logs = new Map()
    const start = async folder => {
      const {session, log}=await launchTerminalFixture(client, folder, 'Terminal ' + (sessions.length + 1))
      sessions.push(session)
      logs.set(session, log)
      return session
    }
    const task = async (title, done, links) => {
      const reply = await client.call('save_task', { title, done, notes: 'Private fixture notes' })
      assert.equal(reply.result, 'task', JSON.stringify(reply))
      let saved = reply.data
      for (const session of links) {
        const linked = await client.call('link_task_session', {
          task: saved.id, version: saved.version, links_version: saved.links_version, session, linked: true,
        })
        assert.equal(linked.result, 'task', JSON.stringify(linked))
        saved = linked.data
      }
      return { id: saved.id, title, done }
    }
    try {
      const read = async (checkTicketOwner = false) => {
        const started = await peer.call('start_paired_project_tasks', { device: hostId })
        assert.equal(started.result, 'device_read_ticket', JSON.stringify(started))
        if (checkTicketOwner) {
          const other = await secondConnection()
          try {
            assert.equal((await other.call('device_read', { ticket: started.data })).result, 'error')
          } finally {
            other.close()
          }
        }
        const reply = await until(async () => {
          const response = await peer.call('device_read', { ticket: started.data })
          return response.result !== 'device_read_pending' && response
        }, 'the real paired Computer Tasks read', 15)
        assert.equal(reply.result, 'paired_project_tasks', JSON.stringify(reply))
        assert.equal(reply.data.device, hostId)
        const host = (await peer.call('device_setup')).data.hosts.find(row => row.device === hostId)
        assert.match(reply.data.scope, /^[0-9a-f]{64}$/)
        assert.equal(reply.data.scope, host.project_task_scope)
        return reply.data.tasks
      }
      const grant = async enabled => {
        const reply = await client.call('set_device_workspace', { device: peerId, view: 'tasks', enabled })
        assert.equal(reply.result, 'device_setup', JSON.stringify(reply))
        assert.equal(reply.data.hosts.find(row => row.device === peerId).project_tasks, enabled)
      }
      const ownDevice = (await client.call('device_setup')).data.hosts.find(row => row.device === peerId)
      assert.equal(ownDevice.project_tasks, false)
      const sharedSession = await start(share)
      const privateSession = await start(privateFolder)
      const open = await task('Review the shared launch plan', false, [sharedSession])
      const resolved = await task('Confirm the shared launch date', true, [sharedSession])
      await task('Private workspace fixture task', false, [privateSession])
      await task('Mixed scope fixture task', false, [sharedSession, privateSession])
      await task('Unlinked fixture task', true, [])
      assert.equal(await read(), null, 'pairing alone must not share project Tasks')
      await grant(true)
      assert.deepEqual(await read(true), [open, resolved], 'only scoped title and completion fields may cross the wire')
      const allowLinks = async enabled => {
        const response = await client.call('set_device_terminal', {device: peerId, enabled})
        assert.equal(response.result, 'device_setup')
      }
      const chatAccess = async enabled => {
        const response = await client.call('set_device_chat', {device: peerId, enabled})
        assert.equal(response.result, 'device_setup')
      }
      await chatAccess(true)
      assert.deepEqual(await read(), [open, resolved], 'Chat access alone does not expose terminal links')
      await allowLinks(true)
      assert.deepEqual(await read(), [open, resolved].map(task => ({...task, agents: [String(sharedSession)]})))
      await allowLinks(false)
      assert.deepEqual(await read(), [open, resolved], 'removing Terminal access removes agent links without hiding task titles')
      await chatAccess(false)
      const allowChanges = async enabled => {
        const grant = await client.call('set_device_workspace', { device: peerId, view: 'task_changes', enabled })
        assert.equal(grant.result, 'device_setup', JSON.stringify(grant))
        assert.equal(grant.data.hosts.find(row => row.device === peerId).task_changes, enabled)
      }
      const scope = (await peer.call('device_setup')).data.hosts.find(row => row.device === hostId).project_task_scope
      const change = async ({ id, revision }, edit, target = scope) => {
        const begin = await peer.call('start_paired_task_change', { device: hostId, scope: target, change: { id, revision, edit } })
        if (target !== scope) return begin
        assert.equal(begin.result, 'device_read_ticket', JSON.stringify(begin))
        return until(async () => {
          const response = await peer.call('device_read', { ticket: begin.data })
          if (response.result !== 'device_read_pending') return response
        }, 'the paired task change completes', 15)
      }
      const rename = { operation: 'rename', title: 'Revised shared launch plan' }
      const complete = { operation: 'set_done', done: true }
      await allowChanges(true)
      const [editable] = await read()
      assert.deepEqual(Object.keys(editable).sort(), ['done', 'id', 'revision', 'title'])
      assert.equal(editable.revision.can_rename, true)
      assert.equal((await change(editable, rename, 'other-host')).result, 'error')
      assert.equal((await change(editable, rename)).result, 'ok')
      assert.equal((await change(editable, complete)).result, 'error', 'Reject stale edit after rename')
      const [renamed] = await read()
      assert.equal(renamed.title, rename.title)
      assert.equal((await change(renamed, complete)).result, 'ok')
      const [completed] = await read()
      assert.equal(completed.done, true)
      const local = async () => (await client.call('tasks')).data.find(task => task.id === open.id)
      assert.equal((await local()).notes, 'Private fixture notes')
      assert.deepEqual((await local()).sessions, [sharedSession])
      await allowChanges(false)
      assert.equal((await change(completed, rename)).result, 'error')
      assert.equal((await read())[0].revision, undefined)
      await allowChanges(true)
      assert.equal((await change(completed, rename)).result, 'error', 'Renewed grants must invalidate prior edits')
      assert.equal((await change((await read())[0], { operation: 'set_done', done: false })).result, 'ok')
      const [reopened] = await read()
      assert.equal(reopened.done, false)
      const before = await local()
      const linked = await client.call('link_task_session', {
        task: before.id, version: before.version, links_version: before.links_version, session: privateSession, linked: true,
      })
      assert.equal(linked.result, 'task')
      assert.equal((await change(reopened, complete)).result, 'error', 'Recheck project links before applying any edit')
      assert.equal((await local()).done, false)
      assert.equal((await read()).length, 1)
      await grant(false)
      assert.equal((await client.call('set_device_workspace', { device: peerId, view: 'task_changes', enabled: true })).result, 'error')
      assert.equal(await read(), null, 'revocation must deny a fresh Tasks read')
      await grant(true)
      assert.deepEqual(await read(), [resolved], 'Restoring read access must not restore editing')
      await grant(false)
      console.log('Paired Tasks verified scoped read, opt-in rename/complete/reopen, stale versions, changed links, notes, and revocation.')
      await terminalInput(client, sharedSession, 'trust')
      await until(async () => (await client.call('list')).data.some(row => row.id === sharedSession && row.waiting), 'a trust prompt in the CLI')
      const session = await start(share)
      await checkQuickTask({client, peer, hostId, peerId, session, log: logs.get(session),
        asking: {session: sharedSession, log: logs.get(sharedSession)}, hidden: privateSession})
    } finally {
      for (const session of sessions) {
        await stopFixture(client, session)
      }
    }
  })
}
// The host runs with the real home folder. Keep the person's own agents out
// of it and show paired devices only the shared test folder.
const env = { ...process.env, TOGLE_NATIVE_DEV_DATA: root, TOGLE_NATIVE_SHARED_FOLDER: share,
  TOGLE_NATIVE_FIND_AGENTS: '0', TOGLE_NATIVE_SHARE_ALL: '0',
  TOGLE_NATIVE_ACCOUNT_URL: settings.accountUrl, TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY: settings.key, TOGLE_NATIVE_RELAY_URL: settings.relay }
delete env.TOGLE_NATIVE_HEADLESS
delete env.TOGLE_NATIVE_UPDATE_GATE
if (!ssh) {
  env.TOGLE_NATIVE_CLAUDE = path.join(root, windows ? 'terminal-fixture.exe' : 'terminal-fixture')
  execFileSync(process.env.RUSTC ?? 'rustc', ['--edition=2024', path.resolve('native/tests/terminal-agent.rs'), '-o', env.TOGLE_NATIVE_CLAUDE], {windowsHide: true})
  if (androidGeni || verifyGeni || androidSchedules || desktopScheduleChat) env.TOGLE_NATIVE_CODEX = env.TOGLE_NATIVE_CLAUDE
  if (goalModel) {
    await writeFile(path.join(root,'allow-goal-fixture'),'local-only',{flag:'wx'})
    // A reviewed worker is bound to its executable. A simultaneous Cargo
    // test can replace an example between two taps on a real phone.
    env.TOGLE_NATIVE_CODEX = path.join(root, path.basename(goalModel))
    await copyFile(await realpath(goalModel), env.TOGLE_NATIVE_CODEX, constants.COPYFILE_EXCL)
  }
}
const home = homeBuilder && madeUpHome({builder: homeBuilder, folder: path.join(root, 'home'), agent: env.TOGLE_NATIVE_CLAUDE, env})
// The host skips any account inside its own data folder. Keep the pretend
// person's agent directories outside that folder, just as on a real computer.
if (home) env.TOGLE_NATIVE_DEV_DATA = path.join(root, 'computer')
// A long-running Windows host holds its executable open. Keep Cargo's
// output replaceable for desktop live builds and use one revision throughout.
const executable = windows && !ssh ? path.join(root, 'fixture-host.exe') : builtHost
if (executable !== builtHost) await copyFile(builtHost, executable, constants.COPYFILE_EXCL)
const model = verifyPreparation ? await preparationModel() : null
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
export TOGLE_NATIVE_FIND_AGENTS=0 TOGLE_NATIVE_SHARE_ALL=0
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
  if (desktopScheduleChat) {
    await testDesktopScheduleChat({local:client,ipc,root,folder:share,other:privateFolder,until})
    assert.equal((await client.call('shutdown')).result,'ok')
    assert.equal(await exit,0)
  } else {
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
    if (home) {
      await checkFound({client, home, until})
      await checkPreviousTasks({client, home})
    }
    if (verifyDesktopChat || verifyDesktopTasks || verifyLocalTerminal || home) {
      const suffix = verifyDesktopTasks ? '-paired-tasks' : '-paired-chat'
      const peerEndpoint = endpoint + suffix
      const connectComputer = check => withPairedComputer({ root, env, executable, owner: () => client, until,
        ipc, email, mailboxRows, codeFromMail, endpoint: peerEndpoint,
        address: windows ? socketPath + suffix : peerEndpoint }, check)
      if (verifyDesktopTasks) await checkPairedTasks(client, connectComputer)
      if (verifyLocalTerminal) await checkLocalTerminal({client, share, connectComputer, until, stopFixture})
      if (home) {
        await connectComputer(({peer, peerId, hostId}) =>
          checkFoundOnComputer({owner: client, peer, peerId, hostId, home, until, stopFixture}))
      }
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
      if (verifyDesktopChat) await pairedDesktopChat({ root, share, client, connectComputer, restartReceiver, until, launchTerminalFixture, terminalInput, stopFixture })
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
    if (verifyGeni) await checkPairedGeni(client, candidate.device)
    const seesHost = () => until(() => phone.state().devices.find(device =>
      device.name === 'Native fixture manager' && device.role === 'computer' && device.online)?.device,
      'the paired phone sees the Native host')
    if (home) {
      await checkFoundOnPhone({client, phone, guest: await seesHost(), device: candidate.device, home, until, stopFixture})
    } else if (!ssh && !android && !verifyGeni && !serverAlias) {
      const guest = await seesHost()
      const other = await checkPhoneTerminal(client, guest, candidate.device)
      if (verifyChatPictures) await pairedChatPicture(client, guest, candidate.device, other)
    }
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
      return member.device
    }
    if (serverAlias) {
      await reviewServer({alias:serverAlias, owner:client, state, manage, app, settings, ipc, groupModel,
        until, email, codeFromMail, mailboxRows, terminalInput, stopFixture, goalModel, root, share,
        launchTerminalFixture, pairPhone:() => pairAndroid(client, false)})
      await until(async () => (await client.call('shutdown')).result === 'ok', 'the disposable manager is idle')
      assert.equal(await exit,0)
    } else if (home) {
      if (app) await checkFoundOnAndroid({app, client, device: await pairAndroid(client, false),
        host: 'Native fixture manager', home, until, stopFixture, replyBox})
      await until(async () => (await client.call('shutdown')).result === 'ok', 'the host with a made-up home is idle')
      assert.equal(await exit, 0)
    } else {
      if (app) await pairAndroid(client, false)
      const recovery = await client.call('device_recovery_key')
      assert.equal(recovery.result, 'device_recovery_key')
      await until(async () => (await client.call('shutdown')).result === 'ok', 'idle Rust host shutdown')
      assert.equal(await exit, 0)
      await recoverGroup(recovery.data, app && (async (replacement) => {
        await app.tapLabel('Devices')
        await until(() => app.seeLabel('Pair with replacement'), 'the way back to a group whose manager is gone')
        app.capture('android-native-replacement-menu.png')
        await app.tapLabel('Pair with replacement')
        await until(() => app.seeLabel('Reconnect this phone'), 'the Android replacement form')
        app.capture('android-native-replacement-form.png')
        await pairAndroid(replacement, true)
        console.log('Native Android accepted the reviewed replacement manager with the existing group recovery proof.')
      }))
      console.log('Native Dev created a disposable group, paired the reviewed phone without any grants, removed it and recovered the managing computer with a rotated key.')
    }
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
  if (!ssh) await checkPhoneTerminal(client, guest, phoneId)
  for (const session of [sharedSession, privateSession]) {
    assert.equal((await client.call('acquire', {session})).result, 'acquired')
    assert.equal((await client.call('stop', {session})).result, 'ok')
  }
  await until(async () => (await client.call('shutdown')).result === 'ok', 'idle Rust host shutdown')
  assert.equal(await exit, 0)
  console.log('The legacy phone paired, listed only the shared shell, required a separate Terminal grant to type, rejected a duplicate batch, and lost the open lease when access was revoked.')
  }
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
  await removeDeviceKeys(root)
  await rm(root, {recursive: true, force: true, maxRetries: 20, retryDelay: 150})
}
