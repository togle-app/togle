// The person's own arrangement of the Agents list, over the one Togle makes by itself: the groups they made, the names they
// gave groups, the tasks they moved, and the subject headings they folded. Main keeps it (titles.ts); the window shows a
// change at once, laid over what main last sent. Both apply a change with applyGroupChange, so the two agree.

/** A group's key: a made group is `made:<id>`, a project `project:<its folder, as projectKey gives it>`, and `everyday`, `scheduled`. */
export interface TaskGroups {
  /** The groups the person made, in the order they made them. */
  made: { id: string; name: string; workspace?: string }[]
  /** Names the person gave Togle's own groups, by key. A made group's name is on it. */
  names: Record<string, string>
  /** The tasks the person moved, by task key: the group they put each in, and the subject there when they dropped it on one. */
  placed: Record<string, { group: string; subject?: string }>
  /**
   * The subject headings the person folded: the group and the heading's name. Kept here, not in the window, because Togle's
   * sorting can give a heading another name, and the fold goes with it (rename-subject). A group's own fold is the window's.
   */
  folded: { group: string; subject: string }[]
  /** Folds of headings in the Earlier part of the list. */
  earlierFolded: { group: string; subject: string }[]
  /** Session visibility on this computer. A removed session stays hidden if the agent lists it again. */
  visibility?: Record<string, 'archived' | 'removed'>
}

export type GroupChange =
  | { kind: 'make'; id: string; name: string; workspace?: string }
  /** An empty name gives a group of Togle's back its own name; a made group keeps the one it had. */
  | { kind: 'rename'; group: string; name: string }
  /** A made group goes, and the tasks in it go back to where Togle puts them. */
  | { kind: 'remove'; group: string }
  | { kind: 'place'; task: string; group: string; subject?: string }
  /** The task goes back to where Togle puts it. */
  | { kind: 'put-back'; task: string }
  /** Togle's sorting gave a subject in one of its groups another name: the tasks the person dropped on it follow it, and so does its fold. */
  | { kind: 'rename-subject'; group: string; from: string; to: string }
  /** A subject heading folded, or opened again. */
  | { kind: 'fold-subject'; group: string; subject: string; folded: boolean; earlier?: boolean }
  | { kind: 'session-visibility'; task: string; visibility: 'archived' | 'removed' | 'active' }

export const NO_GROUPS: TaskGroups = { made: [], names: {}, placed: {}, folded: [], earlierFolded: [] }
export const madeKey = (id: string): string => `made:${id}`

/** Whether the person folded this heading in this group (a heading's name in another case is the same heading). */
const hasFold = (folds: TaskGroups['folded'], group: string, subject: string): boolean =>
  folds.some((at) => at.group === group && at.subject.toLowerCase() === subject.toLowerCase())
export const subjectFolded = (groups: TaskGroups, group: string, subject: string, earlier = false): boolean =>
  hasFold(earlier ? groups.earlierFolded : groups.folded, group, subject)

/** A project's key, from its folder: no slash at the end, and on Windows in lower case, where a folder's case does not count. */
export const projectKeyOf = (folder: string, platform: string): string => {
  const clean = folder.replace(/[\\/]+$/, '')
  return platform === 'win32' ? clean.toLowerCase() : clean
}

/**
 * The folder a project is, from the folder an agent works in. A copy of a project that Claude Code makes for a session
 * (`<project>/.claude/worktrees/<name>`, or a folder inside it) belongs to the project it was copied from; any other folder is its own.
 * Only the grouping uses this: a task's own folder stays what it is, because resuming and handing back need the real one.
 */
export const projectFolderOf = (folder: string): string => {
  const copy = /^(.+?)[\\/]\.claude[\\/]worktrees[\\/][^\\/]+(?:[\\/].*)?$/i.exec(folder.replace(/[\\/]+$/, ''))
  return copy ? copy[1] : folder
}

/** The place named for the agent sorting a task: its project's folder name, or Everyday. */
export function placeWords(place: string, folder: string): string {
  if (place === 'everyday') return 'Everyday (work outside any project)'
  return `project ${folder.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || folder}`
}

