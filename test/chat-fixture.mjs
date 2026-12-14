/** Provide an already-read conversation to the same host code that serves both clients. */
export function sharedSession(runner, entries) {
  const task = {
    key: runner + ':example', id: 'example', runner, agent: runner, title: 'Example', folder: '.',
    state: 'idle', mine: true, commandsRunning: false, pending: [], updatedAt: 1700000000000
  }
  const source = {
    detail: async () => ({ task, log: [] }),
    history: async () => ({ entries }),
    model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
    limits: () => []
  }
  const query = { kind: 'session', task: task.key, view: 'chat', since: null, longReplies: true, pictures: true }
  return { task, source, query }
}
