/** The host groups tool output into a sentence. Keep older hosts' plain descriptions intact. */
export function chatWorkSummary(text: string): { count?: string; detail: string } {
  const match = /^(\d+ steps?): (.+)$/.exec(text)
  return match ? { count: match[1], detail: match[2] } : { detail: text }
}

/** Group streaming fragments until another speaker or a stretch of work intervenes. */
export function startsReply(previous?: { kind: string }): boolean {
  return previous?.kind !== 'agent'
}

/** One transient line below the thread. A final answer can arrive just before the idle event. */
export function chatTurnStatus(state: string, progress: string | undefined, answered: boolean): string | undefined {
  if (state === 'waiting') return progress || 'Waiting for you'
  if (state === 'working' && (progress || !answered)) return progress || 'Working'
}

/** A brief is plain text. Keep formatting, links and larger requests in the conversation. */
export function isPlainBrief(text: string): boolean {
  return text.length <= 280 && !!text.trim() && !/[\r\n`*~_#|<>[\]]|https?:\/\/|^\s*(?:[-+]|\d+\.)\s/i.test(text)
}

/** An elapsed duration on a running turn or step. */
export function chatClock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000))
  const two = (value: number): string => String(value).padStart(2, '0')
  const hours = Math.floor(seconds / 3600)
  const minutes = Math.floor(seconds / 60) % 60
  return hours ? `${hours}:${two(minutes)}:${two(seconds % 60)}` : `${minutes}:${two(seconds % 60)}`
}
