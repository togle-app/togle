export const REQUEST_TIME_ERROR = 'This request arrived outside its time window. Check the date and time on both devices, then try again.'

export function requestIsFresh(at: number, now: number, windowMs: number): boolean {
  return Number.isFinite(at) && Math.abs(now - at) <= windowMs
}

/** Electron may prefix the error with the name of the IPC call. */
export function requestTimeMessage(error: unknown): string | undefined {
  if (error instanceof Error && error.message.endsWith(REQUEST_TIME_ERROR)) return REQUEST_TIME_ERROR
}
