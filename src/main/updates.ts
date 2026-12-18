import { createHash, verify as verifySignature } from 'node:crypto'
import { constants, promises as fs } from 'node:fs'
import type { FileHandle } from 'node:fs/promises'
import path from 'node:path'
import type { UpdateChannel, UpdateState } from '@shared/updates'
import { findUpdateRelease, signedAsset, UPDATE_MANIFEST, versionOf, type ReleaseAsset } from '@shared/update-release'
import { betaBuild, devBuild } from './release-channel'

export type { UpdateChannel, UpdatePhase, UpdateState } from '@shared/updates'
export { newer, releaseFeed, type ReleaseAsset } from '@shared/update-release'

const digestOf = (data: Buffer): string => createHash('sha256').update(data).digest('hex')
const DOWNLOAD_STALL_MS = 60_000
const DOWNLOAD_RETRY_MS = 60_000
const SAVED_DOWNLOAD = /^\.togle-update-[a-f0-9]{64}\.part$/

class DownloadInterrupted extends Error {
  constructor(message = 'The download was interrupted. Togle can resume it on the next attempt.', cause?: unknown) {
    super(message, { cause })
  }
}

/** The exclusive end of the body in the signed file. */
function downloadEnd(response: Response, start: number, total: number): number | undefined {
  if (response.status === 200) return total
  if (response.status !== 206) return
  const range = /^bytes (\d+)-(\d+)\/(\d+)$/i.exec(response.headers.get('Content-Range')?.trim() ?? '')
  if (!range) return
  const last = Number(range[2])
  if (Number(range[1]) === start && Number(range[3]) === total && last >= start && last < total) return last + 1
}

async function writeUpdateBytes(file: FileHandle, data: Uint8Array, start: number): Promise<void> {
  for (let offset = 0; offset < data.byteLength; ) {
    const { bytesWritten } = await file.write(data, offset, data.byteLength - offset, start + offset)
    if (!bytesWritten) throw new Error('Could not save the update download.')
    offset += bytesWritten
  }
}

type Target = 'desktop' | 'host'

/** Find an artifact that names the requested version and platform exactly. */
export function assetFor(platform: NodeJS.Platform, arch: string, assets: ReleaseAsset[], tag: string, target: Target = 'desktop'): ReleaseAsset | undefined {
  const version = tag.replace(/^v/, '')
  let names: string[] = []
  if (target === 'host') {
    if (platform === 'linux' && (arch === 'x64' || arch === 'arm64')) names = [`Togle-${version}-linux-${arch}-host.tar.gz`]
  } else if (platform === 'win32' && arch === 'x64') {
    names = [`Togle.Setup.${version}.exe`, `Togle Setup ${version}.exe`]
  } else if (platform === 'darwin') {
    if (arch === 'arm64') names = [`Togle-${version}-arm64-mac.zip`]
    if (arch === 'x64') names = [`Togle-${version}-x64-mac.zip`, `Togle-${version}-mac.zip`]
  } else if (platform === 'linux' && arch === 'x64') {
    names = [`Togle-${version}-x64.AppImage`, `Togle-${version}.AppImage`]
  }
  return assets.find(asset => names.includes(asset.name))
}

export interface UpdateOptions {
  current: string
  key: string
  folder: string
  channel?: UpdateChannel
  releases?: string
  fetch: (url: string, init?: RequestInit) => Promise<Response>
  changed: (state: UpdateState) => void
  platform?: NodeJS.Platform
  arch?: string
  target?: Target
  downloadOnCheck?: boolean
  nativeMac?: boolean
  now?: () => number
}

type Progress = Omit<UpdateState, 'current' | 'channel' | 'canInstallOnQuit'>
type Staged = { file: string; version: string; digest: string }
type InstallAction = { after: 'quit-and-run'; file: string; args: string[] } | { after: 'install-mac'; data: Buffer; version: string; digest: string }
  | { after: 'relaunch' | 'replaced' | 'cancelled' } | { after: 'show'; file: string }