/** The group Togle puts a task in by itself: Scheduled for a scheduled job, Everyday for work outside any project, else its project. */
export function ownGroupOf(task: { schedule?: string; outsideProject?: boolean; folder: string }, platform: string): string {
  if (task.schedule) return 'scheduled'
  if (task.outsideProject || !task.folder) return 'everyday'
  return `project:${projectKeyOf(projectFolderOf(task.folder), platform)}`
}

const MOST_MADE = 50
const MOST_PLACED = 2000
const MOST_FOLDED = 200
const NAME_MOST = 60
const KEY_MOST = 600
const ID = /^[a-z0-9-]{4,40}$/

const nameOf = (text: unknown): string => (typeof text === 'string' ? text.replace(/\s+/g, ' ').trim().slice(0, NAME_MOST) : '')
const keyOf = (text: unknown): string => (typeof text === 'string' && text.length > 0 && text.length <= KEY_MOST ? text : '')

/** A change applied. What does not fit (no name, an unknown group, too many) changes nothing, and the same arrangement comes back. */
export function applyGroupChange(groups: TaskGroups, change: GroupChange): TaskGroups {
  switch (change?.kind) {
    case 'session-visibility': {
      const key = keyOf(change.task)
      const current = groups.visibility ?? {}
      if (!key || !key.includes(':') || (change.visibility !== 'active' && change.visibility !== 'archived' && change.visibility !== 'removed')) return groups
      const previous = Object.hasOwn(current, key) ? current[key] : 'active'
      if (previous === change.visibility || (previous === 'active' && Object.keys(current).length >= MOST_PLACED)) return groups
      const visibility = { ...current }
      if (change.visibility === 'active') delete visibility[key]
      else visibility[key] = change.visibility
      if (Object.keys(visibility).length) return { ...groups, visibility }
      const { visibility: _empty, ...active } = groups
      return active
    }
    case 'make': {
      const name = nameOf(change.name)
      if (!ID.test(String(change.id)) || !name || groups.made.length >= MOST_MADE || groups.made.some((group) => group.id === change.id)) return groups
      const workspace = keyOf(change.workspace)
      return { ...groups, made: [...groups.made, { id: change.id, name, ...(workspace ? { workspace } : {}) }] }
    }
    case 'rename': {
      const group = keyOf(change.group)
      const name = nameOf(change.name)
      if (!group) return groups
      if (group.startsWith('made:')) {
        const id = group.slice('made:'.length)
        if (!name || !groups.made.some((made) => made.id === id)) return groups
        return { ...groups, made: groups.made.map((made) => (made.id === id ? { ...made, name } : made)) }
      }
      const names = { ...groups.names }
      if (name) names[group] = name
      else delete names[group]
      return { ...groups, names }
    }
    case 'remove': {
      const group = keyOf(change.group)
      if (!group.startsWith('made:') || !groups.made.some((made) => madeKey(made.id) === group)) return groups
      return {
        ...groups,
        made: groups.made.filter((made) => madeKey(made.id) !== group),
        placed: Object.fromEntries(Object.entries(groups.placed).filter(([, at]) => at.group !== group)),
        folded: groups.folded.filter((at) => at.group !== group),
        earlierFolded: groups.earlierFolded.filter((at) => at.group !== group)
      }
    }
    case 'place': {
      const task = keyOf(change.task)
      const group = keyOf(change.group)
      if (!task || !group || group === 'scheduled') return groups
      if (group.startsWith('made:') && !groups.made.some((made) => madeKey(made.id) === group)) return groups
      const subject = nameOf(change.subject)
      const placed = { ...groups.placed }
      delete placed[task]
      placed[task] = subject ? { group, subject } : { group }
      const keys = Object.keys(placed)
      for (const old of keys.slice(0, Math.max(0, keys.length - MOST_PLACED))) delete placed[old]
      return { ...groups, placed }
    }
    case 'put-back': {
      const task = keyOf(change.task)
      if (!task || !(task in groups.placed)) return groups
      const placed = { ...groups.placed }
      delete placed[task]
      return { ...groups, placed }
    }
    case 'rename-subject': {
      const group = keyOf(change.group)
      const from = nameOf(change.from).toLowerCase()
      const to = nameOf(change.to)
      if (!group || !from || !to) return groups
      const moved = Object.entries(groups.placed).filter(([, at]) => at.group === group && at.subject?.toLowerCase() === from)
      // Folded, it stays folded under its new name (and so does a heading it joins).
      const renamed = (folds: TaskGroups['folded']) => hasFold(folds, group, from)
        ? [...folds.filter(at => at.group !== group || ![from, to.toLowerCase()].includes(at.subject.toLowerCase())), { group, subject: to }]
        : folds
      const folded = renamed(groups.folded), earlierFolded = renamed(groups.earlierFolded)
      if (!moved.length && folded === groups.folded && earlierFolded === groups.earlierFolded) return groups
      return {
        ...groups,
        placed: { ...groups.placed, ...Object.fromEntries(moved.map(([task, at]) => [task, { ...at, subject: to }])) },
        folded, earlierFolded
      }
    }
    case 'fold-subject': {
      const group = keyOf(change.group)
      const subject = nameOf(change.subject)
      const key = change.earlier === true ? 'earlierFolded' : 'folded'
      if (!group || group === 'scheduled' || !subject || typeof change.folded !== 'boolean' || hasFold(groups[key], group, subject) === change.folded) return groups
      const others = groups[key].filter((at) => at.group !== group || at.subject.toLowerCase() !== subject.toLowerCase())
      return { ...groups, [key]: change.folded ? [...others, { group, subject }].slice(-MOST_FOLDED) : others }
    }
    default:
      return groups
  }
}

