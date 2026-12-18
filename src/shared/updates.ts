/** Where Togle's own update stands: none set up (no release key), up to date, checking, downloading, ready to install,
 * refused (not signed by the release key) or failed. */
export type UpdatePhase = 'off' | 'none' | 'checking' | 'available' | 'downloading' | 'ready' | 'refused' | 'failed'
export type UpdateChannel = 'stable' | 'beta'
export interface UpdateState {
  phase: UpdatePhase
  channel: UpdateChannel | 'dev'
  current: string
  canInstallOnQuit: boolean
  version?: string
  download?: { received: number; total: number }
  message?: string
  checkedAt?: number
}

export type HostUpdateMode = 'now' | 'when-idle'
export interface HostUpdateStatus {
  current: string
  available?: string
  phase: 'none' | 'checking' | 'available' | 'queued' | 'installing' | 'failed'
  canUpdate: boolean
}
