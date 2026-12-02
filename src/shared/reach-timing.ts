import type { PhoneSessionReport } from './phone-report'
import type { RelayAdmissionTiming } from './cloudflare-client'

export interface ConnectionTiming {
  kind: 'connection'
  device: 'computer' | 'server' | 'phone'
  attempt: number
  outcome: 'admission-failed' | 'socket-closed' | 'refused' | 'welcome'
  retryWaitMs?: number
  admissionMs?: number
  upgradeMs?: number
  challengeMs?: number
  proofMs?: number
  elapsedMs: number
}

export interface ConversationTiming {
  receivedToRendererMs: number
  rendererToCommitMs: number
  commitToFrameMs: number
}

export interface AdmissionTiming extends RelayAdmissionTiming {
  kind: 'admission'
  device: ConnectionTiming['device']
  accountTokenMs?: number
}

export interface SessionReadResult {
  report: PhoneSessionReport
  receivedAt?: number
}

// Electron's main and renderer processes have different performance.now() origins.
export const reachTime = (): number => performance.timeOrigin + performance.now()
