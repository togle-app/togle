import os from 'node:os'
import path from 'node:path'
import { isRecord, type JsonRecord } from '../jsonrpc'
import claude from './claude.json'
import { groupOf, recordReaders } from './reader'

export const claudeFormat = { ...claude, read: recordReaders(claude.records), tool: groupOf(claude.tools) }

export function claudeHome(env: NodeJS.ProcessEnv = process.env): string {
  return env[claude.storage.homeEnvironment] || path.join(os.homedir(), claude.storage.homeDirectory)
}

export function claudeRow(value: unknown): JsonRecord {
  const row = claudeFormat.read.row(value)
  if (!isRecord(row.message)) return row
  const message = claudeFormat.read.message(row.message)
  return message === row.message ? row : { ...row, message }
}
