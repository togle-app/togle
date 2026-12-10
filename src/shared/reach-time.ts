export const REQUEST_TIME_ERROR = 'This request arrived outside its time window. Check the date and time on both devices, then try again.'

/** Renew a week-long pass early so a device has several days to receive the new pass. */
export const RENEW_WITHIN_MS = 5 * 86_400_000

/**
 * How far ahead of this device's clock the clock that signed a pass or a removal may run. A person's devices and the relay
 * differ by seconds, so what one of them signs now can look to another as if it starts in a moment.
 */
export const CLOCK_AHEAD_MS = 60_000

export const RELAY_RETRY_DELAYS = [1_000, 2_000, 5_000, 10_000, 12_500]
export const CLOUDFLARE_RETRY_DELAYS = [250, ...RELAY_RETRY_DELAYS.slice(1)]
export const RELAY_HANDSHAKE_TIMEOUT_MS = 15_000
export const RESUME_TIMEOUT_MS = 5_000
export const NETWORK_CHECK_TIMEOUT_MS = 2_000
export const CHAT_PREVIEW_WAIT_MS = 180
const CHAT_UPDATE_INTERVAL_MS = 2_000

/** Read the first streaming update immediately and combine the rest until the next read. */
export function coalesceChatReads(read: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let queued = false

  function cancel() {
    clearTimeout(timer)
    timer = undefined
    queued = false
  }

  function request(coalesce = false) {
    if (!coalesce) cancel()
    else if (timer !== undefined) {
      queued = true
      return
    } else {
      timer = setTimeout(() => {
        timer = undefined
        if (!queued) return
        queued = false
        request(true)
      }, CHAT_UPDATE_INTERVAL_MS)
    }
    read()
  }

  return { request, cancel }
}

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
