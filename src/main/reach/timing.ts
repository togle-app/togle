import type { AdmissionTiming, ConnectionTiming, ConversationTiming } from '@shared/reach-timing'

/** Local diagnostics only. Neither account identifiers nor task data belong here. */
export const logReachTiming = process.env.TOGLE_REACH_TIMINGS === '1'
  ? (value: ConnectionTiming | AdmissionTiming | ({ kind: 'conversation' } & ConversationTiming)): void => {
    console.info('[reach timing]', JSON.stringify(value))
  }
  : undefined
