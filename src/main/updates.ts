import { createHash, verify as verifySignature } from 'node:crypto'
import { promises as fs } from 'node:fs'
import path from 'node:path'
import type { UpdateChannel, UpdateState } from '@shared/updates'
import { betaBuild } from './release-channel'

export type { UpdateChannel, UpdatePhase, UpdateState } from '@shared/updates'

const RELEASES = 'https://api.github.com/repos/togle-app/togle/releases'
const MANIFEST = 'togle-update.json'
const VERSION = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.(0|[1-9]\d*))?$/
const digestOf = (data: Buffer): string => createHash('sha256').update(data).digest('hex')

export interface ReleaseAsset { name: string; browser_download_url: string }
interface Release { tag_name: string; assets: ReleaseAsset[]; prerelease?: boolean; draft?: boolean }
type Target = 'desktop' | 'host'

/** Public releases use GitHub's stable feed. Beta follows published prereleases from the same repository. */
export function releaseFeed(channel: UpdateChannel): string {
  return channel === 'beta' ? `${RELEASES}?per_page=50` : `${RELEASES}/latest`
}

function versionOf(value: string): number[] | undefined {
  const match = VERSION.exec(value)
  if (!match) return
  const version = match.slice(1, 4).map(Number).concat(match[4] === undefined ? Infinity : Number(match[4]))
  if (version.slice(0, match[4] === undefined ? 3 : 4).every(Number.isSafeInteger)) return version
}

export function newer(candidate: string, current: string): boolean {
  const next = versionOf(candidate), installed = versionOf(current)
  if (!next || !installed) return false
  const firstDifference = next.findIndex((part, index) => part !== installed[index])
  return firstDifference >= 0 && next[firstDifference] > installed[firstDifference]
}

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

function published(value: unknown, channel: UpdateChannel): value is Release {
  if (!value || typeof value !== 'object') return false
  const release = value as Partial<Release>
  if (release.draft || typeof release.tag_name !== 'string' || !Array.isArray(release.assets) || !release.tag_name.startsWith('v')) return false
  const version = versionOf(release.tag_name)
  return !!version && (channel === 'beta' ? release.prerelease === true && version[3] !== Infinity
    : release.prerelease !== true && version[3] === Infinity)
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
      const response = await this.options.fetch(this.options.releases ?? releaseFeed(this.channel), {
        headers: { Accept: 'application/vnd.github+json' }, signal: AbortSignal.timeout(20_000)
      })
      if (response.status === 404 && this.channel === 'stable') {
        this.set({ phase: 'none', checkedAt, message: 'No public release is available yet.' })
        return
      }
      if (!response.ok) throw new Error(`The release list answered ${response.status}.`)
      const document: unknown = await response.json()
      if ((!Array.isArray(document) && !document) || typeof document !== 'object') throw new Error('The release list is unavailable.')
      const candidates = (Array.isArray(document) ? document : [document])
        .filter((item): item is Release => published(item, this.channel) && newer(item.tag_name, this.options.current))
        .sort((a, b) => newer(a.tag_name, b.tag_name) ? -1 : newer(b.tag_name, a.tag_name) ? 1 : 0)
      for (const release of candidates) {
        const assets = release.assets.filter(asset => asset && typeof asset.name === 'string' && typeof asset.browser_download_url === 'string')
        const build = assetFor(this.platform, this.arch, assets, release.tag_name, this.options.target)
        const manifest = assets.find(asset => asset.name === MANIFEST)
        const signature = assets.find(asset => asset.name === MANIFEST + '.sig')
        if (!build || !manifest || !signature) continue
        await this.stage(release.tag_name, build, manifest, signature, checkedAt)
        return
      }
      this.set({ phase: 'none', checkedAt, ...(candidates.length ? { message: 'The newer release has no signed update for this installation.' } : {}) })
    } catch (error) {
      this.set({ phase: 'failed', checkedAt, message: (error as Error).message })
    }
  }

  private async download(asset: ReleaseAsset, timeout: number): Promise<Buffer> {
    const response = await this.options.fetch(asset.browser_download_url, { signal: AbortSignal.timeout(timeout) })
    if (!response.ok) throw new Error(`The download answered ${response.status}.`)
    return Buffer.from(await response.arrayBuffer())
  }

  private async downloadInstaller(build: ReleaseAsset, staging: string, total: number, digest: string, progress: (received: number) => void): Promise<boolean> {
    const file = await fs.open(staging, 'wx', 0o600)
    try {
      const response = await this.options.fetch(build.browser_download_url, { signal: AbortSignal.timeout(240_000) })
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
    } finally { await file.close() }
  }

  private async stage(tag: string, build: ReleaseAsset, manifest: ReleaseAsset, signature: ReleaseAsset, checkedAt: number): Promise<void> {
    const version = tag.slice(1)
    const [metadata, proof] = await Promise.all([this.download(manifest, 20_000), this.download(signature, 20_000)])
    if (!verifySignature('sha256', metadata, this.options.key, proof)) {
      this.set({ phase: 'refused', version, checkedAt, message: 'Togle could not verify the release signature.' })
      return
    }
    const release = JSON.parse(metadata.toString('utf8')) as { schema?: number; tag?: string; assets?: Record<string, { sha256?: string; size?: number }> } | null
    const entry = release?.assets?.[build.name]
    if (release?.schema !== 1 || release.tag !== tag || typeof entry?.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(entry.sha256) ||
      typeof entry.size !== 'number' || !Number.isSafeInteger(entry.size) || entry.size <= 0) {
      this.set({ phase: 'refused', version, checkedAt, message: 'The signed release details do not match this installer.' })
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
