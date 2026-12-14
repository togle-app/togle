import hermes from './hermes.json'
import { groupOf, recordReaders } from './reader'

export const hermesFormat = { ...hermes, read: recordReaders(hermes.records), tool: groupOf(hermes.tools) }

export type Marker = keyof typeof hermes.titleMarkers
const markers = (Object.keys(hermes.titleMarkers) as Marker[]).flatMap(state =>
  hermes.titleMarkers[state].map(prefix => ({ prefix, state })))

/** Hermes sets a status prefix in the terminal title. A mark in the body is just text. */
export function markerOf(title: string): Marker | undefined {
  return markers.find(({ prefix }) => prefix && title.startsWith(prefix))?.state
}
