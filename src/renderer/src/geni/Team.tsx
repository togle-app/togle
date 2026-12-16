import { useState } from 'react'
import { GENI_LOCAL, geniWorkerId, geniWorkerName, type GeniWorker } from '@shared/geni'
import { isProfile, loginLabel, profileAgent, type AgentProfile, type ProfileAgent } from '@shared/agent-account'
import { assistantName } from '@shared/geni-presence'
import { teamRoles, teamSkills, teamWorker, type TeamAgent, type TeamPage, type TeamRole } from '@shared/geni-team'
import { runsInTerminal } from '@shared/runner'
import { teamCommand } from '@shared/team-connector'
import { useGeni } from './desktop'
import { Copy, Heading, Row, Section } from './Common'

const guides: Record<TeamRole, string> = {
  email: 'https://developers.google.com/workspace/gmail/api/guides/configure-mcp-server',
  jira: 'https://support.atlassian.com/atlassian-ai-gateway/docs/get-started-with-the-atlassian-remote-mcp-server/',
  slack: 'https://docs.slack.dev/ai/slack-mcp-server/connect-to-harnesses/',
  github: 'https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/customize-copilot/extend-copilot-with-tools-and-context/set-up-the-github-mcp-server'
}

function Guide({ children, step }: { children: React.ReactNode; step: string }) {
  const { view } = useGeni()
  return <div className="g-next g-team-guide" aria-live="polite">
    <small>{assistantName(view)} · {step}</small>{children}
  </div>
}

function ConnectorHelp({ profile, role, register }: { profile: AgentProfile; role: TeamRole; register: boolean }) {
  const windows = window.togle.platform === 'win32'
  const shell = windows ? 'PowerShell' : 'Terminal'
  const service = teamSkills[role].service
  return <details className="g-detail">
    <summary>{register ? 'Connect ' + service + ' yourself' : 'Finish sign-in in this profile'}</summary>
    <p>Run this in {shell} for {profile.name}. {register ? 'It adds the ' + service + ' MCP server to this profile.' :
      profile.agent === 'claude' ? 'Type /mcp, choose togle-' + role + ' and sign in.' : 'Approve access in your browser.'}</p>
    <Copy value={teamCommand(profile, role, register, windows)} label={'Copy ' + shell + ' command'} />
    {register && <ConnectorHelp profile={profile} role={role} register={false} />}
  </details>
}

function AddProfile({ choose }: { choose(id: string): void }) {
  const { client, state, view } = useGeni()
  if (!view?.profiles) return <p>Profile creation is unavailable on this desktop.</p>
  const add = async (agent: ProfileAgent, existing = false) => {
    try {
      const folder = existing ? await window.togle.pickRunnerFolder() : undefined
      if (existing && !folder) return
      const id = await client.addAccount(agent, undefined, folder || undefined)
      if (id) choose(geniWorkerId(GENI_LOCAL, id))
    } catch (error) { client.error(error) }
  }
  return <Section title="New isolated profile">
    <small>I'll open the CLI’s own sign-in. Your other accounts stay signed in.</small>
    <div className="g-actions">
      <button disabled={state.busy} onClick={() => void add('claude')}>+ Claude Code</button>
      <button disabled={state.busy} onClick={() => void add('codex')}>+ Codex</button>
    </div>
    <details className="g-detail"><summary>Use a working CLI configuration</summary>
      <p>Choose a separate configuration folder that already has your subscription or API credentials. Keep keys and passwords out of chat.</p>
      <div className="g-actions">
        <button disabled={state.busy} onClick={() => void add('claude', true)}>Claude folder</button>
        <button disabled={state.busy} onClick={() => void add('codex', true)}>Codex folder</button>
      </div>
    </details>
  </Section>
}

function ProfileStatus({ id }: { id: string }) {
  const { view, client, state } = useGeni()
  const worker = view!.workers.find(w => w.id === id)
  const profile = view!.profiles?.find(p => geniWorkerId(GENI_LOCAL, p.id) === id)
  const current = view!.spaces?.find(s => s.current)
  return <section className="g-section">
    <b>{worker ? geniWorkerName(worker) : profile?.name || 'Profile unavailable'}</b>
    <small>{worker ? loginLabel(worker.login) : 'This profile is outside the selected workspace.'}</small>
    <div className="g-actions">
      {profile && !worker?.login?.tag && <button disabled={state.busy} onClick={() =>
        void client.change({ op: 'profile-signin', id: profile.id })}>Sign in</button>}
      <button disabled={state.busy} onClick={() => void client.refresh(true)}>Check sign-in</button>
      {!worker && current && <button onClick={() => client.push({ page: 'space', id: current.id })}>Add to workspace</button>}
    </div>
  </section>
}

