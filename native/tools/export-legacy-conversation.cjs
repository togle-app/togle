const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

const [provider, profile, from, to, ...options] = process.argv.slice(2)
const project = options[0] && !options[0].startsWith('--') ? options.shift() : undefined
const flags = new Map()
while (options.length) {
  const [flag, file] = options.splice(0, 2)
  assert(['--window-copy', '--image-directory'].includes(flag) && file && path.isAbsolute(file) && !flags.has(flag),
    'Pass an absolute path with --window-copy or --image-directory.')
  flags.set(flag, file)
}
const windowCopy = flags.get('--window-copy')
const imageDirectory = flags.get('--image-directory')
assert(['codex', 'claude', 'hermes'].includes(provider) && /^[a-z0-9_-]{1,128}$/i.test(profile) &&
  from && to, 'Pass an agent, profile ID, copied transcript, new export file and optional project folder.')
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
const historyImages = new Map()
const IMAGE_LIMIT = 8 * 1024 * 1024
const COPY_LIMIT = 48 * 1024 * 1024
const allowed = imageDirectory && fs.realpathSync(imageDirectory)
const filenames = new Map()
let copiedBytes = 0
let unavailable = 0

function extension(bytes) {
  if (bytes.length < 8) return undefined
  if (bytes.subarray(0, 8).equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]))) return 'png'
  if (bytes.subarray(0, 3).equals(Buffer.from([255, 216, 255]))) return 'jpg'
}

function portable(bytes, name) {
  assert(bytes.length <= IMAGE_LIMIT, 'Choose images up to 8 MB each.')
  copiedBytes += bytes.length
  assert(copiedBytes <= 32 * 1024 * 1024, 'A Chat copy can contain up to 32 MB of images.')
  return {name, data: bytes.toString('base64')}
}

function base64Bytes(data) {
  assert(typeof data === 'string' && data.length <= Math.ceil(IMAGE_LIMIT / 3) * 4, 'Choose images up to 8 MB each.')
  const bytes = Buffer.from(data, 'base64')
  assert(bytes.length <= IMAGE_LIMIT && bytes.toString('base64') === data, 'The copied image data is invalid.')
  return bytes
}

function localImage(reference) {
  if (!allowed || typeof reference !== 'string') return undefined
  const name = path.win32.basename(reference.replaceAll('/', '\\'))
  if (!name || name === '.' || name === '..' || /[\\/:\x00-\x1f]/.test(name)) return undefined
  const key = process.platform === 'win32' ? name.toLowerCase() : name
  const previous = filenames.get(key)
  assert(!previous || previous === reference, `Two transcript files are named ${name}. Use an export with embedded images for these messages.`)
  filenames.set(key, reference)
  const candidate = path.join(allowed, name)
  const info = fs.lstatSync(candidate, {throwIfNoEntry: false})
  if (!info?.isFile() || path.dirname(fs.realpathSync(candidate)) !== allowed) return undefined
  assert(info.size <= IMAGE_LIMIT, 'Choose images up to 8 MB each.')
  const bytes = fs.readFileSync(candidate)
  return extension(bytes) ? portable(bytes, name) : undefined
}

function recordedImage(part, number) {
  if (part.type === 'localImage' || part.type === 'local_image') return localImage(part.path)
  const url = part.url || part.image_url?.url || part.image_url
  const dataUrl = typeof url === 'string' && /^data:image\/(png|jpeg);base64,([A-Za-z0-9+/=]+)$/.exec(url)
  const block = part.source?.type === 'base64' && /^image\/(png|jpeg)$/.exec(part.source.media_type)
  if (!dataUrl && !block) return undefined
  const bytes = base64Bytes(dataUrl ? dataUrl[2] : part.source.data)
  const suffix = extension(bytes)
  if ((dataUrl || block)[1] === (suffix === 'jpg' ? 'jpeg' : suffix)) {
    return portable(bytes, `Image ${number}.${suffix}`)
  }
}

const append = (id, role, content) => {
  if (role !== 'user' && role !== 'assistant') return
  const text = plain(content)
  if (/^(?:<command-name>|<local-command-stdout>|<environment_context>)/.test(text)) return
  const parts = Array.isArray(content) ? content.filter(part =>
    part && ['image', 'image_url', 'input_image', 'localImage', 'local_image'].includes(part.type)) : []
  const attachments = parts.map((part, index) => recordedImage(part, index + 1)).filter(Boolean)
  unavailable += parts.length - attachments.length
  if (!text && !parts.length) return
  assert(Buffer.byteLength(text) <= 64_000, 'One message exceeds the supported import window.')
  if (attachments.length) {
    assert(attachments.length <= 4, 'A copied message can contain up to four images.')
    if (!historyImages.has(String(id))) historyImages.set(String(id), attachments)
  }
  rows.push({ id: String(id), user: role === 'user', text: text || (attachments.length ? '' : 'Earlier image') })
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
const subject = String(title || messages.find(row => row.user && row.text)?.text || 'Imported conversation')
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
  const copyImages = images => {
    assert(Array.isArray(images) && images.length <= 4, 'A copied message can contain up to four images.')
    return images.map(image => {
      assert(typeof image?.name === 'string', 'Choose a copied image with a filename.')
      const bytes = base64Bytes(image.data)
      assert(extension(bytes), 'Copied images must be PNG or JPEG.')
      return portable(bytes, image.name)
    })
  }
  const draftImages = copyImages(value.draft_images ?? [])
  const pendingImages = value.unsent.flatMap(({images}, index) =>
    images?.length ? [[index + 1, copyImages(images)]] : [])
  windowState = {
    window_copy: true,
    draft: value.draft,
    unsent: value.unsent.map(({text, receipt}, index) => ({
      id: index + 1, text, state: 'unconfirmed', legacy_receipt: receipt,
    })),
    ...(draftImages.length ? {draft_images: draftImages} : {}),
    ...(pendingImages.length ? {pending_images: Object.fromEntries(pendingImages)} : {}),
  }
}
const copy = JSON.stringify({
  format: historyImages.size || windowState?.pending_images ? 'togle-legacy-conversation-2' : 'togle-legacy-conversation-1',
  source: {provider, profile, thread: source},
  title: Array.from(subject || 'Imported conversation').slice(0, 90).join(''),
  folder: destinationFolder, messages, ...windowState,
  ...(historyImages.size ? {message_images: Object.fromEntries(historyImages)} : {}),
})
assert(messages.length <= 500 && Buffer.byteLength(JSON.stringify(messages)) <= 700 * 1024 &&
  Buffer.byteLength(copy) <= COPY_LIMIT, 'The copied Chat exceeds the supported import window.')
fs.writeFileSync(to, copy, { flag: 'wx', mode: 0o600 })
console.log('Exported ' + messages.length + ' Chat messages.')
if (unavailable) console.log(`${unavailable} recorded ${unavailable === 1 ? 'image was' : 'images were'} unavailable or used an unsupported format.`)
