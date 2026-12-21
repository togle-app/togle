const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

const [provider, profile, from, to, ...options] = process.argv.slice(2)
const project = options[0] && !options[0].startsWith('--') ? options.shift() : undefined
const windowCopy = options.length === 2 && options[0] === '--window-copy' ? options[1] : undefined
assert(['codex', 'claude', 'hermes'].includes(provider) && /^[a-z0-9_-]{1,128}$/i.test(profile) &&
  from && to && (options.length === 0 || windowCopy),
  'Pass an agent, profile ID, copied transcript, new export file, optional project folder and optional --window-copy path.')
assert(path.isAbsolute(from) && path.isAbsolute(to), 'Use absolute paths for the transcript copy and export.')
assert(!project || path.isAbsolute(project), 'Use an absolute project directory.')
const info = fs.statSync(from)
assert(info.isFile() && info.size <= 64 * 1024 * 1024, 'Choose a copied transcript up to 64 MB.')
const idPattern = /^[a-z0-9_-]{1,128}$/i
const visible = new Set(['text', 'input_text', 'output_text'])
const plain = value => (typeof value === 'string' ? value : Array.isArray(value)
  ? value.filter(part => visible.has(part?.type) && typeof part.text === 'string').map(part => part.text).join('\n') : '').trim()

let source
let folder
let title
const rows = []
const append = (id, role, content) => {
  if (role !== 'user' && role !== 'assistant') return
  const text = plain(content)
  if (!text || /^(?:<command-name>|<local-command-stdout>|<environment_context>)/.test(text)) return
  assert(Buffer.byteLength(text) <= 64_000, 'One message exceeds the supported import window.')
  rows.push({ id: String(id), user: role === 'user', text })
}
const contents = fs.readFileSync(from, 'utf8')
if (provider === 'hermes') {
  const record = JSON.parse(contents)
  source = record.id
  folder = record.cwd
  title = record.title
  assert(Array.isArray(record.messages), 'Choose one Hermes session export.')
  for (const [index, row] of record.messages.entries()) {
    if (row.active !== false && row.active !== 0 && row.display_kind !== 'hidden' && !row._compressed_summary) {
      append(row.id ?? index, row.role, row.content)
    }
  }
} else {
  for (const [index, text] of contents.split(/\r?\n/).entries()) {
    if (!text.trim()) continue
    const row = JSON.parse(text)
    if (provider === 'codex') {
      if (row.type === 'session_meta') {
        const {id, cwd} = row.payload
        assert(!source || source === id, 'Choose a single Codex conversation.')
        source = id
        folder ??= cwd
      }
      if (row.type === 'response_item' && row.payload?.type === 'message') {
        append(row.payload.id ?? index, row.payload.role, row.payload.content)
      }
    } else if (row.sessionId && !row.isSidechain && !row.isMeta) {
      assert(!source || source === row.sessionId, 'Choose a single Claude Code conversation.')
      source = row.sessionId
      folder ??= row.cwd
      if (row.type === 'user' || row.type === 'assistant') {
        append(row.uuid ?? index, row.type, row.message?.content)
      }
    }
  }
}

assert(typeof source === 'string' && idPattern.test(source) && rows.length, 'No valid Chat messages were found in the copied conversation.')
const destinationFolder = project ?? folder
assert(typeof destinationFolder === 'string' && path.isAbsolute(destinationFolder), 'Pass the original project directory.')
const seen = new Set()
const messages = rows.filter(row => {
  if (seen.has(row.id)) return false
  seen.add(row.id)
  return true
})
const subject = String(title || messages.find(row => row.user)?.text || 'Imported conversation')
  .split(/\r?\n/, 1)[0].replace(/[\x00-\x1f\x7f]/g, ' ').trim()
let windowState
if (windowCopy) {
  assert(path.isAbsolute(windowCopy), 'Use an absolute path for the window copy.')
  const info = fs.statSync(windowCopy)
  assert(info.isFile() && info.size <= 24 * 1024 * 1024, 'Choose a window copy up to 24 MB.')
  const value = JSON.parse(fs.readFileSync(windowCopy, 'utf8'))
  assert(value?.format === 'togle-legacy-chat-window-1' && value.source?.provider === provider &&
    value.source.profile === profile && value.source.thread === source,
  'Choose a window copy for the same agent, profile and conversation as the transcript.')
  const fits = text => typeof text === 'string' && Buffer.byteLength(text) <= 12_000
  const receipts = new Set(['togle_queue', 'agent_queue', 'sending', 'handed_to_agent', 'failed'])
  assert(fits(value.draft) && Array.isArray(value.unsent) && value.unsent.length <= 16 &&
    value.unsent.every(row => row && fits(row.text) && receipts.has(row.receipt)),
  'The draft or pending messages exceed the Native Dev import limits.')
  const images = value.draft_images ?? []
  assert(Array.isArray(images) && images.length <= 4, 'A copied draft can contain up to four images.')
  let total = 0
  const draftImages = images.map(image => {
    assert(typeof image?.name === 'string' && typeof image.data === 'string' &&
      image.data.length <= Math.ceil(8 * 1024 * 1024 / 3) * 4, 'Choose images up to 8 MB each.')
    const bytes = Buffer.from(image.data, 'base64')
    assert(bytes.length <= 8 * 1024 * 1024 && bytes.toString('base64') === image.data, 'The copied image data is invalid.')
    total += bytes.length
    assert(total <= 16 * 1024 * 1024, 'Choose up to 16 MB of draft images.')
    return {name: image.name, data: image.data}
  })
  windowState = {
    window_copy: true,
    draft: value.draft,
    unsent: value.unsent.map(({text, receipt}, index) => ({
      id: index + 1, text, state: 'unconfirmed', legacy_receipt: receipt,
    })),
    ...(draftImages.length ? {draft_images: draftImages} : {}),
  }
}
const copy = JSON.stringify({
  format: 'togle-legacy-conversation-1', source: {provider, profile, thread: source},
  title: Array.from(subject || 'Imported conversation').slice(0, 90).join(''),
  folder: destinationFolder, messages, ...windowState,
})
assert(messages.length <= 500 && Buffer.byteLength(JSON.stringify(messages)) <= 700 * 1024 &&
  Buffer.byteLength(copy) <= 24 * 1024 * 1024, 'The copied Chat exceeds the supported import window.')
fs.writeFileSync(to, copy, { flag: 'wx', mode: 0o600 })
console.log('Exported ' + messages.length + ' Chat messages.')
