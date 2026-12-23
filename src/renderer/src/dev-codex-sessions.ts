import { CODEX_THREAD_IN_USE, taskHandoffProblem, type TaskView } from '@shared/runner'

const STORAGE = 'togle.dev.openCodexSessions'
const KEY = /^codex(?:-p-[a-f0-9]{20})?:[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i

// Only the main Dev window observes local sessions. The normal open action
// rechecks the saved account binding in the host immediately before resume.
// No prompts, account data, permission decisions or shell commands are saved.
export function devCodexSessions(storage: Pick<Storage, 'getItem' | 'setItem'>, open: (key: string) => Promise<unknown>) {
  const restore = new Set<string>()
  try {
    const keys: unknown = JSON.parse(storage.getItem(STORAGE) ?? '[]')
    if (Array.isArray(keys)) {
      for (const key of keys) if (typeof key === 'string' && KEY.test(key)) restore.add(key)
    }
  } catch { /* Missing or invalid window state starts with no sessions. */ }

  // The first list can arrive before Codex has checked each profile's login.
  const deadline = Date.now() + 60_000
  let previous: string | undefined
  return (tasks: TaskView[]) => {
    if (Date.now() >= deadline) restore.clear()
    const active: string[] = []
    for (const task of tasks) {
      const { key } = task
      if (!KEY.test(key) || key !== task.runner + ':' + task.id) continue
      if (!task.origin || task.signedOut || task.background || task.setup || task.schedule ||
          task.pid || task.sessionId && task.sessionId !== task.id || task.waitingFor === CODEX_THREAD_IN_USE) {
        restore.delete(key)
        continue
      }
      if (task.mine) {
        restore.delete(key)
        if (task.screen && task.terminal && !task.accountChanged) active.push(key)
        continue
      }
      if (task.accountChanged || !restore.delete(key)) continue
      if (task.job || task.waitingFor || task.pending.length || task.commandsRunning || taskHandoffProblem(task)) continue
      // Consume the previous launch's entry before any async work. A failed
      // resume or a later explicit close must never start a reopening loop.
      void open(key).catch(() => {})
    }
    const current = JSON.stringify([...active, ...restore].sort())
    if (current !== previous) {
      try {
        storage.setItem(STORAGE, current)
        previous = current
      } catch { /* The session still works without persistent window state. */ }
    }
  }
}
