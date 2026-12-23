import { useCallback, useEffect, useState } from 'react'
import type { RunnerStatus } from '@shared/runner'
import type { PhoneUsage, PhoneUsageReport } from '@shared/phone-report'
import { REQUEST_TIME_ERROR, requestTimeMessage } from '@shared/reach-time'
import { formatAgentMoney, resetCountdown, type RunnerUsage, type UsageWindow } from '@shared/runner-usage'
import { combinedUsage, usageByAgent, usageMeter, usageSummary, type DeviceUsage } from '@shared/usage-display'
import { AgentMark } from './AgentMark'
import { Icon } from './Icon'
import { KeptDetails, useKeptState } from './kept'

const watchers = new Set<() => void>()
let timer: number | undefined
function refreshVisible() {
  if (!document.hidden) for (const refresh of watchers) refresh()
}
function watchMinute(refresh: () => void) {
  if (!watchers.size) {
    timer = window.setInterval(refreshVisible, 60_000)
    document.addEventListener('visibilitychange', refreshVisible)
  }
  watchers.add(refresh)
  if (!document.hidden) refresh()
  return () => {
    watchers.delete(refresh)
    if (!watchers.size) {
      window.clearInterval(timer)
      document.removeEventListener('visibilitychange', refreshVisible)
    }
  }
}

function useAgentUsage(runner: string, sessionId?: string) {
  const [reading, setReading] = useKeptState<RunnerUsage | undefined>('usage:' + JSON.stringify([runner, sessionId]), undefined)
  useEffect(() => {
    let active = true, busy = false
    const unsubscribe = watchMinute(async () => {
      if (busy) return
      busy = true
      try {
        const value = await window.togle.runnerUsage(runner, sessionId)
        if (value.kind === 'unavailable' && value.reason === 'temporary') throw new Error('Temporarily unavailable')
        if (active) setReading(value)
      } catch {
        if (active) setReading(old => old ?? { kind: 'unavailable', reason: 'temporary' })
      }
      finally { busy = false }
    })
    return () => { active = false; unsubscribe() }
  }, [runner, sessionId, setReading])
  return reading
}

const compact = new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 1 })
const exact = new Intl.NumberFormat()
const costScope = { session: 'API cost reported for this session', 'api-tasks': 'API cost for tasks this agent started in Togle',
  'agent-sessions': 'Cost this agent reported to Togle for its sessions', 'hermes-history': 'API cost from Hermes session history' }

export function AgentUsage({ runner, sessionId, hideUnavailable = false }: { runner: string; sessionId?: string; hideUnavailable?: boolean }) {
  const value = useAgentUsage(runner, sessionId)
  return <AgentUsageValue runner={runner} value={value} hideUnavailable={hideUnavailable} />
}

function AgentUsageValue({ runner, value, hideUnavailable = false }: { runner: string; value?: RunnerUsage; hideUnavailable?: boolean }) {
  if (!value) return null
  if (value.kind === 'providers') return <span className="usage-sources" aria-label={value.period === 'session' ? 'Providers used in this session' : 'Providers used by this agent'}>
    {value.sources.map(source => <span className="usage-source" key={JSON.stringify([source.provider, source.billing])}>
      <span>{source.provider}{source.billing === 'subscription' ? ' subscription' : source.billing === 'api' ? ' API' : ''}</span>
      <strong title={exact.format(source.tokens) + ' recorded tokens'}>{source.cost ? (source.estimated ? '≈ ' : '') + formatAgentMoney(source.cost) : compact.format(source.tokens) + ' tokens'}</strong>
    </span>)}
  </span>
  if (value.kind === 'tokens') {
    const scope = value.period === '7d' ? 'Last 7 days' : value.period === 'all' ? 'All time' : 'This session'
    const estimate = value.period === 'all' && value.apiEstimate ? '≈ ' + formatAgentMoney(value.apiEstimate) + (value.partial ? ' partial API estimate' : ' estimated API cost') : ''
    const api = value.period === 'all' ? undefined : value.trackedApi
    const detail = [scope + ' · ' + exact.format(value.total) + ' recorded tokens',
      'Includes cached input reported by the agent.', estimate].filter(Boolean).join('\n')
    return <span className="usage-value" title={detail}>
      <span className="usage-count">{value.period === '7d' && <small>7d </small>}<span><strong>{compact.format(value.total)}</strong> tokens</span></span>
      {value.period === 'all' && <small>All time{estimate && ' · ' + estimate}</small>}
      {api && <small title={costScope[api.scope]}>{api.estimated && '≈ '}{api.amounts.map(formatAgentMoney).join(' + ')} tracked API cost{api.partial && ' · partial'}</small>}
    </span>
  }
  if (value.kind === 'cost' && value.amounts.length) {
    const money = value.amounts.map(formatAgentMoney).join(' + ')
    return <span className="usage-value" title={[costScope[value.scope], value.estimated && 'Estimate', value.partial && 'Partial total'].filter(Boolean).join(' · ')}>
      <strong>{value.estimated && '≈ '}{money}</strong><small>{value.scope === 'agent-sessions' || runner.startsWith('acp-') ? 'Reported cost' : 'API cost'}{value.partial && ' · partial'}</small>
    </span>
  }
  return hideUnavailable ? null : <span className="usage-empty" title="No usage reading is available for this scope">Not reported</span>
}

