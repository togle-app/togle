// Coalesce saves while an upload is in flight. A busy host gets the newest bundle once it can hand off.
export function syncQueue(sync, signal, { debounce = 400, retry = 15_000, onError = console.error } = {}) {
  let timer, active = false, requested = false
  const schedule = ms => {
    clearTimeout(timer)
    if (!signal.aborted && !active) timer = setTimeout(drain, ms)
  }
  async function drain() {
    if (signal.aborted || active) return
    requested = false
    active = true
    let wait = debounce
    try { await sync() }
    catch (error) {
      if (!signal.aborted) onError(error.message)
      if (error.code === 75) { requested = true; wait = retry }
    } finally {
      active = false
      if (requested) schedule(wait)
    }
  }
  signal.addEventListener('abort', () => clearTimeout(timer), { once: true })
  return (immediate = false) => {
    requested = true
    schedule(immediate ? 0 : debounce)
  }
}
