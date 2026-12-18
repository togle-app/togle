import { watch } from 'node:fs/promises'
import { join } from 'node:path'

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

export async function follow(root, signal, { phone, host }) {
  const refreshPhone = phone && syncQueue(phone, signal)
  const refreshHost = host && syncQueue(host, signal)
  async function observe(folder) {
    try {
      for await (const { filename } of watch(join(root, folder), { recursive: true, signal })) {
        if (!filename || !/\.(?:[mc]?js|tsx?)$/.test(filename)) continue
        // The mobile device library bundles parts of desktop Reach as well as the shared protocol.
        if (refreshPhone && (folder !== 'src/main' || /^reach[/\\]/.test(filename))) refreshPhone()
        if (refreshHost && folder !== 'mobile/device-core') refreshHost()
      }
    } catch (error) { if (!signal.aborted) throw error }
  }
  const folders = ['src/main', 'src/shared']
  if (phone) folders.push('mobile/device-core')
  const watchers = folders.map(observe)
  refreshHost?.(true)
  await Promise.all(watchers)
}
