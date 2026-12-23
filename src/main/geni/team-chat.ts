import { GENI_LOCAL, geniError, geniWorkerName, type GeniMessage, type GeniResult, type GeniSnapshot, type GeniWorker } from '@shared/geni'
import { isProfile, profileAgent, type ProfileAgent } from '@shared/agent-account'
import { teamRoles, teamSkills, teamWorker, type TeamAgent, type TeamRole, type TeamSave } from '@shared/geni-team'
import { runsInTerminal } from '@shared/runner'
import { metered } from '@shared/geni-logic'
import { assistantName } from '@shared/geni-presence'
import { waitingForUser } from '@shared/work'
import { setupSkill, skillByName } from './skills'
import { newId, type Check } from './workspace'

type Selection = Pick<GeniWorker, 'id' | 'scope'>
type Reply = {label:string; value:string}
const reply = (label:string, value=label):Reply => ({label,value})
const newProfiles = [reply('New Codex'),reply('New Claude')]
const existingProfiles = reply('Use existing profiles','I already use multiple accounts')
const connectOptions = [...newProfiles,existingProfiles]
const cancel = reply('Cancel')

// A profile label is a display hint, not an identifier. The option number
// resolves against the original ordered list of grants, never a fresh list.
function profileOptions(workers:(GeniWorker | undefined)[]):Reply[] {
  if (workers.length > 6) return []
  const labels = workers.map(w => w && (w.profile || w.account || w.name).replace(/\s+/g,' ').trim())
  return workers.flatMap((worker,index) => {
    const label = labels[index]
    if (!worker || !label) return []
    const unique = !/^(both|cancel)$/i.test(label) && labels.every((other,i) =>
      i === index || other?.toLowerCase() !== label.toLowerCase())
    const title = unique ? label : (index+1)+'. '+geniWorkerName(worker)
    return [reply(title.length <= 96 ? title : title.slice(0,95)+'…',String(index+1))]
  })
}

