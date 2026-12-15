import { app } from 'electron'
import { promises as fs } from 'node:fs'
import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto'
import path from 'node:path'
import type { MeetingClip } from '@shared/geni-media'
import { readSecret, writeSecret } from '../storage'
import { newId } from './workspace'
import { requireThat } from './validation'

// Audio chunks never touch disk in plaintext. Each clip has its own random
// key, kept in the same OS-encrypted store as Togle's meeting notes.
const FILE = 'meeting-clips.bin'
const MAX_CLIP = 128 * 1024 * 1024
type Record = MeetingClip & { key: string; chunks: number }
const root = () => path.join(app.getPath('userData'), 'meeting-clips')
function audioPath(id: string) {
  requireThat(/^[a-f0-9]{24}$/.test(id))
  return path.join(root(), id + '.bin')
}
const visible = ({ key: _key, chunks: _chunks, ...clip }: Record): MeetingClip => clip
const seal = (row: Record, data: Uint8Array) => {
  const nonce = randomBytes(12)
  const cipher = createCipheriv('aes-256-gcm', Buffer.from(row.key, 'base64'), nonce)
  cipher.setAAD(Buffer.from(row.id + '/' + row.chunks))
  const body = Buffer.concat([cipher.update(data), cipher.final()])
  const header = Buffer.alloc(4)
  header.writeUInt32BE(body.length)
  return Buffer.concat([header, nonce, cipher.getAuthTag(), body])
}

export class MeetingClips {
  private active?: Record
  get recording(): boolean { return !!this.active }
  private tail: Promise<void> = Promise.resolve()
  private saved?: Record[]

  private serialize<T>(fn: () => Promise<T>): Promise<T> {
    const next = this.tail.then(fn)
    this.tail = next.then(() => {}, () => {})
    return next
  }

  private async rows(): Promise<Record[]> {
    if (!this.saved) {
      const saved = await readSecret<Record[]>(FILE, true) ?? []
      if (!Array.isArray(saved)) throw new Error('Couldn’t read saved clips.')
      this.saved = saved
      const keep = new Set(this.saved.map(r => r.id + '.bin'))
      const names = await fs.readdir(root()).catch(() => [])
      // Interrupted, never committed recordings are not playable.
      for (const name of names) if (/^[a-f0-9]{24}\.bin$/.test(name) && !keep.has(name))
        await fs.unlink(path.join(root(), name)).catch(() => {})
    }
    return this.saved
  }

  async list(call?: string): Promise<MeetingClip[]> {
    return this.serialize(async () => (await this.rows()).filter(row => !call || row.call === call).map(visible))
  }

  begin(call: string, title: string): Promise<string> {
    return this.serialize(async () => {
      requireThat(!this.active, 'A recording is already in progress.')
      const rows = await this.rows()
      // Preflight encryption and the destination before the recording indicator comes on.
      await writeSecret(FILE, rows)
      await fs.mkdir(root(), { recursive: true })
      const id = newId()
      await fs.writeFile(audioPath(id), new Uint8Array(), { flag: 'wx', mode: 0o600 })
      this.active = { id, call, title, key: randomBytes(32).toString('base64'), at: Date.now(), duration: 0, bytes: 0, chunks: 0 }
      return id
    })
  }

  append(id: string, data: Uint8Array): Promise<void> {
    return this.serialize(async () => {
      const row = this.active
      requireThat(row?.id === id && data instanceof Uint8Array && data.length > 0, 'The recording ended.')
      requireThat(data.byteLength <= 8 * 1024 * 1024 && row.bytes + data.byteLength <= MAX_CLIP, 'This clip is full. Start a new recording to continue.')
      const bytes = seal(row, data)
      await fs.appendFile(audioPath(id), bytes)
      row.bytes += data.byteLength
      row.chunks++
      row.duration = Date.now() - row.at
    })
  }

  finish(id?: string): Promise<MeetingClip | undefined> {
    return this.serialize(async () => {
      const row = this.active
      if (!row || id && row.id !== id) return
      if (!row.bytes) {
        this.active = undefined
        await fs.unlink(audioPath(row.id)).catch(() => {})
        return
      }
      const saved = [row, ...await this.rows()]
      await writeSecret(FILE, saved)
      this.saved = saved
      this.active = undefined
      return visible(row)
    })
  }

  audio(id: string): Promise<Uint8Array> {
    return this.serialize(async () => {
      const row = (await this.rows()).find(item => item.id === id)
      requireThat(row, 'This recording is unavailable.')
      const raw = await fs.readFile(audioPath(row.id))
      const chunks: Buffer[] = []
      let offset = 0
      for (let i = 0; i < row.chunks; i++) {
        const length = raw.readUInt32BE(offset)
        const iv = raw.subarray(offset + 4, offset + 16)
        const tag = raw.subarray(offset + 16, offset + 32)
        offset += 32
        const cipher = createDecipheriv('aes-256-gcm', Buffer.from(row.key, 'base64'), iv)
        cipher.setAAD(Buffer.from(row.id + '/' + i))
        cipher.setAuthTag(tag)
        chunks.push(cipher.update(raw.subarray(offset, offset + length)), cipher.final())
        offset += length
      }
      requireThat(offset === raw.length && raw.length === row.bytes + row.chunks * 32, 'Couldn’t verify this recording.')
      return Buffer.concat(chunks)
    })
  }

  remove(where: { id: string } | { call: string }): Promise<void> {
    return this.serialize(async () => {
      const saved = await this.rows()
      const remove = saved.filter(row => 'id' in where ? row.id === where.id : row.call === where.call)
      if (!remove.length) return
      const keep = saved.filter(row => !remove.includes(row))
      await writeSecret(FILE, keep)
      this.saved = keep
      for (const row of remove) await fs.unlink(audioPath(row.id)).catch(() => {})
    })
  }
}
