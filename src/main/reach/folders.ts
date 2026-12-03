import { mkdirSync, realpathSync, statSync } from 'node:fs'
import { readdir } from 'node:fs/promises'
import path from 'node:path'
import { remoteChildFolder, remoteFolderName, remoteFolderPath, type RemoteFolders } from '@shared/reach'
import { projectKeyOf } from '@shared/task-groups'

export const FOLDER_PAGE_SIZE = 32

/** Project paths inside the host's shared root. Folder names sent to the desktop are relative to that root. */
export function sharedFolderRef(root: string, folder: string): string | undefined {
  const relative = path.relative(root, folder)
  if (path.isAbsolute(relative)) return
  const ref = relative.split(path.sep).join('/')
  if (remoteFolderPath(ref)) return ref
}

export function resolveSharedFolder(root: string, ref: unknown, subfolders: boolean): string {
  if (!remoteFolderPath(ref) || (ref && !subfolders)) throw new Error('Choose a folder shared by the host.')
  const directory = path.resolve(root, ...ref.split('/'))
  if (sharedFolderRef(root, directory) !== ref) throw new Error('Choose a folder shared by the host.')
  try {
    const actual = realpathSync(directory)
    if (projectKeyOf(actual, process.platform) === projectKeyOf(directory, process.platform) && statSync(actual).isDirectory()) return actual
  } catch { /* The folder may have been moved since it was listed. */ }
  throw new Error('That shared folder is unavailable. Choose another folder.')
}

export function createSharedFolder(root: string, parent: string, name: string): { folder: string; created: boolean } {
  const folder = remoteChildFolder(parent, name)
  if (!folder || (process.platform === 'win32' && (/[<>:"|?*]|[. ]$/.test(name) ||
    /^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i.test(name)))) throw new Error('Enter a valid folder name.')
  const directory = resolveSharedFolder(root, parent, true)
  try {
    mkdirSync(path.join(directory, name))
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw new Error('The host could not create a folder here.')
    try { resolveSharedFolder(root, folder, true) }
    catch { throw new Error('This name is already in use in that folder.') }
    // The directory may already have been created by a request whose reply was lost.
    return { folder, created: false }
  }
  resolveSharedFolder(root, folder, true)
  return { folder, created: true }
}

export async function readSharedFolders(directory: string, ref: string, offset: number): Promise<RemoteFolders> {
  const entries = await readdir(directory, { withFileTypes: true }).catch(() => undefined)
  if (!entries) throw new Error('The host could not read this shared folder.')
  const names = entries.filter(entry => entry.isDirectory() && remoteFolderName(entry.name) &&
    remoteFolderPath(ref ? ref + '/' + entry.name : entry.name)).map(entry => entry.name)
  names.sort((a, b) => a.localeCompare(b, undefined, { numeric: true }) || a.localeCompare(b))
  const end = offset + FOLDER_PAGE_SIZE
  return { path: ref, names: names.slice(offset, end), ...(end < names.length ? { next: end } : {}) }
}
