import { createHash, randomBytes } from 'node:crypto'
import type { SessionAccounts } from '../runners/signins'
import { constants, type Stats } from 'node:fs'
import fs from 'node:fs/promises'
import path from 'node:path'
import type { ReachStore } from '../reach/reach'
import type { RecordStore, TaskRecord, TitleStore } from '../runners/hub'
import { applyGroupChange, cleanGroups, type GroupChange, type TaskGroups } from '@shared/task-groups'

const absent = (error: unknown): boolean => (error as NodeJS.ErrnoException).code === 'ENOENT'

function requirePrivate(file: string, info: Stats, directory: boolean): void {
  const rightType = directory ? info.isDirectory() : info.isFile() && info.nlink === 1
  if (!rightType || info.uid !== process.getuid?.() || (info.mode & 0o077)) {
    throw new Error(`Open Togle with a private data folder owned by this user. Check ${file}.`)
  }
}

async function ensureDirectory(directory: string): Promise<void> {
  await fs.mkdir(directory, { recursive: true, mode: 0o700 })
  requirePrivate(directory, await fs.lstat(directory), true)
}

/** Keep the server's keys and records in its service user's private profile, like a terminal app's private keys. */
export async function hostStorage(directory: string): Promise<ReachStore> {
  await ensureDirectory(directory)
  const localChannel = path.join(directory, 'channel')
  await ensureDirectory(localChannel)
  const channelSecret = path.join(localChannel, 'secret')
  try { requirePrivate(channelSecret, await fs.lstat(channelSecret), false) }
  catch (error) { if (!absent(error)) throw error }
  const writes = new Map<string, Promise<void>>()
  const location = (name: string) => {
    if (!/^[a-z][a-z0-9-]{0,63}$/.test(name)) throw new Error('Invalid name for a saved Togle record.')
    return path.join(directory, name + '.json')
  }
  async function syncDirectory(): Promise<void> {
    const handle = await fs.open(directory, constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW)
    try { await handle.sync() }
    finally { await handle.close() }
  }

  return {
    async read<T>(name: string): Promise<T | null> {
      const file = location(name)
      await writes.get(file)
      let handle
      try { handle = await fs.open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK) }
      catch (error) { if (absent(error)) return null; throw error }
      try {
        const info = await handle.stat()
        requirePrivate(file, info, false)
        if (info.size > 8_000_000) throw new Error(`Togle's saved record is too large at ${file}.`)
        return JSON.parse(await handle.readFile('utf8')) as T
      } finally { await handle.close() }
    },
    async write(name, value): Promise<void> {
      const file = location(name)
      const next = (writes.get(file) ?? Promise.resolve()).catch(() => undefined).then(async () => {
        try { requirePrivate(file, await fs.lstat(file), false) }
        catch (error) { if (!absent(error)) throw error }
        if (value === null) {
          await fs.rm(file, { force: true })
          await syncDirectory()
          return
        }
        const temporary = path.join(directory, `.${name}.${randomBytes(8).toString('hex')}.tmp`)
        const handle = await fs.open(temporary, 'wx', 0o600)
        try {
          try {
            await handle.writeFile(JSON.stringify(value))
            await handle.sync()
          } finally { await handle.close() }
          await fs.rename(temporary, file)
          await syncDirectory()
        } finally {
          await fs.rm(temporary, { force: true }).catch(() => undefined)
        }
      })
      writes.set(file, next)
      try { await next }
      finally { if (writes.get(file) === next) writes.delete(file) }
    }
  }
}

const KEPT_TASKS = 500

export async function hostTaskGroups(store: ReachStore) {
  let groups = cleanGroups(await store.read<unknown>('runner-groups'))
  let saving: Promise<unknown> = Promise.resolve()
  return {
    get: (): TaskGroups => groups,
    async change(change: GroupChange): Promise<void> {
      const update = saving.then(async () => {
        const next = applyGroupChange(groups, change)
        if (next === groups) return
        await store.write('runner-groups', next)
        groups = next
      })
      saving = update.catch(() => undefined)
      await update
    }
  }
}

/** The same task title and session record interfaces used by the desktop, backed by the server profile. */
export async function hostTaskRecords(store: ReachStore): Promise<{ titles: TitleStore; records: RecordStore; accounts: SessionAccounts; flush(): Promise<void> }> {
  const data = await store.read<{ titles: [string, string][]; records: TaskRecord[]; origins?: [string, string][] }>('runner-records')
  const titles = new Map(data?.titles)
  const keyOf = (key: string) => createHash('sha256').update(key).digest('hex')
  const origins = new Map(data?.origins)
  let records = data?.records ?? []
  let save: NodeJS.Timeout | undefined
  let dirty = false
  async function flush(): Promise<void> {
    clearTimeout(save)
    save = undefined
    if (!dirty) return
    dirty = false
    try { await store.write('runner-records', { titles: [...titles], records, ...(origins.size ? { origins: [...origins] } : {}) }) }
    catch (error) { dirty = true; throw error }
  }
  function schedule(): void {
    dirty = true
    if (save) return
    save = setTimeout(() => void flush().catch(() => console.error('Togle could not save its agent records.')), 500)
    save.unref()
  }
  return {
    flush,
    accounts: {
      get: key => origins.get(keyOf(key)),
      remember(key, tag) {
        const id = keyOf(key)
        if (origins.has(id)) return
        origins.set(id, tag)
        schedule()
      }
    },
    titles: {
      get: (key) => titles.get(key),
      set(key, title) {
        if (titles.get(key) === title) return
        titles.delete(key)
        titles.set(key, title)
        if (titles.size > KEPT_TASKS) titles.delete(titles.keys().next().value!)
        schedule()
      }
    },
    records: {
      all: () => [...records],
      add(record) {
        records = [...records.filter((old) => old.runner !== record.runner || old.id !== record.id), record].slice(-KEPT_TASKS)
        schedule()
      }
    }
  }
}
