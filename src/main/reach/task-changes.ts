import type { RemoteTask } from '@shared/reach'
import { isTaskList, RECEIVED_TASK_LIMIT, taskKey } from './task-summaries'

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

export function validTaskChanges({ changed, order }: TaskChanges): boolean {
  if (!isTaskList(changed)) return false
  if (order === undefined) return true
  if (!Array.isArray(order) || order.length > RECEIVED_TASK_LIMIT || !order.every(taskKey)) return false
  const keys = new Set(order)
  return keys.size === order.length && changed.every(task => keys.has(task.key))
}

/** Apply validated changes to the exact list they were based on. */
export function applyTaskChanges(previous: RemoteTask[], { changed, order = previous.map(task => task.key) }: TaskChanges): RemoteTask[] | undefined {
  const keys = new Set(order)
  const tasks = new Map(previous.map(task => [task.key, task]))
  for (const task of changed) {
    if (!keys.has(task.key)) return
    tasks.set(task.key, task)
  }
  const next: RemoteTask[] = []
  for (const key of order) {
    const task = tasks.get(key)
    if (!task) return
    next.push(task)
  }
  return next
}