/** An arrangement as it was kept or sent: only what fits it. */
export function cleanGroups(value: unknown): TaskGroups {
  const given = (value ?? {}) as Partial<Record<keyof TaskGroups, unknown>>
  const made = (Array.isArray(given.made) ? given.made : [])
    .map((item) => item as { id?: unknown; name?: unknown; workspace?: unknown })
    .filter((item) => ID.test(String(item?.id)) && !!nameOf(item?.name))
    .slice(0, MOST_MADE)
    .map((item) => ({ id: String(item.id), name: nameOf(item.name), ...(keyOf(item.workspace) ? { workspace: keyOf(item.workspace) } : {}) }))
  const names = Object.fromEntries(
    Object.entries(given.names && typeof given.names === 'object' ? (given.names as Record<string, unknown>) : {})
      .filter(([key, name]) => !!keyOf(key) && !!nameOf(name))
      .map(([key, name]) => [key, nameOf(name)])
  )
  const placed = Object.fromEntries(
    Object.entries(given.placed && typeof given.placed === 'object' ? (given.placed as Record<string, unknown>) : {})
      .map(([task, at]) => [task, (at ?? {}) as { group?: unknown; subject?: unknown }] as const)
      .filter(([task, at]) => !!keyOf(task) && !!keyOf(at.group) && at.group !== 'scheduled')
      .slice(-MOST_PLACED)
      .map(([task, at]) => [task, nameOf(at.subject) ? { group: String(at.group), subject: nameOf(at.subject) } : { group: String(at.group) }])
  )
  const readFolds = (value: unknown): TaskGroups['folded'] => {
    const folds: TaskGroups['folded'] = []
    for (const item of Array.isArray(value) ? value : []) {
      const at = (item ?? {}) as { group?: unknown; subject?: unknown }
      const group = keyOf(at.group), subject = nameOf(at.subject)
      if (group && group !== 'scheduled' && subject && !hasFold(folds, group, subject)) folds.push({ group, subject })
    }
    return folds.slice(-MOST_FOLDED)
  }
  const folded = readFolds(given.folded)
  const visibility = Object.fromEntries(Object.entries(given.visibility && typeof given.visibility === 'object' ? given.visibility : {})
    .filter((entry): entry is [string, 'archived' | 'removed'] => !!keyOf(entry[0]) && entry[0].includes(':') &&
      (entry[1] === 'archived' || entry[1] === 'removed')).slice(-MOST_PLACED))
  // Older versions used one preference for both copies of a heading.
  return { made, names, placed, folded, earlierFolded: given.earlierFolded === undefined ? [...folded] : readFolds(given.earlierFolded),
    ...(Object.keys(visibility).length ? { visibility } : {}) }
}