function useAccountLimits(runner: string) {
  const [value, setWindows] = useKeptState<UsageWindow[] | undefined>('account-limits:' + runner, undefined)
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    let live = true, received = false
    const off = window.togle.onRunnerLimitsChanged(event => {
      if (event.runner === runner) { received = true; setWindows(event.windows); setNow(Date.now()) }
    })
    void window.togle.runnerLimits(runner).then(windows => {
      if (live && !received) setWindows(windows)
    }).catch(() => undefined)
    const stopClock = watchMinute(() => setNow(Date.now()))
    return () => { live = false; off(); stopClock() }
  }, [runner, setWindows])
  return { windows:value, now }
}

export function AccountLimits({ runner }: { runner: string }) {
  return <UsageLimits {...useAccountLimits(runner)} />
}

function UsageWindows({ windows: supplied, now }: { windows: UsageWindow[]; now: number }) {
  const windows = supplied.toSorted((a, b) => Number(b.label === 'weekly') - Number(a.label === 'weekly'))
  return <span className="usage-windows">{windows.map((w, i) =>
    <span className="usage-window" key={w.label + i} title={w.resetsAt ? 'Account limit resets ' + new Date(w.resetsAt).toLocaleString() : undefined}>
      {w.provider && <span>{w.provider}</span>} <span className="window-name">{w.label}</span> <strong>{Number(w.usedPercent.toFixed(1))}% used</strong>
      {w.resetsAt && <small>{resetCountdown(w.resetsAt, now)}</small>}
    </span>)}</span>
}

export function UsageLimits({ windows, now }: { windows?: UsageWindow[]; now: number }) {
  if (!windows?.length) return null
  return <span className="usage-account" role="group" aria-label="Account limits">
    <span className="usage-caption"><Icon name="clock" size={13} />Account limits</span>
    <UsageWindows windows={windows} now={now} />
  </span>
}

export function SharedUsageValue({ usage, runner }: { usage: PhoneUsage; runner: string }) {
  if (usage.measured) return <AgentUsageValue runner={runner} value={usage.measured} />
  if (!usage.readings.length) return <span className="usage-empty">Not reported</span>
  return <span className="usage-value">{usage.readings.map((line, at) => <span key={at}>{line}</span>)}</span>
}

function summaryOf(value?: RunnerUsage) {
  if (!value || value.kind === 'unavailable') return
  if (value.kind === 'providers') return value.sources.length === 1 ? value.sources[0].provider :
    value.sources.length + ' readings'
  if (value.kind === 'tokens') return compact.format(value.total) + ' tokens' +
    (value.period === '7d' ? ' · 7d' : value.period === 'all' ? ' · All time' : '')
  if (value.amounts.length === 1) return (value.estimated ? '≈ ' : '') + formatAgentMoney(value.amounts[0]) +
    (value.scope === 'api-tasks' ? ' · API cost' : ' · Reported') + (value.partial ? ' · partial' : '')
  return value.amounts.length ? value.amounts.length + ' currencies' : undefined
}

