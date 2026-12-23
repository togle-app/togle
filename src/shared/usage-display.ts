import { profileAgent } from './agent-account'
import { KNOWN_AGENTS } from './runner'
import { formatAgentMoney, resetCountdown, type AgentMoney, type CostReading, type RunnerUsage, type UsageWindow } from './runner-usage'

/** Hosts can send exact token totals, provider breakdowns or a cost. Never add unlike units. */
export function usageSummary(lines: string[]) {
  if (!lines.length) return 'Not reported'
  const total = /^([\d,]+) tokens( · (?:Last 7 days|All time))?$/.exec(lines[0])
  if (!total) return lines.length > 1 ? lines.length + ' readings' : lines[0]
  const value = Number(total[1].replace(/,/g, ''))
  if (!Number.isSafeInteger(value) || value < 10_000) return lines[0]
  const unit = value >= 1e9 ? 'B' : value >= 1e6 ? 'M' : 'K'
  const scale = unit === 'B' ? 1e9 : unit === 'M' ? 1e6 : 1e3
  return Number((value / scale).toPrecision(3)) + unit + ' tokens' + (total[2] ?? '')
}

const resetTime = new Intl.DateTimeFormat(undefined, {
  month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit',
})

/** The most-used window is the constraint. A weekly limit and a rolling
 * limit may describe the same account and must never be added together. */
export function usageMeter(limits: UsageWindow[], now: number) {
  if (!limits.length) return
  const peak = limits.reduce((high, next) => next.usedPercent > high.usedPercent ? next : high)
  const percent = Math.min(100, Math.max(0, Math.round(peak.usedPercent)))
  const window = /\b(weekly|daily|monthly|\d+h)$/i.exec(peak.label)?.[1]
  const reset = peak.resetsAt ? resetCountdown(peak.resetsAt, now).replace(/^r/, 'R') : undefined
  // For a single window the row already shows the usage and countdown.
  // Show the remaining allowance and exact local reset time on expansion.
  const remaining = limits.length === 1 && !peak.provider && window === peak.label && peak.usedPercent <= 100
    ? Number((100 - peak.usedPercent).toFixed(1)) + '% left' +
      (peak.resetsAt && peak.resetsAt > now ? ' · Resets ' + resetTime.format(peak.resetsAt) : '')
    : undefined
  return {
    percent, reset, remaining,
    window: window ? window[0].toUpperCase() + window.slice(1) : undefined,
    tone: percent >= 95 ? 'danger' : percent >= 80 ? 'wait' : 'accent'
  } as const
}

export type DeviceUsage = { device: string; runner: string; name?: string; measured?: RunnerUsage; readings?: readonly string[] }
export type UsageTotal = { label: string; value: string; partial?: boolean }

function latestReadings(sources:readonly DeviceUsage[]) {
  return new Map(sources.map(source=>[JSON.stringify([source.device,source.runner]),source])).values()
}

/** Profiles keep their own measurements. Their program name is used only for
 * a second view of the same counters, never to identify an account or device. */
export function usageByAgent(sources: readonly DeviceUsage[]) {
  const agents = new Map<string, DeviceUsage[]>()
  for (const reading of latestReadings(sources)) {
    if (!combinedUsage([reading]).length) continue
    const runner = profileAgent(reading.runner)
    if (!agents.has(runner)) agents.set(runner,[])
    agents.get(runner)!.push(reading)
  }
  return Array.from(agents,([runner,readings]) => ({
    runner, name:Object.hasOwn(KNOWN_AGENTS,runner) ? KNOWN_AGENTS[runner] : readings[0].name || runner,
    devices:new Set(readings.map(r=>r.device)).size,
    totals:combinedUsage(readings),
  })).filter(item=>item.totals.length).sort((a,b)=>a.name.localeCompare(b.name))
}

/** Combine measurements reported by authorized hosts. Each host/profile has
 * one reading. Shared limits describe an account, not consumption to add up. */
export function combinedUsage(sources: readonly DeviceUsage[]): UsageTotal[] {
  const tokens = new Map<'7d'|'all',number>()
  const costs = new Map<string, {label:string; currency:string; amount:number; estimated:boolean; partial:boolean}>()
  function count(period:'7d'|'all', n:number) {
    const total = (tokens.get(period) ?? 0) + n
    if (Number.isSafeInteger(n) && n >= 0 && Number.isSafeInteger(total)) tokens.set(period,total)
  }
  function money(label:string, amount:AgentMoney, estimated=false, partial=false) {
    if (!Number.isFinite(amount.amount) || amount.amount < 0 || !/^[A-Z]{3}$/.test(amount.currency)) return
    const key = [label,amount.currency,estimated].join('/')
    const prior = costs.get(key)
    costs.set(key,{label,currency:amount.currency,amount:(prior?.amount ?? 0) + amount.amount,estimated,partial:partial || !!prior?.partial})
  }
  function cost(value:CostReading) {
    if (value.scope === 'session') return
    const label = { 'api-tasks':'Tracked API cost', 'agent-sessions':'Reported cost', 'hermes-history':'Hermes API cost' }[value.scope]
    for (const amount of value.amounts) money(label,amount,value.estimated,value.partial)
  }
  for (const {measured,readings} of latestReadings(sources)) {
    if (!measured) {
      // Older hosts send just the exact counter. Do not parse rounded or monetary display strings.
      const match = /^(\d{1,3}(?:,\d{3})*|\d+) tokens · (Last 7 days|All time)$/.exec(readings?.[0] ?? '')
      if (match) count(match[2] === 'All time' ? 'all' : '7d', Number(match[1].replaceAll(',','')))
    } else if (measured.kind === 'cost') cost(measured)
    else if (measured.kind === 'tokens' && measured.period !== 'session') {
      count(measured.period,measured.total)
      if (measured.period === 'all') {
        if (measured.apiEstimate) money('API estimate',measured.apiEstimate,true,measured.partial)
      } else if (measured.trackedApi) cost(measured.trackedApi)
    } else if (measured.kind === 'providers' && measured.period === 'all') {
      for (const item of measured.sources) {
        count('all',item.tokens)
        if (item.cost) money('Provider cost',item.cost,item.estimated)
      }
    }
  }
  const result: UsageTotal[] = []
  for (const period of ['7d','all'] as const) {
    const n = tokens.get(period)
    if (n !== undefined) result.push({label:period === '7d' ? 'Last 7 days' : 'All time', value:n.toLocaleString()+' tokens'})
  }
  for (const {label,currency,amount,estimated,partial} of costs.values()) {
    result.push({label:label+' · '+currency, value:(estimated ? '≈ ' : '') + formatAgentMoney({currency,amount}), partial})
  }
  return result
}