type ScheduleEdit = {id:string; version:number}
type Operation = 'run' | 'remove' | 'schedule' | 'talk'
type Plan = {
  choose?: { action: Operation; members: string[]; words: string }
  roles: TeamRole[]
  profile?: Selection
  billing?: TeamAgent['billing']
  auto: boolean
  existing: boolean
  replace?: string
  choices?: Selection[]
  run?: string
  remove?: string
  schedule?: { id: string; when: number; edit?: ScheduleEdit }
  connecting?: boolean
  retry?: string
  recent?: TeamRole
  meetingsNext?: boolean
}
type Actions = {
  check: Check
  snapshot(): Promise<GeniSnapshot>
  save(change: TeamSave, view: GeniSnapshot): Promise<GeniResult>
  run(id: string): Promise<GeniResult>
  remove(id: string): Promise<GeniResult>
  schedule(id: string, when: number, edit?: ScheduleEdit): Promise<GeniResult>
  connect(agent: ProfileAgent): Promise<string>
}
const patterns = {
  email: /\b(e-?mails?|mailbox|gmail|outlook|inbox)\b/,
  jira: /\bjira\b/, slack: /\bslack\b/, github: /\b(github|pull requests?)\b/
}
const roleNames = (roles: TeamRole[]) => roles.map(r => teamSkills[r].name).join(', ')
const clean = (s: string) => s.toLowerCase().trim().replace(/[.!?]+$/, '').replace(/^(?:(?:please|can you|could you|help me|i want to|let['’]s)\s+)+/, '')
const ready = /^(?:yes|ok(?:ay)?|do it|go ahead|continue|confirm|ready|done|connected|save|run(?: it)?|use it)$/
const eligible = (v: GeniSnapshot, roles: TeamRole[]) => v.workers.filter(w =>
  w.scope && w.online && !w.accountChanged && !runsInTerminal(w.runner) && (w.device === GENI_LOCAL || w.start) &&
  (!w.mailbox || roles.length === 1 && roles[0] === 'email'))

function namedWorker(words: string, choices: GeniWorker[]) {
  const normalize = (s: string) => s.toLowerCase().replace(/[.,·"“”]/g,' ').replace(/\s+/g,' ').trim()
  const phrase = ' ' + normalize(words) + ' '
  const mentions = (s?: string) => !!s && phrase.includes(' ' + normalize(s) + ' ')
  const providers = new Set(choices.map(w=>profileAgent(w.runner)).filter(p=>mentions(p)))
  if (providers.size > 1) return
  const pool = choices.filter(w=> !providers.size || providers.has(profileAgent(w.runner)))
  const scores = pool.map(w => {
    const names = [w.name, w.profile, w.account, geniWorkerName(w), w.name.split(' · ')[1]]
    const score = Math.max(0,...names.map(n => n && mentions(n) &&
      ![profileAgent(w.runner), 'claude code'].includes(normalize(n)) ? normalize(n).length : 0))
    return {w, score}
  })
  const best = Math.max(...scores.map(s=>s.score))
  const matches = scores.filter(s=>s.score === best)
  if (matches.length === 1 && (best > 0 || providers.size)) return matches[0].w
}

type Request = { roles: TeamRole[]; profiles?: boolean; action?: Operation; inboxSetup?: 'inbox' | 'both' }
function request(words: string, view: GeniSnapshot): Request | undefined {
  const slash = words.startsWith('/') && skillByName(words.split(/\s+/)[0].slice(1))
  const roles = teamRoles.filter(r => patterns[r].test(words))
  const setup = /^(?:automatically |auto )?(?:set ?up|build|connect|configure|create|add|start|manage|walk me through setting up)\b/.test(words)
  const profiles = !!slash && slash.name === 'connect-profile' || setup && /\b(?:isolated |agent |cli |claude |codex )?(?:profiles?|sign-ins?)\b/.test(words)
  if (slash) return { roles, profiles }
  // Setting up an Inbox tab is a profile choice, never a request to read mail.
  const tabs = /^(?:set ?up|connect|configure|walk me through setting up) (.+)$/.exec(words)?.[1]
    .split(/\s*(?:\band\b|&|\+)\s*/).map(tab => tab.replace(/^(?:my|the) /, '').replace(/ tabs?$/, ''))
  if (tabs?.includes('inbox') && tabs.length <= 2 && tabs.every(tab => /^(?:inbox|meetings|calendars?)$/.test(tab)))
    return { roles: ['email'], inboxSetup: tabs.length === 2 ? 'both' : 'inbox' }
  if (/\b(?:session|conversation|terminal)s?\b/.test(words)) return
  if (/^(?:show|open|list) (?:my |the )?(?:agent )?team$/.test(words)) return {roles:[],profiles:false}
  if (setup && (profiles || /\b(?:agent )?team(?: of agents)?(?: for (?:me|myself))?$/.test(words) ||
    roles.length && (/\b(?:agents?|mcp|connector|integration|management)\b/.test(words) || /^(?:auto(?:matically)? )?(?:set ?up|connect|configure) (?:my )?(?:jira|github|slack|gmail|e-?mail|outlook)\b/.test(words))))
    return {roles, profiles}
  if (roles.length !== 1) return
  const assigned = view.team?.some(m => m.role === roles[0])
  if (/^use (?:my )?.+ profile to (?:check|review|run) /.test(words)) return {roles}
  if (/^(?:talk to|chat with|open) .+\bagent$/.test(words)) return { roles, action: 'talk' }
  if (assigned && /^(?:remove|disconnect) .+\bagent$/.test(words)) return { roles, action: 'remove' }
  if (assigned && /^(?:schedule|check|review|run) .*\bweekdays?\b/.test(words)) return { roles, action: 'schedule' }
  if (/^(?:review|check|triage|summarize|run) (?:my |the )?(?:[\p{L}\p{N}_.-]+ ){0,5}(?:slack(?: mentions)?|jira(?: tickets| issues)?|github(?: reviews)?|pull requests?|e-?mails?|inbox)(?: check| agent)?$/u.test(words)) {
    if (roles[0] === 'email' && !assigned && view.workers.some(w => w.mailbox && w.start && !w.teamOnly) && /^(?:check|review) (?:my )?(?:e-?mail|inbox)$/.test(words)) return
    return {roles, action: 'run'}
  }
}

// A reply can authorize only the last unanswered question on the same device
// and epoch. The model, custom skills and service output never enter this path.
export class TeamChat {
  private pending?: { id: string; phone?: string; epoch: string; until: number; plan: Plan; options?: Reply[] }
  options(id:string,phone:string|undefined,epoch:string,now:number) {
    const pending = this.pending
    return pending?.id === id && pending.phone === phone && pending.epoch === epoch && pending.until > now ? pending.options : undefined
  }
  clear() { this.pending = undefined }

  async reply(text: string, last: string | undefined, view: GeniSnapshot, phone: string | undefined, actions: Actions): Promise<GeniMessage | undefined> {
    if (!view.team) return
    let words = clean(text)
    const prev = this.pending
    const follow = prev && prev.id === last && prev.phone === phone && prev.epoch === view.epoch && prev.until > view.now ? prev.plan : undefined
    if (follow?.recent && /^(?:what about |and |check |how about |use )?(?:my )?(?:personal|work|both)(?: profile| profiles| accounts?)?$/.test(words)) {
      const next = /\b(personal|work|both)\b/.exec(words)![1]
      words = 'check '+next+' '+teamSkills[follow.recent].name.toLowerCase()
    }
    const intent = request(words,view)
    const id = newId()
    const say = (text: string, plan?: Plan, place?: GeniMessage['place'], run?: string, options?:Reply[]): GeniMessage => {
      actions.check()
      if (plan) this.pending = { id, phone, epoch:view.epoch, until:view.now + 15 * 60000, plan, options }
      return {id, at:view.now, role:'assistant', author:assistantName(view), text, place, serviceRun:run, work:{kind:'local',at:view.now}}
    }
    const offer = (text:string, plan:Plan, options:Reply[], place?:GeniMessage['place']) => say(text,plan,place,undefined,options)
    const waiting = waitingForUser(view)
    if ((!last && waiting.length && /^(?:yes|sure|review(?: them| it)?|show me)$/.test(words)) ||
        /^what(?: is|.s) waiting for me$/.test(words)) {
      if (!waiting.length) return say('There are no pending agent decisions on '+view.host+'.')
      return say('You can review '+waiting.length+' pending '+(waiting.length === 1 ? 'decision' : 'decisions')+
        ' in Tasks → Waiting for you.'+(phone ? ' Review command permissions on '+view.host+'.' : ''),undefined,'todo')
    }
    if (!intent && !follow) return
    this.clear()
    if (follow?.retry && /^(?:retry|try again|check again|refresh)$/.test(words))
      return this.reply(follow.retry,undefined,await actions.snapshot(),phone,actions)
    if (follow && /^(?:i )?(?:do not|don.t) have (?:one|an? (?:cli |agent )?(?:profile|account))$/.test(words))
      return offer('On your preferred device, open Tasks → New task to install a CLI. You can also reply “new Codex” or “new Claude” to connect a separate sign-in on '+view.host+'.',
        {...follow,connecting:true,profile:undefined,choices:undefined},newProfiles)
    if (follow && /(?:already use|have) (?:several|multiple|different|two) (?:accounts|profiles|sign-ins)/.test(words))
      return say('Select the existing CLI configuration folder for each account in Agent accounts. Then tell me which profile to use.',
        {...follow,existing:true},'existingProfile')
    if (follow && /^(?:stop|cancel|no|never mind|nevermind)$/.test(words)) return say('I stopped here. Your saved assignments are unchanged.')
    const choose = !intent && follow?.choose
    const operation = intent?.action ?? (choose ? choose.action : undefined)
    let direct: string | undefined
    let suggested: GeniWorker | undefined
    if (operation) {
      const members = choose ? choose.members.map(id => view.team!.find(m => m.id === id)).filter((m): m is TeamAgent => !!m)
        : view.team.filter(m => intent?.roles.includes(m.role))
      if (choose && members.length !== choose.members.length) return say('The assignments changed. Ask again to see the current profiles.')
      const saved = members.map(m => view.workers.find(w => w.id === m.worker)).filter((w): w is GeniWorker => !!w)
      const worker = namedWorker(words, saved)
      const number = choose && /^(?:use |option )?(\d+)$/.exec(words)
      const unqualified = /^(?:talk to|chat with|open|remove|disconnect|check|run|schedule|review|triage|summarize) (?:the |my )?(?:e-?mails?|inbox|jira|slack|github|pull requests?)(?: agent| mentions| tickets| issues| reviews| check)?(?: every weekday.*| weekdays?.*)?$/.test(words)
      const recent = operation === 'talk' && unqualified ? view.runs.find(run => members.some(m => m.id === run.teamId)) : undefined
      direct = number ? members[+number[1]-1]?.id : worker ? members.find(m => m.worker === worker.id)?.id
        : !choose && unqualified && members.length === 1 ? members[0].id : recent?.teamId
      const bothRequested = operation === 'run' && (choose && /^(?:both|check both)(?: profiles| accounts)?$/.test(words) ||
        /^check both (?:email|jira|slack|github)$/.test(words))
      if (bothRequested &&
          members.length === 2 && members.every(m => m.billing === 'subscription' && teamWorker(view,m))) {
        const lines: string[] = []
        for (const member of members) {
          actions.check()
          const result = await actions.run(member.id)
          lines.push(geniWorkerName(teamWorker(view,member)!) + ' · ' + result.message)
        }
        return say(lines.join('\n'), {roles:[],existing:true,auto:false,recent:members[0].role}, 'inbox')
      }
      if (operation === 'run' && intent && !direct && !unqualified && !bothRequested &&
          /\b(?:work|personal)\b/.test(words) && !choose) {
        const requested = /\b(work|personal)\b/.exec(words)![1]
        const provider = eligible(view,intent.roles).filter(w => [w.account,w.profile,w.name.split(' · ')[1]].some(s => s?.toLowerCase() === requested))
        if (!provider.length && !phone) return offer('I don’t see a '+requested+' profile for '+teamSkills[intent.roles[0]].name+
          '. Link an existing CLI folder or say “new Codex” or “new Claude”. Your other profiles stay signed in.',
          {roles:intent.roles,auto:false,existing:true,connecting:true,retry:text}, connectOptions)
        if (provider.length === 1 && !phone) suggested = provider[0]
      }
      if (!direct && !suggested && members.length) {
        const list = members.map((m,i) => {
          const w = saved.find(w => w.id === m.worker)
          return (i+1) + '. ' + (w ? geniWorkerName(w) : 'Profile unavailable')
        })
        const both = operation === 'run' && members.length === 2 && members.every(m => m.billing === 'subscription' && teamWorker(view,m))
        const options = profileOptions(members.map(m => teamWorker(view,m)))
        if (both) options.push(reply('Both'))
        return offer('Which ' + teamSkills[members[0].role].name + ' agent?\n\n' + list.join('\n') +
          '\n\nReply with the profile or number' + (both ? ', or say “both”' : '') + '.',
          {roles:[],auto:false,existing:false,choose:{action:operation,members:members.map(m => m.id),words:choose ? choose.words : words}}, options)
      }
      if (!direct && intent && !members.length && !phone) {
        const profiles = eligible(view,intent.roles)
        const role = teamSkills[intent.roles[0]].name
        const next = {roles:intent.roles,auto:false,existing:true,connecting:true,retry:text}
        if (!profiles.length) return offer('I need a CLI profile to check '+role+'. Reply “new Codex” or “new Claude”, or tell me if you already use multiple accounts.',next,[...connectOptions,reply('I don’t have one')])
        if (profiles.every(w => w.login?.state === 'unknown')) return offer('I couldn’t check the existing sign-ins on '+view.host+
          '. Reply “retry” to check again. You don’t need a new sign-in.',next,[reply('Try again')])
        if (profiles.length === 1 && unqualified && profiles[0].login?.tag) {
          suggested = profiles[0]
        }
      }
    }
    const yes = !!follow && ready.test(words)
    if (direct || yes && (follow.run || follow.remove || follow.schedule)) {
      const who = direct || follow?.run || follow?.remove || follow?.schedule?.id
      const member = view.team.find(m => m.id === who)
      if (!member) return say('The assignment changed. Ask me to check it again.')
      const name = teamSkills[member.role].name
      if (operation === 'talk') {
        const report = view.runs.find(r => r.teamId === member.id && !r.stale && r.findings?.length)
        return { ...say('Opening your ' + name + ' agent.', undefined, 'inbox'), inbox: member.id,
          ...(report ? {serviceRun:report.id} : {}) }
      }
      if (operation === 'remove' || follow?.remove && yes) {
        if (phone) return say('Remove this role in chat on ' + view.host + '.')
        if (!yes || direct) return say('Remove the ' + name + ' role and its schedule? The CLI and service connection will stay in place.', {roles:[],auto:false,existing:false,remove:member.id})
        return say((await actions.remove(member.id)).message)
      }
      const w = teamWorker(view,member)
      if (!w) return say('The assigned profile changed or is unavailable. Check it in Settings → Agents before we continue.', undefined, 'accounts')
      if (operation === 'schedule' || follow?.schedule && yes) {
        if (phone) return say('Ask to schedule this check in chat on ' + view.host + '.')
        if (member.billing !== 'subscription') return say('This profile needs an explicit request for each check.')
        if (!view.runs.some(r => r.teamId === member.id && r.reviewedService && !r.stale))
          return say('Run a first ' + name + ' check before scheduling it. Say “Check my ' + name + '”.')
        if (yes && !direct) return say((await actions.schedule(member.id,follow.schedule!.when,follow.schedule!.edit)).message, undefined, 'calls')
        const match = /\bat (\d{1,2})(?::(\d\d))?\s*(am|pm)?\b/.exec(choose ? choose.words : words)
        if (match && (+match[1] > (match[3] ? 12 : 23) || match[3] && !+match[1] || +(match[2] ?? 0) > 59))
          return say('Give me a weekday time like 9 am or 14:30.')
        const when = new Date(view.now)
        when.setHours(match ? match[3] ? +match[1] % 12 + (match[3] === 'pm' ? 12 : 0) : +match[1] : 9, +(match?.[2] ?? 0), 0, 0)
        if (+when <= view.now) when.setDate(when.getDate()+1)
        const current = view.schedules.find(j=>!j.finished && j.call.team?.id === member.id)
        const edit = current && {id:current.id,version:current.version}
        return say((edit ? 'Change the schedule for ' : 'Schedule ') + name + ' on ' + geniWorkerName(w) + ' every weekday at ' + when.toLocaleTimeString('en', {hour:'numeric',minute:'2-digit'}) +
          ' (' + view.zone + ')? This uses its subscription.', {roles:[], auto:true,existing:true,schedule:{id:member.id,when:+when,edit}})
      }
      if (member.billing === 'api' && (!yes || direct))
        return offer('Run one ' + name + ' check with ' + geniWorkerName(w) + '? API charges may apply.', {roles:[],auto:false,existing:true,run:member.id},[reply('Run once','yes'),cancel])
      const result = await actions.run(member.id)
      return say(geniWorkerName(w)+' · '+result.message, {roles:[],auto:false,existing:true,recent:member.role}, undefined, result.id)
    }
    if (!intent && follow?.recent) return
    if (!intent && /^(?:why|what|when|where|is|how|does|would|should|explain|tell me)\b/.test(words)) return
    const plan: Plan = intent ? {roles:intent.roles, auto:false, existing:false, meetingsNext:intent.inboxSetup === 'both',
      profile: follow && !follow.roles.length && !follow.connecting ? follow.profile : undefined} : {...follow!}
    const answers = teamRoles.filter(r => patterns[r].test(words))
    if (!intent && !plan.roles.length && answers.length) plan.roles = answers
    const profile = intent?.profiles || plan.connecting
    const negative = /\b(?:no|not|never|don.t|without|disable|manual|manually|guide)\b/.test(words)
    const automatic = !negative && /\b(?:auto|automatically|automatic|do it for me)\b/.test(words)
    if (automatic) plan.auto = true
    if (negative) plan.auto = false
    if (!plan.roles.length && !profile) {
      if (!intent) return
      const saved = view.team.map(m => teamSkills[m.role].name + ' — ' + (teamWorker(view,m)?.name ?? 'profile unavailable'))
      return say([saved.length ? saved.join('\n') : 'I can help with email, Jira, Slack and GitHub.', setupSkill('team').connection].join('\n\n'),plan)
    }
    if (phone) return say('Finish setup in Togle on ' + view.host + '. Type /' + setupSkill(plan.roles[0] ?? 'profile').name + ' there. You can ask me to run checks here once it’s connected.')
    const workers = eligible(view,plan.roles)
    const numeric = /^(?:use |option )?(\d+)$/.exec(words)
    const pick = numeric && plan.choices?.[+numeric[1]-1]
    const chosen = suggested ?? (pick ? workers.find(w=>w.id===pick.id && w.scope===pick.scope) :
      intent?.inboxSetup ? undefined : namedWorker(words,workers))
    if (suggested) plan.existing = true
    if (!intent && !chosen && !numeric && !yes && !answers.length && !automatic && !/\b(?:claude|codex)\b/.test(words) &&
      !/^(?:new |create |guide|manual|existing|use |subscription|api|add |connect|sign|i.ve |i have )/.test(words)) return
    if (/\b(?:existing|already connected|connected|outlook)\b/.test(words)) plan.existing = true
    if (/\bapi\b/.test(words)) plan.billing = 'api'
    else if (/\bsubscription\b/.test(words)) plan.billing = 'subscription'
    if (plan.billing === 'api' && (profile && !chosen && !plan.profile || /\bnew (?:claude|codex)\b/.test(words))) {
      return say('Use the CLI folder that already has your API credentials. Choose the folder in Agent accounts, then tell me its nickname.',plan,'existingProfile')
    }
    const provider = /\b(?:new|create|add|connect)(?: an?)?(?: isolated)? (codex|claude)\b/.exec(words)?.[1] ??
      (plan.connecting && !plan.profile && /^(?:claude(?: code)?|codex)$/.test(words) ? words.split(' ')[0] : undefined)
    if (provider && (profile || words.includes('new ')) && plan.billing !== 'api') {
      const id = await actions.connect(provider as ProfileAgent)
      plan.profile = {id}
      plan.connecting = true
      return offer('I opened a separate ' + provider + ' sign-in. Finish there and reply “done”.',plan,[reply('Done'),cancel])
    }
    if (!plan.roles.length && !plan.profile && !chosen) {
      plan.connecting = true
      return offer('Which isolated profile should I connect? Reply “new Claude” or “new Codex”, or name an existing profile. ' + setupSkill('profile').connection,plan,connectOptions,'accounts')
    }
    if (plan.connecting && plan.profile && yes) view = await actions.snapshot()
    const selected = chosen ?? (plan.profile && eligible(view,plan.roles).find(w => w.id === plan.profile!.id))
    if (plan.profile?.scope && !chosen && selected?.scope !== plan.profile.scope || pick && !chosen)
      return say('The profile changed. Please name it again so I can verify the account.',{...plan,profile:undefined,choices:undefined,auto:false})
    if (!selected) {
      if (plan.connecting && plan.profile) return say('Add the new profile to this workspace in Settings → Agents, then reply “done”.',plan,'accounts')
      plan.choices = workers.map(({id,scope}) => ({id,scope}))
      const list = workers.map((w,i) => (i+1)+'. '+geniWorkerName(w)+(w.account ? ' · '+w.account : '')).join('\n')
      const intro = intent?.inboxSetup ? 'Let’s start with email in Inbox.' +
        (plan.meetingsNext ? ' We’ll connect your calendar for Meetings next.' : '') + '\n\n' : ''
      return offer(intro + 'Which profile should handle ' + roleNames(plan.roles) + '?'+(list ? '\n\n'+list+'\n\nReply with a number or name. ' : ' ') +
        'You can also say “new Codex” or “new Claude”.',plan,workers.length ? profileOptions(workers) : connectOptions,
        intent?.inboxSetup ? 'inbox' : undefined)
    }
    const label = geniWorkerName(selected)
    const wasChosen = plan.profile?.id === selected.id && !!plan.profile.scope
    plan.profile = {id:selected.id,scope:selected.scope}
    plan.choices = undefined
    const billing = plan.billing ?? (metered(selected.usage) ? 'api' : selected.login?.tag ? 'subscription' : undefined)
    if (selected.login?.state === 'signed-out' || billing === 'subscription' && !selected.login?.tag &&
      ['codex','claude'].includes(profileAgent(selected.runner)))
      return say(label + ' needs a sign-in. ' + setupSkill('profile').connection, {...plan,connecting:true,profile:{id:selected.id}},'accounts')
    if (!plan.roles.length) return say(label + ' is available. ' + setupSkill('team').connection,{...plan,connecting:false})
    if (!billing) return offer('Does ' + label + ' use a subscription or API + MCP? Keep credentials in the CLI.',
      plan,[reply('Subscription'),reply('API + MCP'),cancel])
    plan.billing = billing
    plan.connecting = false
    const managed = !plan.existing && selected.device === GENI_LOCAL && isProfile(selected.runner)
    const roles = roleNames(plan.roles)
    const existing = view.team?.filter(m => m.worker === selected.id && plan.roles.includes(m.role)) ?? []
    const connector = managed && plan.auto ? 'managed' : 'existing'
    const same = (m:TeamAgent) => m.worker === selected.id && m.scope === selected.scope &&
      m.billing === billing && m.auto === plan.auto && m.connector === connector
    const unchanged = existing.every(same)
    if (!unchanged && (!yes || !wasChosen || plan.replace !== existing.map(m=>m.id).join(','))) {
      plan.replace = existing.map(m=>m.id).join(',')
      return say('Replace the current assignment for ' + roleNames(existing.map(m=>m.role)) + ' with ' + label + '? This cancels its existing schedule. Reply “yes” to replace it.', plan)
    }
    if (!plan.auto && !(yes && wasChosen)) {
      const help = plan.roles.map(r => setupSkill(r).connection).join('\n')
      return offer('Use ' + label + ' for ' + roles + ' (' + (billing === 'api' ? 'API + MCP, billed per check' : 'subscription') + ').\n\n' +
        help + (!selected.folder && selected.device === GENI_LOCAL ? '\nI’ll prepare a separate work folder for this profile.' : '') +
        '\n\nReply “done” when connected' + (managed ? ' or “auto” to register ' + plan.roles.map(r=>teamSkills[r].service).join(', ') + ' MCP' :
          ' or “auto” to use this profile’s existing connection') + '. No check runs during setup.',plan,
        [reply('Done'),reply('Auto'),cancel])
    }
    const results: string[] = []
    for (const role of plan.roles) {
      actions.check()
      const before = view.team?.find(m => m.worker === selected.id && m.role === role)
      const title = teamSkills[role].name
      if (before && same(before)) {
        results.push(title + ' is already assigned to ' + label + '.')
        continue
      }
      const current = view.workers.find(w=>w.id===selected.id)
      if (!current?.scope || current.login?.tag !== selected.login?.tag) return say('The sign-in changed. Review the account in Settings → Agents.',undefined,'accounts')
      try {
        await actions.save({op:'team-save',role,worker:selected.id,scope:current.scope,auto:plan.auto,billing,connector,previous:before?.id},view)
        results.push(title + ' is assigned to ' + label + '.' + (connector === 'managed' ? ' ' + setupSkill(role).connection : ''))
        view = await actions.snapshot()
      } catch (error) {
        actions.check()
        return say([...results, title + ' on ' + label + ' · ' + geniError(error),'Review the profile, then reply “done” to try again or “cancel” to stop.'].join('\n\n'),plan,'accounts')
      }
    }
    if (plan.meetingsNext) {
      const connected = view.calendars.some(c => c.connected && !c.error)
      return say(results.join('\n\n') + '\n\n' + (connected ? 'Your calendar is connected. Review your upcoming meetings.' :
        'Next, choose the profile with calendar MCP access in Calendars and select Check calendar. This reads the next seven days without changing events.'), undefined, connected ? 'meetings' : 'calendars')
    }
    return say(results.join('\n\n') + '\n\n' + (billing === 'api' ? 'API checks can incur charges. ' : '') +
      'To test access, say “Check my ' + teamSkills[plan.roles[0]].name + '”. I’ll request a private summary and drafts only.')
  }
}
