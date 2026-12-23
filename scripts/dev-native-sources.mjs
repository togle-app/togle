import { createHash } from 'node:crypto'
import { readdir, readFile, watch } from 'node:fs/promises'
import { join, sep } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { syncQueue } from './dev-watch.mjs'

const ignored = /(?:^|[/\\])(?:\.|(?:target|node_modules|dist|build|tests)(?:[/\\]|$))|(?:~|\.sw[pox]|\.tmp)$/

// Read only the small, explicitly selected source trees, never target or build
// outputs. A relink can change a Windows binary even when no source bytes changed.
async function revision(root, sources, signal) {
  const paths = []
  async function scan([folder, recursive, include], prefix = '') {
    const entries = await readdir(join(root, folder, prefix), { withFileTypes: true })
    for (const entry of entries) {
      const file = join(prefix, entry.name)
      if (ignored.test(file)) continue
      if (entry.isFile() && include.test(file)) paths.push(join(folder, file))
      if (recursive && entry.isDirectory()) await scan([folder, recursive, include], file)
    }
  }
  await Promise.all(sources.map(source => scan(source)))
  return digestNativeFiles(root, paths.sort(), signal)
}

export async function digestNativeFiles(root, files, signal) {
  const hash = createHash('sha256')
  for (let start = 0; start < files.length; start += 32) {
    const batch = files.slice(start, start + 32)
    const data = await Promise.all(batch.map(file => readFile(join(root, file), { signal })))
    for (const [index, file] of batch.entries()) {
      hash.update(JSON.stringify([file.split(sep).join('/'), data[index].length]))
      hash.update(data[index])
    }
  }
  return hash.digest('hex')
}

// Native events keep normal saves fast. A periodic comparison catches a missed
// notification (for example, when an editor replaces a whole source folder).
// An unchanged failed compile is retried only on an explicit save or a retryable
// tool error. The timer never causes a build while the tree stays unchanged.
export async function watchNativeSources(root, sources, signal, rebuild, options = {}) {
  const { checkInterval = 20_000, watchFiles = watch, onError = console.error } = options
  const stop = new AbortController()
  const current = signal ? AbortSignal.any([signal, stop.signal]) : stop.signal
  let active, applied, seen, generation = 0
  function changed() {
    generation++
    refresh()
  }

  async function apply() {
    let started = generation
    const superseded = () => current.aborted || generation !== started
    const key = await revision(root, sources, current)
    if (superseded()) return
    seen = key
    if (key === applied) return
    // Confirm the first finished build against the actual file contents,
    // including a save that did not produce an OS event. The readiness loop
    // can call this repeatedly while the editor has an unsaved draft.
    let confirmed = false
    async function changedAfterBuild() {
      if (current.aborted) return true
      if (confirmed && !superseded()) return false
      const observed = generation
      const now = await revision(root, sources, current)
      if (current.aborted || generation !== observed) return true
      if (now !== key) {
        if (!superseded()) changed()
        return true
      }
      started = observed
      confirmed = true
      return false
    }
    applied = undefined
    await rebuild(current, superseded, changedAfterBuild)
    if (!superseded()) applied = key
  }
  const refresh = syncQueue(() => (active = apply()), current, options)
  async function pause() {
    try { await delay(checkInterval, undefined, { signal: current }) }
    catch (error) { if (!current.aborted) throw error }
  }
  async function reconcile() {
    let unavailable = false
    while (!current.aborted) {
      await pause()
      if (current.aborted) return
      const before = generation
      try {
        const key = await revision(root, sources, current)
        if (current.aborted) return
        unavailable = false
        if (generation === before && key !== seen) {
          seen = key
          changed()
        } else if (generation === before && key === applied && options.onStable) {
          await options.onStable(current, () => current.aborted || generation !== before || key !== applied)
        }
      } catch (error) {
        if (!current.aborted && !unavailable) onError(error.message)
        unavailable = true
      }
    }
  }
  async function observe([folder, recursive, include]) {
    let warned = false
    while (!current.aborted) {
      try {
        for await (const { filename, eventType } of watchFiles(join(root, folder), { recursive, signal: current })) {
          warned = false
          if (filename && (ignored.test(filename) ||
            (!include.test(filename) && !(recursive && eventType === 'rename')))) continue
          changed()
        }
      } catch (error) {
        // A missing or replaced directory must not shut down the Dev stack.
        if (!current.aborted && !warned) onError(`Watching ${folder} by content until notifications recover. ${error.message}`)
        warned = true
      }
      if (!current.aborted) await pause()
    }
  }
  try {
    const watchers = sources.map(observe)
    refresh(true)
    await Promise.all([...watchers, reconcile()])
  } finally {
    stop.abort()
    await active?.catch(() => {})
  }
}
