import path from 'node:path'
import { remoteFolderPath, type RemoteTaskGroup } from '@shared/reach'
import type { TaskView } from '@shared/runner'
import { madeKey, ownGroupOf, projectFolderOf, projectKeyOf, type TaskGroups } from '@shared/task-groups'
import { hideSecrets } from './share'
import { sharedFolderRef } from './folders'

export type HostGroup = { key: string; folder?: string; group: RemoteTaskGroup }

export function shareGroupList(tasks: TaskView[], arrangement: TaskGroups, root: string, subfolders: boolean, idFor: (key: string) => string): HostGroup[] {
  const made = new Map(arrangement.made.map(group => [madeKey(group.id), group]))
  const places = new Map<string, HostGroup>()
  const scope = projectKeyOf(root, process.platform)
  const projectInScope = (folder: string): boolean => {
    if (!path.isAbsolute(folder)) return false
    const relative = path.relative(root, folder)
    return relative === '' || (subfolders && relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative))
  }
  const add = (key: string, kind: RemoteTaskGroup['kind'], name: string, folder?: string): HostGroup => {
    const ref = folder ? sharedFolderRef(root, folder) : undefined
    const readableRoot = path.basename(root) || 'Shared folder'
    const where = ref ? [readableRoot, ...ref.split('/').slice(0, -1)].join('/') : 'Shared folder'
    const row = {
      key, folder,
      group: { id: idFor(key), kind, name: hideSecrets(name).slice(0, 120), tasks: [] as string[],
        ...(folder ? { startIn: hideSecrets(path.basename(folder) || 'Shared project').slice(0, 120) } : {}),
        ...(ref !== undefined ? { startFolder: ref } : {}),
        ...(kind === 'project' && ref !== undefined ? { where: hideSecrets(where).slice(0, 180) } : {}) }
    }
    places.set(key, row)
    return row
  }
  for (const [key, group] of made) {
    if (group.workspace && projectKeyOf(group.workspace, process.platform) === scope) add(key, 'made', group.name, root)
  }
  for (const task of tasks) {
    const own = ownGroupOf(task, process.platform)
    const placed = arrangement.placed[task.key]?.group
    const placedGroup = placed && made.get(placed)
    const group = placedGroup && (!placedGroup.workspace || projectKeyOf(placedGroup.workspace, process.platform) === scope) ? placed!
      : placed?.startsWith('project:') && projectInScope(placed.slice(8)) ? placed : placed === 'everyday' ? placed : own
    const kind = group === 'scheduled' || group === 'everyday' ? group : made.has(group) ? 'made' : 'project'
    const project = group === own ? projectFolderOf(task.folder) : group.slice(8)
    const name = made.get(group)?.name ?? arrangement.names[group] ?? (kind === 'scheduled' ? 'Scheduled' : kind === 'everyday' ? 'Everyday' : path.basename(project) || 'Shared project')
    const folder = kind === 'project' ? (projectInScope(project) ? project : undefined) : kind === 'scheduled' ? undefined : root
    const row = places.get(group) ?? add(group, kind, name, folder)
    row.group.tasks.push(task.key)
  }
  return [...places.values()].sort((a, b) => Number(b.group.kind === 'made') - Number(a.group.kind === 'made') || a.group.name.localeCompare(b.group.name)).slice(0, 90)
}

export function receivedGroups(value: unknown): RemoteTaskGroup[] | undefined {
  if (!Array.isArray(value)) return
  return value.slice(0, 90).filter(group => group && typeof group.id === 'string' && /^[A-Za-z0-9_-]{43}$/.test(group.id) &&
    typeof group.name === 'string' && group.name.length > 0 && group.name.length <= 120 &&
    ['made', 'project', 'everyday', 'scheduled'].includes(group.kind) &&
    Array.isArray(group.tasks) && group.tasks.length <= 60 && group.tasks.every((key: unknown) => typeof key === 'string' && key.length <= 600) &&
    (group.startIn === undefined || typeof group.startIn === 'string' && group.startIn.length <= 120) &&
    (group.startFolder === undefined || remoteFolderPath(group.startFolder)) &&
    (group.where === undefined || typeof group.where === 'string' && group.where.length <= 180))
}
