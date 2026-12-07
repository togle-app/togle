import type { HostUpdateStatus, UpdateChannel } from './updates'

const RELEASES = 'https://api.github.com/repos/togle-app/togle/releases'
const VERSION = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.(0|[1-9]\d*))?$/
export const UPDATE_MANIFEST = 'togle-update.json'

export interface ReleaseAsset { name: string; browser_download_url: string }
interface Release { tag_name: string; assets: ReleaseAsset[]; prerelease?: boolean; draft?: boolean }
export interface SignedAsset { sha256: string; size: number }

export function releaseFeed(channel: UpdateChannel): string {
  return channel === 'beta' ? `${RELEASES}?per_page=50` : `${RELEASES}/latest`
}

export function versionOf(value: string): number[] | undefined {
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

function published(value: unknown, channel: UpdateChannel): value is Release {
  if (!value || typeof value !== 'object') return false
  const release = value as Partial<Release>
  if (release.draft || typeof release.tag_name !== 'string' || !Array.isArray(release.assets) || !release.tag_name.startsWith('v')) return false
  const version = versionOf(release.tag_name)
  return !!version && (channel === 'beta' ? release.prerelease === true && version[3] !== Infinity
    : release.prerelease !== true && version[3] === Infinity)
}

export function releaseCandidates(document: unknown, channel: UpdateChannel, current: string): Release[] {
  if (!document || typeof document !== 'object') throw new Error('The release list is unavailable.')
  return (Array.isArray(document) ? document : [document])
    .filter((item): item is Release => published(item, channel) && newer(item.tag_name, current))
    .sort((a, b) => newer(a.tag_name, b.tag_name) ? -1 : newer(b.tag_name, a.tag_name) ? 1 : 0)
}

/** Call after verifying the signature over the original manifest bytes. */
export function signedAsset(document: unknown, tag: string, name: string): SignedAsset | undefined {
  if (!document || typeof document !== 'object') return
  const release = document as { schema?: unknown; tag?: unknown; assets?: Record<string, Partial<SignedAsset>> }
  const entry = release.assets?.[name]
  if (release.schema !== 1 || release.tag !== tag || typeof entry?.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(entry.sha256) ||
      typeof entry.size !== 'number' || !Number.isSafeInteger(entry.size) || entry.size <= 0) return
  return { sha256: entry.sha256, size: entry.size }
}

export function isHostUpdateStatus(value: unknown): value is HostUpdateStatus {
  if (!value || typeof value !== 'object') return false
  const state = value as Partial<HostUpdateStatus>
  return typeof state.current === 'string' && !!versionOf(state.current) && typeof state.canUpdate === 'boolean' &&
    (state.available === undefined || (typeof state.available === 'string' && newer(state.available, state.current))) &&
    (state.phase === 'none' || state.phase === 'checking' || state.phase === 'available' || state.phase === 'queued' ||
      state.phase === 'installing' || state.phase === 'failed')
}
