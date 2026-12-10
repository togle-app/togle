import { createHash, randomBytes } from 'node:crypto'
import { promises as fs } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { isChatPicture, rasterType } from '@shared/pasted-pictures'
import { attachmentChunkBytes } from '@shared/attachment-read'
import { ATTACHMENT_BYTES, ATTACHMENT_CHUNK, LARGE_ATTACHMENT_CHUNK, attachmentPictureType, type FileOffer } from '@shared/remote-attachments'

export type PictureSource = { kind: 'record' | 'file'; value: string }
export type PictureData = { type: string; bytes: Buffer }
export const fileDigest = (contents: Uint8Array): string => createHash('sha256').update(contents).digest('base64url')

const inside = (root: string, file: string): boolean => {
  const relative = path.relative(root, file)
  return !!relative && relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}

/** Used only for a picture named by the actual conversation. Older local profiles may share the same agent history. */
export async function readAttachmentPicture(file: string, profile: string, options: { olderProfiles?: boolean; conversationFolder?: string; localReply?: boolean } = {}): Promise<PictureData | null> {
  if (!path.isAbsolute(file)) return null
  const wanted = path.resolve(file)
  const type = attachmentPictureType(wanted)
  if (!type) return null
  const received = path.join(profile, 'received-attachments')
  const picture = isChatPicture(wanted)
  const own = picture && !path.relative(profile, path.dirname(path.dirname(wanted)))
  const known = own || inside(received, wanted) || (options.olderProfiles && picture && inside(os.homedir(), wanted))
  // A recorded paste can be in a workspace outside the current Togle profile.
  const folder = options.conversationFolder
  const local = !/^[\\/]{2}/.test(wanted)
  const inConversation = local && picture && folder && path.isAbsolute(folder) && inside(folder, wanted)
  // The local Chat handler has already matched this exact attachment to a user's message. Shared reports keep their narrower scope.
  if (!known && !inConversation && !(local && options.localReply)) return null
  try {
    const real = await fs.realpath(wanted)
    if (path.relative(wanted, real)) return null
    const stat = await fs.lstat(real)
    if (!stat.isFile() || !stat.size || stat.size > ATTACHMENT_BYTES) return null
    const bytes = await fs.readFile(real)
    return bytes.length && bytes.length <= ATTACHMENT_BYTES && (known || rasterType(bytes) === type) ? { type, bytes } : null
  } catch { return null }
}

type UploadFile = { offer: FileOffer; bytes: Buffer; written: number; received?: Uint8Array }
type Upload = { files: UploadFile[]; expires: number; task: string; revision: number; chunkSize: number; transfer?: string; saved?: boolean }
export interface StagedAttachments {
  publish(): Promise<{ paths: string[]; firstSave: boolean }>
  discard(): Promise<void>
}
const TRANSFER_MS = 10 * 60_000
const STAGING_KEEP_MS = 24 * 3600_000

const receivedFolder = (profile: string): string => path.resolve(profile, 'received-attachments')
const samePath = async (directory: string): Promise<boolean> => !path.relative(directory, await fs.realpath(directory))

async function makeFolder(directory: string): Promise<void> {
  await fs.mkdir(directory, { recursive: true, mode: 0o700 })
  if (!await samePath(directory)) throw new Error('The attachment folder is unavailable.')
}

async function exists(file: string): Promise<boolean> {
  try { await fs.lstat(file); return true }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return false
    throw error
  }
}

async function removeStaging(directory: string): Promise<void> {
  if (await samePath(directory)) await fs.rm(directory, { recursive: true, force: true })
}

async function writeFiles(root: string, files: UploadFile[]): Promise<boolean> {
  await makeFolder(root)
  let wroteFile = false
  for (const [index, { bytes, offer }] of files.entries()) {
    const directory = path.join(root, String(index + 1))
    await makeFolder(directory)
    const file = path.join(directory, offer.name)
    try {
      await fs.writeFile(file, bytes, { flag: 'wx', mode: 0o600 })
      wroteFile = true
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error
      const stat = await fs.lstat(file)
      if (!stat.isFile() || stat.size !== bytes.length || fileDigest(await fs.readFile(file)) !== offer.digest)
        throw new Error('This name is already taken on the receiving device.')
    }
  }
  return wroteFile
}

/** Publish a verified batch together so the agent only sees complete uploads. */
export class AttachmentInbox {
  private readonly uploads = new Map<string, Upload>()
  private readonly staging = new Set<string>()

  begin(device: string, id: string, task: string, revision: number, offers: FileOffer[], now: number, transfer?: string, largeChunks = false): void {
    this.expire(now)
    const key = `${device}:${id}`
    this.uploads.delete(key)
    const totals = [...this.uploads.values()].flatMap(upload => upload.files).reduce((sum, file) => sum + file.bytes.length, 0)
    const size = offers.reduce((sum, file) => sum + file.size, 0)
    if (this.uploads.size >= 8 || totals + size > ATTACHMENT_BYTES * 3) throw new Error('This device is receiving other files. Try again in a moment.')
    const chunkSize = transfer && largeChunks ? LARGE_ATTACHMENT_CHUNK : ATTACHMENT_CHUNK
    const files = offers.map(offer => ({ offer, bytes: Buffer.alloc(offer.size), written: 0,
      received: transfer ? new Uint8Array(Math.ceil(offer.size / chunkSize)) : undefined }))
    this.uploads.set(key, { task, revision, expires: now + TRANSFER_MS, transfer, chunkSize, files })
  }

