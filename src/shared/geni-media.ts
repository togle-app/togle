import type { GeniTarget } from './geni'

/** Electron main window only. Deliberately absent from the device protocol. */
export type MeetingScreen = { id: string; name: string; width: number; height: number; preview?: string }
export type MeetingPicture = { id: string; preview: string; screen: string; at: number }
export type MeetingClip = { id: string; call: string; at: number; title: string; duration: number; bytes: number }
export type MeetingMedia =
  | { op: 'screens'; preview: boolean }
  | { op: 'monitor'; call: string; screen?: string; epoch: string }
  | { op: 'picture'; call: string; area: boolean; screen?: string }
  | { op: 'discard'; id: string }
  | { op: 'send'; call: string; picture: string; target: GeniTarget; text: string; epoch: string }
  | { op: 'clips'; call?: string }
  | { op: 'record'; call: string; consent: true }
  | { op: 'append'; id: string; data: Uint8Array }
  | { op: 'stop'; id: string }
  | { op: 'audio'; id: string }
  | { op: 'delete'; id: string }
export type MeetingMediaResult = {
  screens?: MeetingScreen[]
  monitor?: MeetingScreen
  picture?: MeetingPicture
  recording?: string
  clips?: MeetingClip[]
  audio?: Uint8Array
  message?: string
}
