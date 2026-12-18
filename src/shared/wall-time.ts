import { fromLocalFields, localFields } from './geni-logic'

type Clock = {now:number;zone:string}
export function dayOffset(day:string, offset:number): string {
  return new Date(Date.parse(day+'T00:00:00Z') + offset*86400000).toISOString().slice(0,10)
}

/** Resolve relative dates on the host. Reject invalid dates and skipped DST times. */
export function wallTime(clock:Clock, date:string, time:string, defaultDay?:string):number {
  const match = /^(\d{1,2})(?::(\d\d))?\s*(am|pm)?$/i.exec(time.trim())
  if (!match) return NaN
  let hours = +match[1]
  if (match[3]) {
    if (hours < 1 || hours > 12) return NaN
    hours = hours%12 + (match[3].toLowerCase() === 'pm' ? 12 : 0)
  }
  if (hours > 23 || +(match[2] || 0) > 59) return NaN
  const value = String(hours).padStart(2,'0')+':'+(match[2] ?? '00')
  const today = localFields(clock.now,clock.zone).day
  const when = (day:string) => fromLocalFields(day,value,clock.zone)
  if (date === 'today') return when(today)
  if (date === 'tomorrow') return when(dayOffset(today,1))
  if (date) return when(date)
  if (defaultDay) return when(defaultDay)
  const at = when(today)
  return at <= clock.now ? when(dayOffset(today,1)) : at
}