/** Each profile owns one disclosure, even when several profiles share a limit. */
function UsageRow({ runner, name, fold, now, value, windows, readings }: {
  runner: string; name: string; fold: string; now: number; value?: RunnerUsage; windows?: UsageWindow[]; readings?: string[]
}) {
  const meter = usageMeter(windows ?? [], now)
  const total = summaryOf(value) ?? (readings?.length ? usageSummary(readings) : undefined)
  const detail = total ?? meter?.reset ?? (meter ? 'Account limit' : value || readings ? 'Not reported' : 'Checking…')
  const expandedReading = !!value && value.kind !== 'unavailable' || !!readings?.length && (readings.length > 1 || readings[0] !== total)
  const expandable = !!meter || expandedReading
  const headline = <span className="usage-overview" title={name}>
    <span className="usage-profile">
      <AgentMark runner={runner} name={name} />
      <span className="usage-summary" title={detail}>{detail}</span>
    </span>
    {meter && <span className="usage-meter" data-tone={meter.tone} title={(meter.window ? meter.window + ' · ' : '') + meter.percent + '% used'}>
      <span>{meter.window || 'Used'} <strong>{meter.percent}%</strong>{meter.window && <span className="sr-only"> used</span>}</span>
      <span className="usage-track"><span style={{width:meter.percent+'%'}} /></span>
    </span>}
    {expandable && <Icon name="chevron" size={12} />}
  </span>
  return <div className="agent-usage-row">
    {expandable ? <KeptDetails name={fold} className="usage-account-fold" summary={headline}>
      <div className="usage-breakdown">
        {value?.kind === 'tokens' && <span>{exact.format(value.total)} tokens · {value.period === '7d' ? 'Last 7 days' : 'All time'}</span>}
        {value?.kind === 'tokens' && value.period === 'all' && value.apiEstimate &&
          <span>≈ {formatAgentMoney(value.apiEstimate)} {value.partial ? 'partial API estimate' : 'estimated API cost'}</span>}
        {value?.kind === 'tokens' && value.period !== 'all' && value.trackedApi &&
          <AgentUsageValue runner={runner} value={value.trackedApi} />}
        {value?.kind === 'providers' && <AgentUsageValue runner={runner} value={value} />}
        {value?.kind === 'cost' && <span>{costScope[value.scope]}{value.amounts.length > 1 &&
          <AgentUsageValue runner={runner} value={value} />}</span>}
        {(!value || value.kind === 'unavailable') && expandedReading &&
          readings?.map((line,i) => <span key={i}>{line}</span>)}
        {meter?.remaining ? <span>{meter.remaining}</span> :
          !!windows?.length && <UsageWindows windows={windows} now={now} />}
      </div>
    </KeptDetails> : headline}
  </div>
}

type ShareReadings = (key:string, readings?:DeviceUsage[])=>void
function LocalUsageRow({runner,name,share}: Pick<RunnerStatus, 'runner' | 'name'> & {share?:ShareReadings}) {
  const value = useAgentUsage(runner)
  const { windows, now } = useAccountLimits(runner)
  useEffect(()=>{
    if (!share || !value) return
    const key = 'local/'+runner
    share(key,[{device:'local',runner,name,measured:value}])
    return ()=>share(key)
  },[runner,name,value,share])
  return <UsageRow runner={runner} name={name} value={value} windows={windows} now={now} fold={'agents.limits:' + runner} />
}

