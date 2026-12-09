import { createHash, verify as verifySignature } from 'node:crypto'
import { promises as fs } from 'node:fs'
import path from 'node:path'
import type { UpdateChannel, UpdateState } from '@shared/updates'
import { findUpdateRelease, signedAsset, UPDATE_MANIFEST, versionOf, type ReleaseAsset } from '@shared/update-release'
import { betaBuild } from './release-channel'

export type { UpdateChannel, UpdatePhase, UpdateState } from '@shared/updates'
export { newer, releaseFeed, type ReleaseAsset } from '@shared/update-release'

const digestOf = (data: Buffer): string => createHash('sha256').update(data).digest('hex')
const DOWNLOAD_STALL_MS = 60_000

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
  private installingAutomatically = false
  private failedAutomaticInstall?: Staged
  private readonly platform: NodeJS.Platform
  private readonly arch: string
  private readonly channel: UpdateChannel

  constructor(private options: UpdateOptions) {
    this.platform = options.platform ?? process.platform
    this.arch = options.arch ?? process.arch
    this.channel = options.channel ?? (betaBuild ? 'beta' : 'stable')
    this.state = { phase: options.key.trim() && versionOf(options.current) ? 'none' : 'off' }
  }

  status(): UpdateState {
    return { ...this.state, channel: this.channel, current: this.options.current, canInstallOnQuit: this.canSelfInstall() }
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

  private async look(): Promise<void> {
    const checkedAt = (this.options.now ?? Date.now)()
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
    const file = await fs.open(staging, 'wx', 0o600)
    const abort = new AbortController()
    const stalled = () => setTimeout(() => abort.abort(), DOWNLOAD_STALL_MS)
    let timer = stalled()
    try {
      const response = await this.options.fetch(build.browser_download_url, { signal: abort.signal })
      if (!response.ok) throw new Error(`The download answered ${response.status}.`)
      if (!response.body) return false
      const reader = response.body.getReader()
      const hash = createHash('sha256')
      let received = 0
      let reportedAt = -Infinity
      try {
        for (;;) {
          const chunk = await reader.read()
          if (chunk.done) break
          if (chunk.value.byteLength === 0) continue
          clearTimeout(timer)
          timer = stalled()
          received += chunk.value.byteLength
          if (received > total) return false
          hash.update(chunk.value)
          await file.writeFile(chunk.value)
          const now = performance.now()
          if (received === total || now - reportedAt >= 150) {
            progress(received)
            reportedAt = now
          }
        }
        return received === total && hash.digest('hex') === digest
      } finally { await reader.cancel().catch(() => undefined) }
    } catch (error) {
      if (abort.signal.aborted) throw new Error('The download stopped responding. Check your connection and try again.')
      throw error
    } finally {
      clearTimeout(timer)
      await file.close()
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
    progress(0)
    await fs.mkdir(this.options.folder, { recursive: true, mode: 0o700 })
    const file = path.join(this.options.folder, build.name)
    const staging = path.join(this.options.folder, '.togle-update.part')
    await fs.rm(staging, { force: true })
    try {
      if (!await this.downloadInstaller(build, staging, total, entry.sha256, progress)) {
        this.set({ phase: 'refused', version, checkedAt, message: 'The installer does not match the signed release.' })
        return
      }
      await fs.rename(staging, file)
    } finally { await fs.rm(staging, { force: true }).catch(() => undefined) }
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