export function Team({ role, initialProfile }: { role?: TeamPage; initialProfile?: string }) {
  const { client, view } = useGeni()
  const [profile, setProfile] = useState('')
  const v = view!
  if (role === 'profile') return <>
    <Heading>Connect a profile</Heading>
    <Guide step="Profile setup"><b>Which account should do the work?</b>
      <p>Choose the CLI you use. Sign in there, then come back and I’ll check the connection.</p></Guide>
    {profile ? <ProfileStatus id={profile} /> : <AddProfile choose={setProfile} />}
    <Row title="Choose a team role" icon="agents" note="Use a connected profile or another installed CLI"
      onClick={() => client.replace({ page: 'team', profile: profile || undefined })} />
    <Row title="Review all sign-ins" icon="wrench" onClick={() => client.push({ page: 'profiles' })} />
  </>
  if (role) return <Role key={role} role={role} initialProfile={initialProfile} />
  const members = v.team ?? []
  const selected = v.workers.find(w => w.id === initialProfile && w.online && !w.accountChanged)
  return <>
    <Heading>My team</Heading>
    <Guide step={v.host}><b>{members.length ? 'What should we check next?' : 'What would you like help with first?'}</b>
      <p>{selected ? 'I’ll start with ' + geniWorkerName(selected) + '. You can change profiles before saving.' :
        'Pick one job. I’ll help you connect a profile, try a check and decide when it should run.'}</p>
    </Guide>
    <Section title="Team skills" detail={<small>{members.length} of {teamRoles.length} set up</small>}>
      {teamRoles.map(key => {
        const skill = teamSkills[key]
        const member = members.find(m => m.role === key)
        const worker = member && teamWorker(v, member)
        return <Row key={key} className="g-team-role" icon={member ? 'agents' : 'plus'} title={skill.name + ' agent'}
          note={member ? worker ? geniWorkerName(worker) + ' · ' + (member.auto ? 'Auto' : 'Guided') : 'Review profile' : skill.summary}
          onClick={() => client.push({ page: 'team', role: key, profile: selected?.id })} />
      })}
    </Section>
    <Row icon="wrench" title="Connect an isolated profile" note="Separate work and personal sign-ins"
      onClick={() => client.push({ page: 'team', role: 'profile' })} />
  </>
}

function Role({ role, initialProfile }: { role: TeamRole; initialProfile?: string }) {
  const { client, view, state } = useGeni()
  const v = view!
  const member = v.team?.find(m => m.role === role)
  const [editing, setEditing] = useState(false)
  return <>
    <Heading action={<button className="link" onClick={() => client.replace({ page: 'team' })}>My team</button>}>
      {teamSkills[role].name} agent
    </Heading>
    {member && !editing ? <Ready member={member} edit={() => setEditing(true)} /> :
      <Setup role={role} previous={member} initialProfile={initialProfile} done={() => setEditing(false)} />}
    {member && editing && <button className="link" disabled={state.busy} onClick={() => setEditing(false)}>Cancel change</button>}
  </>
}

