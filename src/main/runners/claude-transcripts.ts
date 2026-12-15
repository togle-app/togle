import { AsyncLocalStorage } from 'node:async_hooks'
import { promises as fs, type Stats } from 'node:fs'
import path from 'node:path'
import { claudeFormat, claudeHome } from './session-formats/claude'
import { formatPattern } from './session-formats/reader'

// Keep nested history, image and model reads inside the same account even
// when several profiles request the same conversation ID concurrently.
export const claudeProfile = new AsyncLocalStorage<string>()
export const transcriptKey = (id: string) => JSON.stringify([claudeProfile.getStore(), claudeHome(), id])
const storage = claudeFormat.storage
const extension = storage.extension.toLowerCase()
const homeName = formatPattern(storage.otherHomes)

export function claudeProjectDirectories(home: string): string[] {
  return storage.projectDirectories.map(directory => path.join(home, directory))
}

export function claudeTranscriptId(file: string): string {
  return path.basename(file).slice(0, -extension.length)
}

async function filesIn(dir: string, depth: number): Promise<string[]> {
  const items = await fs.readdir(dir, { withFileTypes: true }).catch(() => [])
  const found: string[] = []
  for (const item of items) {
    const file = path.join(dir, item.name)
    if (item.isDirectory() && depth > 0) found.push(...await filesIn(file, depth - 1))
    else if (item.isFile() && item.name.toLowerCase().endsWith(extension)) found.push(file)
  }
  return found
}

export async function claudeTranscriptFiles(home: string): Promise<string[]> {
  return (await Promise.all(claudeProjectDirectories(home).map(directory => filesIn(directory, 1)))).flat()
}

/** The active Claude account first, followed by sibling accounts that keep transcripts. */
export async function claudeHomes(inUse = claudeHome()): Promise<string[]> {
  const scoped = claudeProfile.getStore()
  if (scoped) return [scoped]
  const root = path.dirname(inUse)
  const neighbours = (await fs.readdir(root).catch(() => []))
    .filter(name => homeName.test(name))
    .sort()
    .map(name => path.join(root, name))
  const homes: string[] = []
  const seen = new Set<string>()
  for (const dir of [inUse, ...neighbours]) {
    const real = await fs.realpath(dir).catch(() => path.resolve(dir))
    const key = process.platform === 'win32' ? real.toLowerCase() : real
    if (seen.has(key)) continue
    seen.add(key)
    const projects = await Promise.all(claudeProjectDirectories(dir).map(directory =>
      fs.stat(directory).then(stat => stat.isDirectory(), () => false)))
    if (projects.some(Boolean)) homes.push(dir)
  }
  return homes
}

type Transcript = { file: string; stat: Stats }
const transcriptPaths = new Map<string, { home: string; file: string }>()

async function transcriptAt(file: string, allowEmpty: boolean): Promise<Transcript | undefined> {
  const stat = await fs.stat(file).catch(() => undefined)
  if (stat?.isFile() && (allowEmpty || stat.size > 0)) return { file, stat }
}

/** Share a session's path across readers while checking that the file is still usable. */
export async function findClaudeTranscript(id: string, { allowEmpty = false } = {}): Promise<Transcript | undefined> {
  const home = claudeProfile.getStore() ?? claudeHome()
  const key = transcriptKey(id)
  const cached = transcriptPaths.get(key)
  if (cached?.home === home) {
    const located = await transcriptAt(cached.file, allowEmpty)
    if (located) return located
    if (transcriptPaths.get(key) === cached) transcriptPaths.delete(key)
  }
  for (const dir of await claudeHomes(home)) {
    for (const file of await claudeTranscriptFiles(dir)) {
      if (claudeTranscriptId(file) !== id) continue
      const located = await transcriptAt(file, allowEmpty)
      if (!located) continue
      transcriptPaths.set(key, { home, file })
      return located
    }
  }
}

/** A session needs a written message before Claude can resume it. */
export async function claudeHasSession(id: string): Promise<boolean> {
  return !!await findClaudeTranscript(id)
}

export async function claudeWrittenAt(id: string): Promise<number | undefined> {
  return (await findClaudeTranscript(id, { allowEmpty: true }))?.stat.mtimeMs
}
