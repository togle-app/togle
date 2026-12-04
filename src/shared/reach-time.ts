export const REQUEST_TIME_ERROR = 'This request arrived outside its time window. Check the date and time on both devices, then try again.'

/** Renew a week-long pass early so a device has several days to receive the new pass. */
export const RENEW_WITHIN_MS = 5 * 86_400_000

export const RELAY_RETRY_DELAYS = [1_000, 2_000, 5_000, 10_000, 12_500]
export const CLOUDFLARE_RETRY_DELAYS = [250, ...RELAY_RETRY_DELAYS.slice(1)]
export const RELAY_HANDSHAKE_TIMEOUT_MS = 15_000
export const RESUME_TIMEOUT_MS = 5_000

export function startRefreshTimer(refresh: () => void, interval: number) {
  let timer: ReturnType<typeof setInterval> | undefined = setInterval(refresh, interval)
  return {
    reset() {
      if (timer === undefined) return
      clearInterval(timer)
      timer = setInterval(refresh, interval)
    },
    stop() {
      clearInterval(timer)
      timer = undefined
    }
  }
}

export function requestIsFresh(at: number, now: number, windowMs: number): boolean {
  return Number.isFinite(at) && Math.abs(now - at) <= windowMs
}

/** Electron may prefix the error with the name of the IPC call. */
export function requestTimeMessage(error: unknown): string | undefined {
  if (error instanceof Error && error.message.endsWith(REQUEST_TIME_ERROR)) return REQUEST_TIME_ERROR
}