export class Updates {
  private state: Progress
  private staged?: Staged
  private checking?: Promise<void>
  private retryDownloadAt = Infinity
  private installingAutomatically = false
  private failedAutomaticInstall?: Staged
  private readonly platform: NodeJS.Platform
  private readonly arch: string
  private readonly channel: UpdateChannel

  constructor(private options: UpdateOptions) {
    this.platform = options.platform ?? process.platform
    this.arch = options.arch ?? process.arch
    this.channel = options.channel ?? (betaBuild ? 'beta' : 'stable')
    this.state = { phase: !devBuild && options.key.trim() && versionOf(options.current) ? 'none' : 'off' }
  }

  status(): UpdateState {
    return { ...this.state, channel: devBuild ? 'dev' : this.channel, current: this.options.current, canInstallOnQuit: !devBuild && this.canSelfInstall() }
  }

  get ready(): string | undefined { return this.state.phase === 'ready' ? this.staged?.file : undefined }

  canSelfInstall(appImage = process.env.APPIMAGE): boolean {
    return this.options.target !== 'host' && (this.platform === 'win32' || (this.platform === 'linux' && !!appImage) ||
      (this.platform === 'darwin' && this.options.nativeMac === true))
  }

  private set(state: Progress): void { this.state = state; this.options.changed(this.status()) }

  check(): Promise<void> {
    if (this.state.phase === 'off') return Promise.resolve()
    if (!this.checking) {
      this.failedAutomaticInstall = undefined
      this.checking = this.look().finally(() => { this.checking = undefined })
    }
    return this.checking
  }

  retryDownloadIfDue(): Promise<void> {
    return (this.options.now ?? Date.now)() >= this.retryDownloadAt ? this.check() : Promise.resolve()
  }

  private async look(): Promise<void> {
    const checkedAt = (this.options.now ?? Date.now)()
    this.retryDownloadAt = Infinity
    this.set({ phase: 'checking', checkedAt })
    try {
      const { update, message } = await findUpdateRelease(this.options.fetch, this.channel, this.options.current, release => {
        const assets = release.assets.filter(asset => asset && typeof asset.name === 'string' && typeof asset.browser_download_url === 'string')
        const build = assetFor(this.platform, this.arch, assets, release.tag_name, this.options.target)
        const manifest = assets.find(asset => asset.name === UPDATE_MANIFEST)
        const signature = assets.find(asset => asset.name === UPDATE_MANIFEST + '.sig')
        if (build && manifest && signature) return { tag: release.tag_name, build, manifest, signature }
      }, this.options.releases)
      if (update) {
        await this.stage(update.tag, update.build, update.manifest, update.signature, checkedAt)
      } else {
        this.set({ phase: 'none', checkedAt, ...(message ? { message } : {}) })
      }
    } catch (error) {
      const version = this.state.phase === 'downloading' ? this.state.version : undefined
      if (error instanceof DownloadInterrupted || (this.state.phase === 'checking' &&
        (await fs.readdir(this.options.folder, { withFileTypes: true }).catch(() => []))
          .some(file => file.isFile() && SAVED_DOWNLOAD.test(file.name)))) {
        this.retryDownloadAt = (this.options.now ?? Date.now)() + DOWNLOAD_RETRY_MS
      }
      this.set({ phase: 'failed', checkedAt, version, message: (error as Error).message })
    }
  }

  private async downloadDetails(asset: ReleaseAsset): Promise<Buffer> {
    for (let attempt = 0; ; attempt++) {
      let response: Response
      try {
        response = await this.options.fetch(asset.browser_download_url, { signal: AbortSignal.timeout(30_000) })
        if (response.ok) return Buffer.from(await response.arrayBuffer())
      } catch (error) {
        if (attempt === 0) continue
        throw new Error('Could not download the signed release details. Try again.', { cause: error })
      }
      if (attempt !== 0 || (response.status !== 429 && response.status < 500)) {
        throw new Error(`The signed release download answered ${response.status}.`)
      }
    }
  }

