import type { RemoteTask } from '@shared/reach'

export const RECEIVED_TASK_LIMIT = 60

export type TaskChanges = { changed: RemoteTask[]; order?: string[] }

export function taskChanges(previous: RemoteTask[], tasks: RemoteTask[]): TaskChanges | undefined {
  const known = new Map(previous.map(task => [task.key, JSON.stringify(task)]))
  const order = tasks.map(task => task.key)
  if (known.size !== previous.length || new Set(order).size !== tasks.length) return
  const changed = tasks.filter(task => known.get(task.key) !== JSON.stringify(task))
  // When the order changes, the new order also identifies additions and removals.
  const sameOrder = order.length === previous.length && order.every((key, index) => key === previous[index].key)
  return sameOrder ? { changed } : { changed, order }
}

export function applyTaskChanges(previous: RemoteTask[], changes: TaskChanges): RemoteTask[] | undefined {
  if (previous.some(task => !task || typeof task.key !== 'string')) return
  const { changed, order = previous.map(task => task.key) } = changes
  if (!Array.isArray(changed) || changed.length > RECEIVED_TASK_LIMIT || !Array.isArray(order) || order.length > RECEIVED_TASK_LIMIT) return
  const keys = new Set(order)
  if (keys.size !== order.length || order.some(key => typeof key !== 'string' || !key)) return
  const tasks = new Map(previous.map(task => [task.key, task]))
  const updated = new Set<string>()
  for (const task of changed) {
    if (!task || !keys.has(task.key) || updated.has(task.key)) return
    tasks.set(task.key, task)
    updated.add(task.key)
  }
  const next: RemoteTask[] = []
  for (const key of order) {
    const task = tasks.get(key)
    if (!task) return
    next.push(task)
  }
  return next
}