function Setup({ role, previous, initialProfile, done }: {
  role: TeamRole; previous?: TeamAgent; initialProfile?: string; done(): void
}) {
  const { client, view, state } = useGeni()
  const v = view!
  const skill = teamSkills[role]
  const choices = v.workers.filter(w => w.online && !runsInTerminal(w.runner) &&
    (!w.mailbox || role === 'email') && (w.device === GENI_LOCAL || w.start))
  const reuse = !previous && choices.find(w => w.id === initialProfile && w.scope && !w.accountChanged)
  const defaults = previous || (reuse ? v.team?.find(m => m.worker === reuse.id && m.scope === reuse.scope) : undefined)
  const [step, setStep] = useState<1 | 2 | 3>(reuse ? 2 : 1)
  const [auto, setAuto] = useState(defaults?.auto ?? true)
  const [billing, setBilling] = useState<TeamAgent['billing']>(defaults?.billing ?? 'subscription')
  const [managed, setManaged] = useState(false)
  const [folder, setFolder] = useState('')
  const [selected, setSelected] = useState<{ id: string; scope?: string } | undefined>(reuse || undefined)
  const worker = choices.find(w => w.id === selected?.id)
  const profile = worker?.device === GENI_LOCAL && v.profiles?.find(p => p.id === worker.runner)
  const changed = !!selected?.scope && selected.scope !== worker?.scope
  const signedOut = worker?.login?.state === 'signed-out'
  const needsLogin = worker && (signedOut || billing === 'subscription' && !worker.login?.tag &&
    ['claude', 'codex'].includes(profileAgent(worker.runner)))
  const choose = (w: GeniWorker) => {
    setBilling(v.team?.find(m => m.worker === w.id && m.scope === w.scope)?.billing ?? 'subscription')
    setSelected({ id: w.id, scope: w.scope })
    setFolder(''); setManaged(false); setStep(2)
  }
  const save = async () => {
    if (!worker?.scope || changed) return
    const result = await client.change({ op: 'team-save', worker: worker.id, scope: worker.scope,
      previous: previous?.id, role, auto, billing, connector: managed ? 'managed' : 'existing',
      folder: folder || undefined })
    if (result) done()
  }
  if (step === 1) return <>
    <Guide step="1 of 3 · Profile"><b>{skill.summary}</b>
      <p>Choose the account that should do this. I’ll use only that profile for this role.</p>
    </Guide>
    <div className="g-team-options">
      <button aria-pressed={auto} onClick={() => setAuto(true)}>Auto setup</button>
      <button aria-pressed={!auto} onClick={() => { setAuto(false); setManaged(false) }}>Guide me</button>
    </div>
    <small>{auto ? 'I can prepare a work folder and add a service connector to an isolated profile.' :
      'You choose the folder and connect the service in your CLI. I’ll guide you through each step.'}</small>
    {choices.length > 0 && <Section title="Choose a CLI profile">{choices.map(w =>
      <Row key={w.id} title={w.name} icon="agents" disabled={state.busy || !w.scope || w.accountChanged}
        note={[w.host, isProfile(w.runner) ? 'Isolated' : w.account, w.accountChanged ? 'Sign-in changed' : loginLabel(w.login)].filter(Boolean).join(' · ')}
        onClick={() => choose(w)} />)}</Section>}
    {selected && !worker && <ProfileStatus id={selected.id} />}
    <AddProfile choose={id => { setSelected({ id }); setFolder(''); setManaged(auto); setStep(2) }} />
    <small>Other CLIs appear here when Togle can start chat tasks with them.</small>
  </>
  return <>
    <Guide step={step === 2 ? '2 of 3 · Connection' : '3 of 3 · Review'}>
      <b>{step === 2 ? 'How should this profile connect?' : 'Does this look right?'}</b>
      <p>{worker ? geniWorkerName(worker) : 'Finish signing in to the new profile.'}</p>
    </Guide>
    {(!worker || needsLogin || changed) && selected && <ProfileStatus id={selected.id} />}
    {changed && <p className="g-note">The sign-in or folder changed. Choose the profile again.</p>}
    {worker && !changed && step === 2 && <>
      <div className="g-team-options">
        <button aria-pressed={billing === 'subscription'} onClick={() => setBilling('subscription')}>Subscription</button>
        <button aria-pressed={billing === 'api'} onClick={() => setBilling('api')}>API + MCP</button>
      </div>
      <small>{billing === 'subscription' ? 'Choose the billing method already set up in this CLI. Checks use your plan allowance.' :
        'Use a profile already configured for API billing. Each check can incur charges. I’ll ask before each one.'}</small>
      <Section title={skill.name + ' access'}>
        <p>{skill.guide}</p>
        <button className="link" onClick={() => window.togle.openExternal(guides[role])}>Open {skill.service} setup guide</button>
        {profile && !managed && <ConnectorHelp profile={profile} role={role} register />}
        <Row title="Use an existing connection" note="I’ve set up access inside this CLI profile" checked={!managed} onClick={() => setManaged(false)} />
        {auto && profile && <Row className="g-team-role" title={'Add ' + skill.service + ' MCP'} note={'Register togle-' + role + ' in this profile. You approve access with the provider.'}
          checked={managed} onClick={() => setManaged(true)} />}
        {auto && !profile && <small>To add a connector automatically, choose an isolated profile on this desktop.</small>}
      </Section>
      {!worker.folder && <Section title="Working folder">
        <p className="g-path">{folder || (auto ? 'I’ll prepare a separate folder on this desktop.' : 'Select a folder for this agent.')}</p>
        <button onClick={() => void window.togle.pickRunnerFolder().then(dir => { if (dir) setFolder(dir) }, client.error)}>Choose folder</button>
      </Section>}
      <button className="primary" disabled={state.busy || !!needsLogin || !worker.scope || !worker.folder && !folder && !auto}
        onClick={() => { setSelected({ id: worker.id, scope: worker.scope }); setStep(3) }}>Review setup</button>
    </>}
    {worker && !changed && step === 3 && <>
      <Section title={auto ? 'Auto setup' : 'Guided setup'}>
        <b>{billing === 'api' ? 'API + MCP · billed per use' : 'Subscription · uses plan allowance'}</b>
        <p>{managed ? 'Add ' + skill.service + ' MCP to this CLI profile.' : 'Use the existing ' + skill.name + ' connection.'}</p>
        <p className="g-path">{worker.folder || folder || 'New private working folder'}</p>
        <small>{skill.access} No check runs until you request one. The agent will be instructed to draft only.</small>
        {previous && <p>Replacing this role removes its previous schedule.</p>}
      </Section>
      <button className="primary" disabled={state.busy || !!needsLogin} onClick={() => void save()}>
        {state.busy ? 'Setting up…' : managed ? 'Add connector and save' : 'Save ' + skill.name + ' agent'}
      </button>
    </>}
    <button disabled={state.busy} className="link" onClick={() => setStep(step === 3 && !changed ? 2 : 1)}>
      {step === 3 && !changed ? 'Change connection' : 'Choose another profile'}
    </button>
  </>
}