  chunk(device: string, id: string, task: string, revision: number, index: number, offset: number, data: string | Buffer, now: number, transfer?: string): void {
    const upload = this.find(device, id, task, revision, now)
    const file = upload.files[index]
    const { chunkSize } = upload
    if (upload.transfer !== transfer || !file || offset < 0 || offset >= file.bytes.length ||
        (file.received ? offset % chunkSize !== 0 : offset !== file.written))
      throw new Error('The attachment transfer was interrupted. Try again.')
    const bytes = attachmentChunkBytes(data)
    const length = Math.min(chunkSize, file.bytes.length - offset)
    if (!bytes || (file.received ? bytes.length !== length : bytes.length > length))
      throw new Error('The attachment transfer was interrupted. Try again.')
    const chunk = offset / chunkSize
    if (!file.received?.[chunk]) {
      file.bytes.set(bytes, offset)
      file.written += bytes.length
      if (file.received) file.received[chunk] = 1
    } else if (!file.bytes.subarray(offset, offset + length).equals(bytes)) {
      throw new Error('The attachment transfer was interrupted. Try again.')
    }
    upload.expires = now + TRANSFER_MS
  }

  async stage(profile: string, device: string, id: string, task: string, revision: number, offers: FileOffer[], now: number): Promise<StagedAttachments> {
    const upload = this.find(device, id, task, revision, now)
    if (offers.length !== upload.files.length || upload.files.some(({ offer, bytes, written }, index) => {
      const expected = offers[index]
      return written !== bytes.length || offer.name !== expected.name || offer.size !== expected.size ||
        offer.digest !== expected.digest || fileDigest(bytes) !== expected.digest
    })) throw new Error('The files did not reach the device intact. Try again.')
    const received = receivedFolder(profile)
    const root = path.join(received, device, id)
    await makeFolder(received)
    await makeFolder(path.dirname(root))
    const temporary = await exists(root) ? undefined : await this.stageFiles(received, upload.files)
    let finished = false
    const clear = async () => { if (temporary) await this.discardStaging(temporary) }
    const discard = async () => {
      if (finished) return
      finished = true
      await clear()
    }
    return {
      discard,
      publish: async () => {
        if (finished) throw new Error('The attachment transfer expired. Try again.')
        finished = true
        try {
          const wroteFile = await this.publish(root, temporary, upload.files)
          // Retrying a request can reuse files already handed to a conversation, even after a restart.
          const firstSave = wroteFile && !upload.saved
          if (firstSave) upload.saved = true
          if (this.uploads.get(`${device}:${id}`) === upload) this.uploads.delete(`${device}:${id}`)
          const paths = upload.files.map(({ offer }, index) => path.join(root, String(index + 1), offer.name))
          return { paths, firstSave }
        } finally { await clear() }
      }
    }
  }

  async prune(profile: string | undefined, now: number): Promise<void> {
    this.expire(now)
    if (!profile) return
    const incoming = path.join(receivedFolder(profile), '.incoming')
    if (!await samePath(incoming).catch(() => false)) return
    const entries = await fs.readdir(incoming, { withFileTypes: true })
    for (const entry of entries) {
      if (!entry.isDirectory() || !/^upload-[a-f0-9]{24}$/.test(entry.name)) continue
      const directory = path.join(incoming, entry.name)
      if (this.staging.has(directory)) continue
      const stat = await fs.lstat(directory).catch(() => undefined)
      if (stat?.isDirectory() && now - stat.mtimeMs >= STAGING_KEEP_MS)
        await removeStaging(directory).catch(() => undefined)
    }
  }

  private async stageFiles(received: string, files: UploadFile[]): Promise<string> {
    const incoming = path.join(received, '.incoming')
    await makeFolder(incoming)
    const temporary = path.join(incoming, `upload-${randomBytes(12).toString('hex')}`)
    await fs.mkdir(temporary, { mode: 0o700 })
    this.staging.add(temporary)
    try {
      await writeFiles(temporary, files)
      return temporary
    } catch (error) {
      await this.discardStaging(temporary)
      throw error
    }
  }

  private async discardStaging(temporary: string): Promise<void> {
    await removeStaging(temporary).catch(() => undefined)
    this.staging.delete(temporary)
  }

  private async publish(root: string, temporary: string | undefined, files: UploadFile[]): Promise<boolean> {
    if (temporary) {
      try {
        await fs.rename(temporary, root)
        return true
      } catch (error) {
        if (!await exists(root)) throw error
      }
    }
    return writeFiles(root, files)
  }

  private expire(now: number): void {
    for (const [key, upload] of this.uploads) if (upload.expires <= now) this.uploads.delete(key)
  }

  private find(device: string, id: string, task: string, revision: number, now: number): Upload {
    const upload = this.uploads.get(`${device}:${id}`)
    if (!upload || upload.task !== task || upload.revision !== revision || upload.expires <= now) throw new Error('The attachment transfer expired. Try again.')
    return upload
  }
}
