import { GENI_LOCAL, geniError, geniWorkerName, type GeniMessage, type GeniResult, type GeniSnapshot, type GeniWorker } from '@shared/geni'
import { isProfile, profileAgent, type ProfileAgent } from '@shared/agent-account'
import { teamRoles, teamSkills, teamWorker, type TeamAgent, type TeamRole, type TeamSave } from '@shared/geni-team'
import { runsInTerminal } from '@shared/runner'
import { metered } from '@shared/geni-logic'
import { assistantName } from '@shared/geni-presence'
import { setupSkill, skillByName } from './skills'
import { newId, type Check } from './workspace'

type Selection = Pick<GeniWorker, 'id' | 'scope'>
type ScheduleEdit = {id:string; version:number}
type Plan = {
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

function request(words: string, view: GeniSnapshot) {
  const slash = words.startsWith('/') && skillByName(words.split(/\s+/)[0].slice(1))
  const roles = teamRoles.filter(r => patterns[r].test(words))
  const setup = /^(?:automatically |auto )?(?:set ?up|build|connect|configure|create|add|start|manage|walk me through setting up)\b/.test(words)
  const profiles = !!slash && slash.name === 'connect-profile' || setup && /\b(?:isolated |agent |cli |claude |codex )?(?:profiles?|sign-ins?)\b/.test(words)
  if (slash) return { roles, profiles }
  if (/\b(?:session|conversation|terminal)s?\b/.test(words)) return
  if (/^(?:show|open|list) (?:my |the )?(?:agent )?team$/.test(words)) return {roles:[],profiles:false}
  if (setup && (profiles || /\b(?:agent )?team(?: of agents)?(?: for (?:me|myself))?$/.test(words) ||
    roles.length && (/\b(?:agents?|mcp|connector|integration|management)\b/.test(words) || /^(?:auto(?:matically)? )?(?:set ?up|connect|configure) (?:my )?(?:jira|github|slack|gmail|e-?mail|outlook)\b/.test(words))))
    return {roles, profiles}
  if (roles.length !== 1) return
  const member = view.team?.find(m => m.role === roles[0])
  if (member && /^(?:remove|disconnect) (?:the |my )?(?:email|jira|slack|github) agent$/.test(words)) return {roles, remove:member.id}
  if (member && /^(?:schedule|check|review|run) .*\bweekdays?\b/.test(words)) return {roles, schedule:member.id}
  if (/^(?:review|check|triage|summarize|run) (?:my |the )?(?:slack(?: mentions)?|jira(?: tickets| issues)?|github(?: reviews)?|pull requests?|e-?mails?|inbox)(?: check| agent)?$/.test(words)) {
    if (roles[0] === 'email' && !member) return
    return {roles, run:member?.id}
  }
}

// A reply can authorize only the last unanswered question on the same device
// and epoch. The model, custom skills and service output never enter this path.
export class TeamChat {
  private pending?: { id: string; phone?: string; epoch: string; until: number; plan: Plan }
  clear() { this.pending = undefined }

  async reply(text: string, last: string | undefined, view: GeniSnapshot, phone: string | undefined, actions: Actions): Promise<GeniMessage | undefined> {
    if (!view.team) return
    const words = clean(text)
    const prev = this.pending
    const follow = prev && prev.id === last && prev.phone === phone && prev.epoch === view.epoch && prev.until > view.now ? prev.plan : undefined
    const intent = request(words,view)
    const id = newId()
    const say = (text: string, plan?: Plan, place?: GeniMessage['place'], run?: string): GeniMessage => {
      actions.check()
      if (plan) this.pending = { id, phone, epoch:view.epoch, until:view.now + 15 * 60000, plan }
      return {id, at:view.now, role:'assistant', author:assistantName(view), text, place, serviceRun:run, work:{kind:'local',at:view.now}}
    }
    if (!intent && !follow) return
    this.clear()
    if (follow && /^(?:stop|cancel|no|never mind|nevermind)$/.test(words)) return say('I stopped here. Your saved assignments are unchanged.')
    const direct = intent && (intent.run || intent.remove || intent.schedule)
    const yes = !!follow && ready.test(words)
    if (direct || yes && (follow.run || follow.remove || follow.schedule)) {
      const who = direct || follow?.run || follow?.remove || follow?.schedule?.id
      const member = view.team.find(m => m.id === who)
      if (!member) return say('The assignment changed. Ask me to check it again.')
      const name = teamSkills[member.role].name
      if (intent?.remove || follow?.remove && yes) {
        if (phone) return say('Remove this role in chat on ' + view.host + '.')
        if (!yes || direct) return say('Remove the ' + name + ' role and its schedule? The CLI and service connection will stay in place.', {roles:[],auto:false,existing:false,remove:member.id})
        return say((await actions.remove(member.id)).message)
      }
      const w = teamWorker(view,member)
      if (!w) return say('The assigned profile changed or is unavailable. Check it in Settings → Agents before we continue.', undefined, 'accounts')
      if (intent?.schedule || follow?.schedule && yes) {
        if (phone) return say('Ask to schedule this check in chat on ' + view.host + '.')
        if (member.billing !== 'subscription') return say('This profile needs an explicit request for each check.')
        if (!view.runs.some(r => r.teamId === member.id && r.reviewedService && !r.stale))
          return say('Run a first ' + name + ' check before scheduling it. Say “Check my ' + name + '”.')
        if (yes && !direct) return say((await actions.schedule(member.id,follow.schedule!.when,follow.schedule!.edit)).message, undefined, 'calls')
        const match = /\bat (\d{1,2})(?::(\d\d))?\s*(am|pm)?\b/.exec(words)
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
        return say('Run one ' + name + ' check with ' + geniWorkerName(w) + '? API charges may apply.', {roles:[],auto:false,existing:true,run:member.id})
      const result = await actions.run(member.id)
      return say(result.message, undefined, undefined, result.id)
    }
    if (!intent && /^(?:why|what|when|where|is|how|does|would|should|explain|tell me)\b/.test(words)) return
    const plan: Plan = intent ? {roles:intent.roles, auto:false, existing:false,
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
    const chosen = pick ? workers.find(w=>w.id===pick.id && w.scope===pick.scope) : namedWorker(words,workers)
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
      return say('I opened a separate ' + provider + ' sign-in. Finish there and reply “done”.',plan)
    }
    if (!plan.roles.length && !plan.profile && !chosen) {
      plan.connecting = true
      return say('Which isolated profile should I connect? Reply “new Claude” or “new Codex”, or name an existing profile. ' + setupSkill('profile').connection,plan,'accounts')
    }
    if (plan.connecting && plan.profile && yes) view = await actions.snapshot()
    const selected = chosen ?? (plan.profile && eligible(view,plan.roles).find(w => w.id === plan.profile!.id))
    if (plan.profile?.scope && !chosen && selected?.scope !== plan.profile.scope || pick && !chosen)
      return say('The profile changed. Please name it again so I can verify the account.',{...plan,profile:undefined,choices:undefined,auto:false})
    if (!selected) {
      if (plan.connecting && plan.profile) return say('Add the new profile to this workspace in Settings → Agents, then reply “done”.',plan,'accounts')
      plan.choices = workers.map(({id,scope}) => ({id,scope}))
      const list = workers.map((w,i) => (i+1)+'. '+geniWorkerName(w)+(w.account ? ' · '+w.account : '')).join('\n')
      return say('Which profile should handle ' + roleNames(plan.roles) + '?'+(list ? '\n\n'+list+'\n\nReply with a number or name. ' : ' ') +
        'You can also say “new Codex” or “new Claude”.',plan)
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
    if (!billing) return say('Does ' + label + ' use a subscription or API + MCP? Keep credentials in the CLI.',plan)
    plan.billing = billing
    plan.connecting = false
    const managed = !plan.existing && selected.device === GENI_LOCAL && isProfile(selected.runner)
    const roles = roleNames(plan.roles)
    const existing = view.team?.filter(m => plan.roles.includes(m.role)) ?? []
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
      return say('Use ' + label + ' for ' + roles + ' (' + (billing === 'api' ? 'API + MCP, billed per check' : 'subscription') + ').\n\n' +
        help + (!selected.folder && selected.device === GENI_LOCAL ? '\nI’ll prepare a separate work folder for this profile.' : '') +
        '\n\nReply “done” when connected' + (managed ? ' or “auto” to register ' + plan.roles.map(r=>teamSkills[r].service).join(', ') + ' MCP' :
          ' or “auto” to use this profile’s existing connection') + '. No check runs during setup.',plan)
    }
    const results: string[] = []
    for (const role of plan.roles) {
      actions.check()
      const before = view.team?.find(m=>m.role===role)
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
        return say([...results,geniError(error),'Review the profile, then reply “done” to try again or “cancel” to stop.'].join('\n\n'),plan,'accounts')
      }
    }
    return say(results.join('\n\n') + '\n\n' + (billing === 'api' ? 'API checks can incur charges. ' : '') +
      'To test access, say “Check my ' + teamSkills[plan.roles[0]].name + '”. I’ll request a private summary and drafts only.')
  }
}