function Ready({ member, edit }: { member: TeamAgent; edit(): void }) {
  const { client, state, view } = useGeni()
  const v = view!
  const [remove, setRemove] = useState(false)
  const worker = teamWorker(v, member)
  const profile = worker?.device === GENI_LOCAL && v.profiles?.find(p => p.id === worker.runner)
  const skill = teamSkills[member.role]
  const job = v.schedules.find(j => !j.finished && j.call.team?.id === member.id)
  const report = v.runs.find(r => r.teamId === member.id)
  const first = !report || report.status !== 'done' || !report.reviewedService || report.stale
  const next = teamRoles.find(role => !v.team?.some(m => m.role === role))
  const run = async () => {
    const result = await client.change({ op: 'team-run', id: member.id })
    if (result?.id) client.push({ page: 'report', id: result.id })
  }
  const schedule = async () => {
    const at = new Date(v.now)
    at.setHours(9, 0, 0, 0)
    if (+at <= v.now) at.setDate(at.getDate() + 1)
    await client.change({ op: 'team-schedule', id: member.id, when: +at })
  }
  return <>
    <Guide step={worker ? first ? 'First check' : 'Your team' : 'Review needed'}>
      <b>{worker ? geniWorkerName(worker) : 'This profile is no longer available.'}</b>
      <p>{!worker ? 'Review the sign-in and folder. I won’t switch to a different account.' :
        first ? 'Try a review to check access. If the CLI asks you to sign in, finish there and try again.' : 'Next time, ask me to “' + skill.example + '”.'}</p>
    </Guide>
    {worker && <Section title={member.billing === 'api' ? 'API + MCP · billed per use' : 'Uses your subscription'}>
      <small className="g-path">{worker.folder}</small>
      {member.connector === 'managed' && first && <p>{profileAgent(worker.runner) === 'claude' ?
        'Open /mcp inside this Claude profile to authorize ' + skill.service + '.' :
        'Complete the browser sign-in for ' + skill.service + ' in this Codex profile.'}</p>}
      {member.connector === 'managed' && first && profile && <ConnectorHelp profile={profile} role={member.role} register={false} />}
      <p>{skill.access} The agent will be asked for a private summary and drafts only.</p>
      <button className="primary" disabled={state.busy || !v.connection.tools} onClick={() => void run()}>Run {skill.name} check</button>
      {!v.connection.tools && <button onClick={() => client.show('models')}>Choose a model with actions</button>}
      {report && <Row title="Latest check" note={report.result || report.status} onClick={() => client.push({ page: 'report', id: report.id })} />}
      {job ? <Row title={job.paused ? 'Weekday check paused' : 'Weekday check scheduled'} note="Manage in Agent calls" onClick={() => client.show('calls')} /> :
        member.auto && member.billing === 'subscription' && !first && <>
          <small>Run once each weekday at 9 AM on {v.host}. Each review uses this profile’s allowance.</small>
          <button disabled={state.busy} onClick={() => void schedule()}>Schedule weekday reviews</button>
        </>}
    </Section>}
    {next && worker && !worker.mailbox && <Row icon="plus" title={'Set up ' + teamSkills[next].name + ' next'}
      note={'Start with ' + worker.name + ' or choose another profile'}
      onClick={() => client.push({ page: 'team', role: next, profile: worker.id })} />}
    <div className="g-actions"><button disabled={state.busy} onClick={edit}>Change setup</button>
      <button className="link" onClick={() => setRemove(!remove)}>{remove ? 'Cancel' : 'Remove role'}</button></div>
    {remove && <button disabled={state.busy} onClick={() => void client.change({ op: 'team-remove', id: member.id })}>Remove role and its schedule</button>}
  </>
}
