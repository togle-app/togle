import hermes from './hermes.json'
import { groupOf, recordReaders } from './reader'

export const hermesFormat = { ...hermes, read: recordReaders(hermes.records), tool: groupOf(hermes.tools) }