export function SharedAgentUsageList({ device, available, online, now, share }: { device: string; available: boolean; online: boolean; now: number; share?:ShareReadings }) {
  const [report, setReport] = useKeptState<PhoneUsageReport | undefined>('device.usage:' + device, undefined)
  const [clockDevice, setClockDevice] = useState<string>()
  useEffect(() => {
    if (!available) { setReport(undefined); return }
    if (!online) return
    let live = true
    let pending = false
    const stop = watchMinute(async () => {
      if (pending) return
      pending = true
      try {
        const reading = await window.togle.reachAgentUsage(device)
        if (live) {
          setClockDevice(undefined)
          setReport(previous => ({
            ...reading, agents: reading.agents.map(agent => agent.usage.measured?.kind === 'unavailable' &&
              agent.usage.measured.reason === 'temporary' ? previous?.agents.find(prior => prior.runner === agent.runner) ?? agent : agent)
          }))
        }
      } catch (error) {
        if (live) setClockDevice(requestTimeMessage(error) ? device : undefined)
      }
      finally { pending = false }
    })
    return () => { live = false; stop() }
  }, [available, online, device, setReport])
  useEffect(()=>{
    if (!share || !report || !online || !available || clockDevice === device) return
    share(device,report.agents.map(({runner,name,usage})=>({device,runner,name,measured:usage.measured,readings:usage.readings})))
    return ()=>share(device)
  },[device,share,report,online,available,clockDevice])
  if (!available) return null
  const clockProblem = online && clockDevice === device
  const rows = <div className="agent-usage-rows">
      {clockProblem && <p className="hint agent-usage-empty" role="status">{REQUEST_TIME_ERROR}</p>}
      {report?.agents.length ? report.agents.map(({runner,name,usage}) => <UsageRow key={runner} runner={runner} name={name}
        fold={`agents.limits:${device}:${runner}`} now={now} value={usage.measured} readings={usage.readings} windows={usage.limits} />) : !clockProblem && <p className="hint agent-usage-empty">{online ? 'Usage hasn’t been reported yet.' : 'Usage will appear when the device reconnects.'}</p>}
    </div>
  if (share) return rows
  return <KeptDetails name={'agents.usage:' + device} className="agent-usage-list" summary={<><Icon name="usage" size={16} /><span>Agent usage</span><Icon name="chevron" size={14} /></>}>
    {rows}
  </KeptDetails>
}

/** One view of allowed measurements. Only visible accounts on connected
 * devices contribute. Keep offline readings labeled under their own host. */
export function CombinedAgentUsage({agents,devices,now}:{
  agents:RunnerStatus[]
  devices:{device:string;name:string;online:boolean;agentUsage?:boolean}[]
  now:number
}) {
  const [groups,setGroups] = useState(new Map<string,DeviceUsage[]>())
  const share = useCallback<ShareReadings>((key,readings)=>{
    setGroups(was=>{
      const next=new Map(was)
      if (readings) next.set(key,readings)
      else next.delete(key)
      return next
    })
  },[])
  const permitted = new Set(devices.filter(d=>d.online && d.agentUsage).map(d=>d.device))
  const current = [...groups.values()].flat().filter(r=>r.device==='local'
    ? agents.some(agent=>agent.runner===r.runner) : permitted.has(r.device))
  const totals = combinedUsage(current)
  const programs = usageByAgent(current)
  return <div className="usage-by-device" aria-label="Agent usage across devices">
    <section className="usage-totals">
      <h3>All devices</h3>
      {totals.map(item=><div key={item.label+item.value}><span>{item.label}</span>
        <strong>{item.value}{item.partial?' · partial':''}</strong></div>)}
      <p>{totals.length ? 'Recorded usage from connected devices. Account limits are shown separately.' : 'No combined readings yet.'}</p>
    </section>
    {!!programs.length && <details className="usage-by-agent">
      <summary>By agent<Icon name="chevron" size={14} /></summary>
      {programs.map(program=><section key={program.runner}>
        <h3><AgentMark runner={program.runner} name={program.name}/><small>{program.devices} {program.devices===1?'device':'devices'}</small></h3>
        {program.totals.map(item=><div key={item.label+item.value}><span>{item.label}</span>
          <strong>{item.value}{item.partial?' · partial':''}</strong></div>)}
      </section>)}
    </details>}
    {!!agents.length && <section><h3>This computer</h3><div className="agent-usage-rows">{agents.map(agent=>
      <LocalUsageRow key={agent.runner} runner={agent.runner} name={agent.name} share={share}/>)}</div></section>}
    {devices.map(device=><section key={device.device}><h3>{device.name}{!device.online?' · Offline':''}</h3>
      {device.agentUsage ? <SharedAgentUsageList device={device.device} available online={device.online} now={now} share={share}/>
        : <p className="hint">Usage isn’t shared by this device.</p>}
    </section>)}
  </div>
}

export function AgentUsageList({ agents }: { agents: RunnerStatus[] }) {
  if (!agents.length) return null
  return <KeptDetails name="agents.usage" className="agent-usage-list" summary={<><Icon name="usage" size={16} /><span>Agent usage</span><Icon name="chevron" size={14} /></>}>
    <div className="agent-usage-rows">{agents.map(agent =>
      <LocalUsageRow key={agent.runner} runner={agent.runner} name={agent.name} />)}</div>
  </KeptDetails>
}