  private async downloadInstaller(build: ReleaseAsset, staging: string, total: number, digest: string, progress: (received: number) => void): Promise<boolean> {
    const previous = await fs.lstat(staging).catch((error: NodeJS.ErrnoException) => {
      if (error.code !== 'ENOENT') throw error
    })
    if (previous && (!previous.isFile() || previous.nlink !== 1 || previous.size > total)) await fs.rm(staging, { force: true })
    const file = await fs.open(staging, constants.O_CREAT | constants.O_RDWR | (constants.O_NOFOLLOW ?? 0), 0o600)
    try {
      const { size } = await file.stat()
      progress(size)
      if (size < total && !await this.transferInstaller(build, file, size, total, progress)) return false
      const hash = createHash('sha256')
      for await (const bytes of file.createReadStream({ start: 0, autoClose: false })) hash.update(bytes)
      return hash.digest('hex') === digest
    } finally { await file.close() }
  }

  private async transferInstaller(build: ReleaseAsset, file: FileHandle, offset: number, total: number, progress: (received: number) => void): Promise<boolean> {
    const abort = new AbortController()
    const stalled = () => setTimeout(() => abort.abort(), DOWNLOAD_STALL_MS)
    let timer = stalled()
    let response: Response | undefined
    const request = (start: number) => this.options.fetch(build.browser_download_url, {
      signal: abort.signal, headers: start ? { Range: `bytes=${start}-` } : undefined
    }).catch(error => { throw new DownloadInterrupted(undefined, error) })
    try {
      let start = offset
      response = await request(start)
      if (start && (response.status === 416 || (response.status === 206 && downloadEnd(response, start, total) === undefined))) {
        await response.body?.cancel().catch(() => undefined)
        start = 0
        clearTimeout(timer)
        timer = stalled()
        response = await request(start)
      }
      if (!response.ok) {
        const message = `The download answered ${response.status}.`
        if (response.status === 408 || response.status === 429 || response.status >= 500) throw new DownloadInterrupted(message)
        throw new Error(message)
      }
      const end = downloadEnd(response, start, total)
      if (end === undefined) return false
      if (!response.body) return false
      if (response.status === 200) start = 0
      if (start !== offset) {
        await file.truncate(0)
        progress(0)
      }
      const reader = response.body.getReader()
      let received = start
      let reportedAt = -Infinity
      try {
        for (;;) {
          const chunk = await reader.read().catch(error => { throw new DownloadInterrupted(undefined, error) })
          if (chunk.done) break
          if (chunk.value.byteLength === 0) continue
          clearTimeout(timer)
          timer = stalled()
          if (chunk.value.byteLength > end - received) return false
          await writeUpdateBytes(file, chunk.value, received)
          received += chunk.value.byteLength
          const now = performance.now()
          if (received === total || now - reportedAt >= 150) {
            progress(received)
            reportedAt = now
          }
        }
        if (received !== total) throw new DownloadInterrupted()
        return true
      } finally { reader.releaseLock() }
    } catch (error) {
      if (abort.signal.aborted) throw new DownloadInterrupted('The download stopped responding. Togle can resume it on the next attempt.')
      throw error
    } finally {
      clearTimeout(timer)
      await response?.body?.cancel().catch(() => undefined)
    }
  }

