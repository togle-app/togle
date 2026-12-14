import { isRecord, list, rec, text, type JsonRecord } from '../jsonrpc'

type Fields = Readonly<Record<string, string | readonly string[]>>
type Names = Readonly<Record<string, readonly string[]>>
type RecordFormat = { fields: Fields; values?: Readonly<Record<string, Names>> }
type RecordReader = (value: unknown) => JsonRecord

/** Only blocks explicitly classified as text belong in a reply. Never stringify a tool
 * payload, an unknown block or private reasoning as a fallback for a missing message. */
export function contentBlocks(value: unknown, read: RecordReader): JsonRecord[] {
  if (typeof value === 'string') return [{ type: 'text', text: value }]
  return list(value).filter(isRecord).map(read)
}

export function contentText(value: unknown, read: RecordReader, separator = '\n'): string {
  if (typeof value === 'string') return value
  return contentBlocks(value, read).filter(part => part.type === 'text').map(part => text(part.text)).join(separator)
}

/** Ordered native paths for a field. Paths address own properties, including numeric array positions. */
export const fieldPaths = (paths: string | readonly string[]): readonly string[] => typeof paths === 'string' ? [paths] : paths

function atPath(value: unknown, parts: string[]): unknown {
  for (const part of parts) {
    if (!value || typeof value !== 'object' || !Object.hasOwn(value, part)) return undefined
    value = (value as JsonRecord)[part]
  }
  return value
}

export function groupOf<Name extends string>(groups: Record<Name, readonly string[]>): (name: string) => Name | undefined {
  const names = new Map<string, Name>()
  for (const group of Object.keys(groups) as Name[]) {
    for (const native of groups[group]) {
      if (names.has(native)) throw new Error(`Session format maps ${native} to more than one name.`)
      names.set(native, group)
    }
  }
  return name => names.get(name)
}

/** Keep the provider's record and add canonical fields only when a mapped value actually differs. */
function recordReader(format: RecordFormat): RecordReader {
  const fields = Object.entries(format.fields).filter(([key, paths]) => paths !== key)
    .map(([key, paths]) => ({ key, paths: fieldPaths(paths).map(path => path.split('.')) }))
  const values = Object.entries(format.values ?? {}).map(([key, groups]) => ({ key, nameOf: groupOf(groups) }))
  return value => {
    const native = rec(value)
    let result = native
    const set = (key: string, next: unknown): void => {
      if (next === undefined || Object.is(result[key], next)) return
      if (result === native) result = { ...native }
      result[key] = next
    }
    for (const { key, paths } of fields) {
      for (const path of paths) {
        const next = atPath(native, path)
        if (next === undefined || (next === null && paths.length > 1)) continue
        set(key, next)
        break
      }
    }
    for (const { key, nameOf } of values) {
      const current = result[key]
      if (typeof current === 'string') set(key, nameOf(current))
    }
    return result
  }
}

export function recordReaders<Key extends string>(formats: Record<Key, RecordFormat>): Record<Key, RecordReader> {
  return Object.fromEntries(Object.entries<RecordFormat>(formats).map(([key, spec]) => [key, recordReader(spec)])) as Record<Key, RecordReader>
}

export function formatPattern({ source, flags }: { source: string; flags: string }): RegExp {
  return new RegExp(source, flags)
}

export const escapePattern = (value: string): string => value.replace(/[.*+?^$(){}|[\]\\]/g, '\\$&')