  private async stage(tag: string, build: ReleaseAsset, manifest: ReleaseAsset, signature: ReleaseAsset, checkedAt: number): Promise<void> {
    const version = tag.slice(1)
    const [metadata, proof] = await Promise.all([this.downloadDetails(manifest), this.downloadDetails(signature)])
    if (!verifySignature('sha256', metadata, this.options.key, proof)) {
      this.set({ phase: 'refused', version, checkedAt, message: 'Togle could not verify the release signature.' })
      return
    }
    const entry = signedAsset(JSON.parse(metadata.toString('utf8')), tag, build.name)
    if (!entry) {
      this.set({ phase: 'refused', version, checkedAt, message: 'The signed release details do not match this installer.' })
      return
    }
    if (this.options.downloadOnCheck === false) {
      this.set({ phase: 'available', version, checkedAt })
      return
    }
    if (this.staged?.version === version && this.staged.digest === entry.sha256 && (await fs.stat(this.staged.file).catch(() => undefined))?.isFile()) {
      this.set({ phase: 'ready', version, checkedAt })
      return
    }
    const total = entry.size
    const progress = (received: number) => this.set({ phase: 'downloading', version, checkedAt, download: { received, total } })
    await fs.mkdir(this.options.folder, { recursive: true, mode: 0o700 })
    const file = path.join(this.options.folder, build.name)
    const partial = `.togle-update-${entry.sha256}.part`
    const staging = path.join(this.options.folder, partial)
    for (const item of await fs.readdir(this.options.folder, { withFileTypes: true })) {
      if (!item.isDirectory() && item.name !== partial && (item.name === '.togle-update.part' || SAVED_DOWNLOAD.test(item.name))) {
        await fs.rm(path.join(this.options.folder, item.name), { force: true }).catch(() => undefined)
      }
    }
    if (!await this.downloadInstaller(build, staging, total, entry.sha256, progress)) {
      await fs.rm(staging, { force: true })
      this.set({ phase: 'refused', version, checkedAt, message: 'The installer does not match the signed release.' })
      return
    }
    await fs.rename(staging, file)
    const previous = this.staged?.file
    this.staged = { file, version, digest: entry.sha256 }
    if (previous && previous !== file) await fs.rm(previous, { force: true }).catch(() => undefined)
    this.set({ phase: 'ready', version, checkedAt })
  }

  async installAutomatically(idle: () => boolean, restart: (stillIdle: () => boolean) => Promise<boolean>): Promise<boolean> {
    const staged = this.staged
    const stillIdle = () => !!this.ready && this.staged === staged && idle()
    if (!staged || this.installingAutomatically || staged === this.failedAutomaticInstall || !this.canSelfInstall() || !stillIdle()) return false
    this.installingAutomatically = true
    try { return await restart(stillIdle) }
    catch {
      this.failedAutomaticInstall = staged
      if (this.ready && this.staged === staged) this.set({ ...this.state, message: 'Automatic installation failed. You can restart to try again.' })
      return false
    } finally { this.installingAutomatically = false }
  }

  /** Recheck the exact bytes before handing them to an installer. */
  async checkedInstaller(): Promise<{ file: string; version: string; data: Buffer; digest: string }> {
    const staged = this.staged
    if (!this.ready || !staged) throw new Error('No checked update is waiting.')
    const data = await fs.readFile(staged.file)
    if (digestOf(data) !== staged.digest) {
      if (this.staged === staged) {
        this.staged = undefined
        this.set({ phase: 'refused', version: staged.version, checkedAt: this.state.checkedAt, message: 'The update changed after it was checked.' })
      }
      throw new Error('The update changed after it was checked.')
    }
    return { ...staged, data }
  }

  async install(appImage = process.env.APPIMAGE, options: { reopen?: boolean; stillIdle?: () => boolean } = {}): Promise<InstallAction> {
    const reopen = options.reopen ?? true
    const { file, version, data, digest } = await this.checkedInstaller()
    if (options.stillIdle && !options.stillIdle()) return { after: 'cancelled' }
    if (this.platform === 'win32') return { after: 'quit-and-run', file, args: reopen ? ['/S', '--force-run'] : ['/S'] }
    if (this.platform === 'darwin' && this.options.nativeMac) return { after: 'install-mac', data, version, digest }
    if (this.platform === 'linux' && appImage) {
      const staging = await fs.mkdtemp(path.join(path.dirname(appImage), '.togle-update-'))
      const next = path.join(staging, path.basename(appImage))
      try {
        await fs.writeFile(next, data, { mode: 0o755, flag: 'wx' })
        if (options.stillIdle && !options.stillIdle()) return { after: 'cancelled' }
        await fs.rename(next, appImage)
      } finally { await fs.rm(staging, { recursive: true, force: true }).catch(() => undefined) }
      return { after: reopen ? 'relaunch' : 'replaced' }
    }
    return { after: 'show', file }
  }
}
