import { useEffect, useState } from 'react'
import { deviceUpdateInstructions, LINUX_BETA_RELEASES, type ReachDevice, type ReachState } from '@shared/reach'
import { Field, FormOver, Row, Section, Toggle, useOneOpen } from './Rows'
import { keepAnswer, keptAnswer } from './kept'

// Settings → Devices: view and manage the devices connected through Togle Pro.

const api = window.togle
const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')

const ROLE_WORDS: Record<ReachDevice['role'], string> = {
  computer: 'A computer you sit at',
  server: 'A server · runs agents only',
  phone: 'A phone'
}
const JOINS_AS: Record<ReachDevice['role'], string> = {
  computer: 'joins as a computer you sit at.',
  server: 'joins as a server that can share its own agents.',
  phone: 'joins as a phone.'
}

/** Reach's state, kept current. */
export function useReach(): ReachState | null {
  const [state, setState] = useState<ReachState | null>(() => keptAnswer('reach.state') ?? null)
  useEffect(() => {
    let live = true
    let generation = 0
    const read = (): void => {
      const request = ++generation
      void api.reachState().then(value => {
        if (!live || request !== generation) return
        keepAnswer('reach.state', value)
        setState(value)
      }, () => undefined)
    }
    read()
    const off = api.onReachChanged(read)
    // A code's time left, and devices coming and going, without a message for each second.
    const timer = setInterval(read, 5_000)
    return () => { live = false; off(); clearInterval(timer) }
  }, [])
  return state
}

export function Devices({ reveal = false }: { reveal?: boolean }) {
  const reach = useReach()
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const available = reach?.available
  // A Windows setup link can open Settings before the first Reach state has arrived.
  useEffect(() => {
    if (!reveal || !available) return
    const section = document.getElementById('settings-devices')
    section?.scrollIntoView({ block: 'start' })
    section?.querySelector<HTMLElement>('h3')?.focus({ preventScroll: true })
  }, [reveal, available])
  if (!reach?.available) return null
  const run = async (what: string, work: () => Promise<unknown>): Promise<void> => {
    setBusy(what); setError('')
    try { await work() } catch (failure) { setError(errorText(failure)) } finally { setBusy('') }
  }
  const member = reach.standing === 'member' && !reach.needsInvitation
  return (
    <Section id="settings-devices" title="Devices">
      {member ? <Member reach={reach} busy={busy} run={run} /> : <NotYet reach={reach} busy={busy} run={run} />}
      {reach.problem && !reach.waitingForRecovery && <p className="error" role="alert">{reach.problem}</p>}
      {error && <p className="error" role="alert">{error}</p>}
    </Section>
  )
}

interface PartProps { reach: ReachState; busy: string; run: (what: string, work: () => Promise<unknown>) => Promise<void> }

/** Enable this computer, pair it with an existing group, or replace a lost first computer. */
function NotYet({ reach, busy, run }: PartProps) {
  const [recovering, setRecovering] = useOneOpen()
  const [recoveryKey, setRecoveryKey] = useState('')
  const cancelRecovery = (): void => { setRecovering(false); setRecoveryKey('') }
  if (reach.accountPaused) return <Row label={false} name="Remote access is paused" note="Sign in under Accounts with the Togle account that connected this computer." />
  if (reach.waitingForRecovery) return <>
    <Row label={false} name="Reconnect this computer" note={reach.problem ?? 'Open Settings → Devices on the replacement computer to approve this device.'} />
    <JoinByInvitation reach={reach} busy={busy} run={run} />
  </>
  if (reach.needsInvitation) return <JoinByInvitation reach={reach} busy={busy} run={run} />
  if (reach.code) return <ShowingCode reach={reach} busy={busy} run={run} />
  const connecting = reach.link === 'connecting'
  return (
    <>
      {reach.account ? (
        <Row label={false} name="Enable remote access" note="Use this computer to manage a new group and share its agent sessions.">
          <button className="small" disabled={!!busy || connecting} onClick={() => void run('connect', () => api.reachConnect())}>{busy === 'connect' || connecting ? 'Enabling…' : 'Enable remote access'}</button>
        </Row>
      ) : <Row label={false} name="Enable remote access" note="Sign in under Accounts to set up this computer." />}
      {reach.cloudflareOnly ? <JoinByInvitation reach={reach} busy={busy} run={run} /> : <Row label={false} name="Join your devices" note={reach.standing === 'removed' ? 'This computer was removed. Pair it again to regain access.' : 'Enter this computer’s code on the computer that manages your group.'}>
        <button className="ghost small" disabled={!!busy} onClick={() => void run('code', () => api.reachShowCode())}>{busy === 'code' ? 'Getting a code…' : 'Show a code'}</button>
      </Row>}
      {reach.account && (
        <Row label={false} name="Recover your devices" note="Use your saved recovery key to replace a lost managing computer.">
          <button className="ghost small" disabled={!!busy || connecting} onClick={() => setRecovering(true)}>Use recovery key</button>
        </Row>
      )}
      {recovering && (
        <FormOver label="Recover your devices" busy={!!busy} onClose={cancelRecovery} onSubmit={() => {
          const key = recoveryKey.trim()
          setRecoveryKey('')
          void run('recover', async () => { await api.reachStartAgain(key); cancelRecovery() })
        }}>
          <Field name="Recovery key" note="After replacing the managing computer, review the devices waiting to reconnect here.">
            <input type="password" aria-label="Recovery key" autoComplete="off" spellCheck={false} maxLength={120} value={recoveryKey} onChange={event => setRecoveryKey(event.target.value)} />
          </Field>
          <div className="row">
            <button className="primary" disabled={!!busy || !recoveryKey.trim()}>{busy === 'recover' ? 'Recovering…' : 'Recover'}</button>
            <button type="button" className="ghost" disabled={!!busy} onClick={cancelRecovery}>Cancel</button>
          </div>
        </FormOver>
      )}
    </>
  )
}

function JoinByInvitation({ reach, busy, run }: PartProps) {
  const [invitation, setInvitation] = useState('')
  if (!reach.account) return <Row label={false} name="Join your devices" note="Sign in under Accounts to use an invitation." />
  if (reach.joiningInvitation) return (
    <Row label={false} name="Join your devices" note="Approve this computer on the managing computer.">
      <button className="ghost small" disabled={!!busy} onClick={() => void run('cancel-pair', () => api.reachCancelCode())}>Cancel</button>
    </Row>
  )
  return (
    <form className="setting stacked" onSubmit={event => {
      event.preventDefault()
      const code = invitation.trim()
      if (!code) return
      setInvitation('')
      void run('join', () => api.reachJoinInvitation(code))
    }}>
      <Field name="Pairing invitation" note="Copy an invitation from a device already connected to your Togle account.">
        <input type="password" aria-label="Pairing invitation" spellCheck={false} autoComplete="off" maxLength={1200}
          value={invitation} onChange={event => setInvitation(event.target.value)} />
      </Field>
      <button className="small" disabled={!!busy || !invitation.trim()}>Use invitation</button>
    </form>
  )
}

/** This device's code, to type into a computer of the group: it works once, for a few minutes. */
function ShowingCode({ reach, busy, run }: PartProps) {
  const code = reach.code!
  const left = Math.max(0, Math.round((code.expiresAt - Date.now()) / 60_000))
  return (
    <div className="setting stacked reach-code" role="group" aria-label="This computer's code">
      <span className="name">This computer’s code</span>
      <strong className="reach-code-value" aria-live="polite">{code.code}</strong>
      <span className="note">
        {code.joined ? 'A computer is adding this one. Answer there.' : `Type it into Togle on a computer you use: Settings → Devices → Add a device. It works once${left ? `, for ${left} more minute${left === 1 ? '' : 's'}` : ''}.`}
      </span>
      {code.problem && <span className="note">{code.problem}</span>}
      <span className="control"><button className="ghost small" disabled={!!busy} onClick={() => void run('cancel', () => api.reachCancelCode())}>Cancel</button></span>
    </div>
  )
}

function sharesRecentSessions(reach: ReachState): boolean {
  return !!reach.sharedFolder && reach.shareSubfolders === true && reach.shareTerminalHistory === true
}

function ShareSessionsButton({ reach, busy, run }: PartProps) {
  const folder = reach.sharedFolder
  const ready = sharesRecentSessions(reach)
  const current = folder && !ready
  return (
    <button className="small" disabled={!!busy} onClick={() => void run(current ? 'share-current' : 'folder', () =>
      current ? api.reachShareFolder('current', folder) : api.reachShareFolder(true))}>
      {busy === 'share-current' ? 'Sharing…' : busy === 'folder' ? 'Opening…' : ready ? 'Change folder' : 'Share sessions'}
    </button>
  )
}

function SessionSharing({ reach, busy, run }: PartProps) {
  const folder = reach.sharedFolder
  const ready = sharesRecentSessions(reach)
  return (
    <>
      <Row label={false} className="reach-sharing" name="Sessions from this computer" note={folder ? (
        <>
          <span className="free-text">{folder}</span><br />
          {reach.shareTerminalHistory ? 'Recent Togle and terminal conversations' : 'Recent Togle-managed sessions'}
          {reach.shareSubfolders ? ' in this folder and its subfolders.' : ' in this folder.'}
          {!ready && <> <strong>Share sessions</strong> includes terminal conversations and subfolders.</>}
        </>
      ) : 'Share recent conversations in a project folder and its subfolders, including conversations started in a terminal.'}>
        <div className="row">
          <ShareSessionsButton reach={reach} busy={busy} run={run} />
          {folder && <button className="ghost small" disabled={!!busy} onClick={() => void run('stop-sharing', () => api.reachShareFolder(false))}>Stop sharing</button>}
        </div>
      </Row>
      {folder && (
        <details className="more">
          <summary>Sharing options</summary>
          <Toggle name="Include subfolders"
            note="Share sessions in subfolders and let desktops with Terminal access choose or create folders inside this project."
            checked={reach.shareSubfolders === true} disabled={!!busy} onChange={on => void run('subfolders', () => api.reachShareSubfolders(on))} />
          <Toggle name="Include terminal conversations"
            note="Let paired devices read recent conversations started outside Togle in the shared folder."
            checked={reach.shareTerminalHistory === true} disabled={!!busy} onChange={on => void run('terminal-history', () => api.reachShareTerminalHistory(on))} />
          {!ready && <Row label={false} name="Shared folder">
            <button className="ghost small" disabled={!!busy} onClick={() => void run('folder', () => api.reachShareFolder(true))}>Change folder</button>
          </Row>}
        </details>
      )}
    </>
  )
}

/** One of the person's devices: the connection, the list with Remove, what others may do here, and adding a device. */
function Member({ reach, busy, run }: PartProps) {
  const manages = reach.canManageDevices === true
  return (
    <>
      <Row label={false} name="Connection" note={connectionWords(reach)} />
      {reach.canReconnectDevices && <ReconnectDevices key={reach.me?.device} busy={busy} run={run} />}
      {reach.hostedBeta && <SessionSharing reach={reach} busy={busy} run={run} />}
      {reach.devices.map((device) => (
        <Row key={device.device} label={false} name={<span className="reach-device"><span className={`reach-dot ${device.online ? 'on' : ''}`} aria-hidden="true" /><span className="free-text">{device.name}</span></span>} note={device.me ? 'This computer' : deviceNote(device)}>
          {device.role === 'server' && device.updateRequired &&
            <button type="button" className="quiet-action" onClick={() => api.openExternal(LINUX_BETA_RELEASES)}>Linux beta releases</button>}
          {manages && !device.updateRequired && device.update?.canUpdate && device.update.available && device.update.phase !== 'queued' && device.update.phase !== 'installing' && (
            <div className="row">
              <button className="small" disabled={!!busy || !device.online}
                onClick={() => void run(`update-${device.device}`, () => api.reachHostUpdate(device.device, device.update!.available!, 'now'))}>Update now</button>
              <button className="ghost small" disabled={!!busy || !device.online}
                onClick={() => void run(`update-${device.device}`, () => api.reachHostUpdate(device.device, device.update!.available!, 'when-idle'))}>Update when idle</button>
            </div>
          )}
          {device.notifications !== undefined && (
            <label className="reach-device-switch" title="Show approval requests and questions from this device on this computer.">
              <span>Notifications</span>
              <input type="checkbox" role="switch" className="switch" aria-label={`Notifications from ${device.name}`}
                checked={device.notifications} disabled={!!busy}
                onChange={event => {
                  const on = event.target.checked
                  void run(`notifications-${device.device}`, () => api.reachDeviceNotifications(device.device, on))
                }} />
            </label>
          )}
          {device.remoteControl !== undefined && (
            <label className="reach-device-switch" title="Turn off to make this device view-only here.">
              <span>Remote control</span>
              <input type="checkbox" role="switch" className="switch" aria-label={`Remote control from ${device.name}`}
                checked={device.remoteControl} disabled={!!busy} onChange={event => {
                  const allow = event.target.checked
                  void run(`control-${device.device}`, () => api.reachControlAccess(device.device, allow))
                }} />
            </label>
          )}
          {device.chatReplies !== undefined && (
            <label className="reach-device-switch" title="Allow this device to send Chat replies when remote control is on.">
              <span>Chat replies</span>
              <input type="checkbox" role="switch" className="switch" aria-label={`Chat replies from ${device.name}`}
                checked={device.chatReplies} disabled={!!busy} onChange={event => {
                  const allow = event.target.checked
                  void run(`chat-${device.device}`, () => api.reachChatAccess(device.device, allow))
                }} />
            </label>
          )}
          {device.agentUsage !== undefined && (
            <label className="reach-device-switch" title="Show this computer’s agent usage and account limits on this phone.">
              <span>Agent usage</span>
              <input type="checkbox" role="switch" className="switch" aria-label={`Share agent usage with ${device.name}`}
                checked={device.agentUsage} disabled={!!busy} onChange={event => {
                  const allow = event.target.checked
                  void run(`usage-${device.device}`, () => api.reachUsageAccess(device.device, allow))
                }} />
            </label>
          )}
          {!device.me && device.role === 'computer' && reach.terminalPeers && (
            <button className="quiet-action" disabled={!!busy || (!reach.terminalPeers.includes(device.device) && (!reach.actOnThis || !reach.sharedFolder || !device.remoteControl))}
              title={device.remoteControl ? 'Lets this desktop start tasks in the shared folder, use agent terminals, and approve supported requests.' : 'Enable Remote control for this desktop first.'}
              onClick={() => void run(`terminal-${device.device}`, () => api.reachTerminalAccess(device.device, !reach.terminalPeers?.includes(device.device)))}>
              {reach.terminalPeers.includes(device.device) ? 'Revoke Terminal access' : 'Allow remote Terminal'}
            </button>
          )}
          {!device.me && manages && (
            <button className="quiet-action" aria-label={`Remove ${device.name}`} disabled={!!busy} onClick={() => void run(`remove-${device.device}`, () => api.reachRemove(device.device))}>
              {busy === `remove-${device.device}` ? 'Removing…' : 'Remove'}
            </button>
          )}
        </Row>
      ))}
      {reach.devices.filter(device => (device.me || manages) && device.phoneAccess?.length).map(host => (
        <HostPhoneControls key={host.device} host={host} reach={reach} busy={busy} run={run} />
      ))}
      <Toggle name="Other devices may act on this computer" note="Only devices you allow can act here. Turn this off to make shared sessions view-only for all devices." checked={reach.actOnThis} disabled={!!busy} onChange={(on) => void run('act', () => api.reachActOnThis(on))} />
      {(manages || reach.canPairDevices) && <AddDevice reach={reach} busy={busy} run={run} />}
      {manages && reach.account && <SaveRecoveryKey key={reach.me?.device} reach={reach} busy={busy} run={run} />}
      {!!reach.acted.length && (
        <Row label={false} name="Done here from other devices" note={
          <span className="reach-acted">{reach.acted.slice(0, 5).map((item) => <span key={`${item.at}-${item.device}`}>{new Date(item.at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })} · {item.name}: {item.what}</span>)}</span>
        } />
      )}
      {reach.account && (
        <Row label={false} name={<>Togle account · <span className="free-text">{reach.account.email}</span></>} note="Signing out pauses remote access on this computer. Sign back in to resume.">
          <button className="ghost small" disabled={!!busy} onClick={() => void run('out', () => api.reachSignOut())}>Sign out</button>
        </Row>
      )}
    </>
  )
}

function HostPhoneControls({ host, reach, busy, run }: PartProps & { host: ReachDevice }) {
  const phones = host.phoneAccess?.flatMap(item => {
    const phone = reach.devices.find(device => device.device === item.device && device.role === 'phone')
    return phone ? [{ ...item, name: phone.name }] : []
  })
  if (!phones?.length) return null
  return (
    <details className="more reach-host-phone-access">
      <summary>Phone access on {host.name}</summary>
      {phones.map(({ device, name, access }) => (
        <Row key={device} label={false} name={name}
          note={access === 'chat'
            ? host.me && !reach.actOnThis ? 'Approved for Chat and task controls. Remote actions are paused here.' : 'Can reply, answer questions and stop shared tasks.'
            : access === 'control' ? 'Task controls allowed.' : 'View only.'}>
          <div className="row">
            {access !== 'chat' && <button className="small" disabled={!!busy || !host.online}
              onClick={() => void run('host-phone-access', () => api.reachHostPhoneAccess(host.device, device, true))}>Allow replies and task controls</button>}
            {access !== 'view' && <button className="ghost small" disabled={!!busy || !host.online}
              onClick={() => void run('host-phone-access', () => api.reachHostPhoneAccess(host.device, device, false))}>Make view only</button>}
          </div>
        </Row>
      ))}
    </details>
  )
}

function ReconnectDevices({ busy, run }: Pick<PartProps, 'busy' | 'run'>) {
  const [devices, setDevices] = useState<Awaited<ReturnType<typeof api.reachRecoveryRequests>>>([])
  const [selected, setSelected] = useState(() => new Set<string>())
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let active = true
    let checking = false
    const refresh = async () => {
      if (checking || document.hidden) return
      checking = true
      try {
        const requests = await api.reachRecoveryRequests()
        if (active) { setDevices(requests); setFailed(false) }
      } catch {
        if (active) setFailed(true)
      } finally { checking = false }
    }
    void refresh()
    const timer = setInterval(() => void refresh(), 10_000)
    document.addEventListener('visibilitychange', refresh)
    return () => {
      active = false
      clearInterval(timer)
      document.removeEventListener('visibilitychange', refresh)
    }
  }, [])
  const approved = devices.filter(device => selected.has(device.device)).map(device => device.device)
  const note = failed ? 'Couldn’t check for returning devices. Togle will try again.'
    : devices.length ? 'Select the devices you recognize. Remote control and Terminal access require their own approvals.'
    : 'Open Togle on the devices you want to reconnect. They’ll appear here when ready.'
  return (
    <>
      <Row label={false} name="Reconnect your devices" note={note} />
      {devices.map(device => (
        <Row key={device.device} label={false} name={device.name} note={ROLE_WORDS[device.role]}>
          <input type="checkbox" aria-label={`Reconnect ${device.name}`} disabled={!!busy}
            checked={selected.has(device.device)} onChange={event => {
              const checked = event.target.checked
              setSelected(current => {
                const next = new Set(current)
                if (checked) next.add(device.device)
                else next.delete(device.device)
                return next
              })
            }} />
        </Row>
      ))}
      {!!devices.length && <div className="setting">
        <button type="button" className="primary small" disabled={!!busy || failed || approved.length === 0}
          onClick={() => void run('reconnect-devices', async () => {
            await api.reachApproveRecovery(approved)
            setSelected(new Set())
            setDevices(await api.reachRecoveryRequests())
          })}>{busy === 'reconnect-devices' ? 'Reconnecting…' : 'Reconnect selected devices'}</button>
      </div>}
    </>
  )
}

function deviceNote(device: ReachDevice): string {
  if (device.updateRequired) return `Update required. ${deviceUpdateInstructions(device.role)}`
  const kind = ROLE_WORDS[device.role] + (device.online ? '' : ' · offline')
  const update = device.update
  if (!update) return kind
  const installed = `${kind} · Togle ${update.current}`
  if (!update.available) return update.phase === 'failed' ? `${installed} · Couldn't check for updates` : installed
  const what = update.phase === 'queued' ? 'will install when idle' : update.phase === 'installing' ? 'is installing'
    : update.phase === 'failed' ? 'update failed' : 'available'
  return `${installed} · ${update.available} ${what}`
}

function SaveRecoveryKey({ reach, busy, run }: PartProps) {
  const [copied, setCopied] = useState(false)
  return <Row label={false} name="Recovery key" note={copied ? 'Copied. Paste it into your password manager.' : 'Save a backup in your password manager in case you lose this computer.'}>
    <button className="ghost small" disabled={!!busy || reach.link !== 'member'} onClick={() => void run('copy-recovery', async () => { await api.reachCopyRecovery(); setCopied(true) })}>Copy recovery key</button>
  </Row>
}

function PairingInvite({ invite, busy, cancel, cloudflare }: { invite: NonNullable<ReachState['invite']>; busy: boolean; cancel: () => void; cloudflare?: boolean }) {
  const [image, setImage] = useState<{ code: string; url: string }>()
  const [failed, setFailed] = useState(false)
  const [copyStatus, setCopyStatus] = useState('')
  useEffect(() => {
    if (invite.joined) return
    let active = true
    void import('qrcode').then(qr => qr.toDataURL(invite.code, { width: 200, margin: 4 })).then(
      url => { if (active) setImage({ code: invite.code, url }) },
      () => { if (active) setFailed(true) }
    )
    return () => { active = false }
  }, [invite.code, invite.joined])
  return (
    <div className="setting stacked reach-code" role="group" aria-label={cloudflare ? 'Device pairing invitation' : 'Phone pairing invitation'}>
      <span className="name">{cloudflare ? 'Pair a device' : 'Pair your phone'}</span>
      {invite.joined ? <span className="note">{cloudflare ? 'Checking the device…' : 'Checking the phone…'}</span> : (
        <>
          <span className="note">In Togle on your phone, sign in and choose Scan QR code.</span>
          {image?.code === invite.code && <img src={image.url} alt="One-time Togle pairing QR code" width={200} height={200} />}
          {failed && <span className="note" role="status">The QR code could not open. You can copy the invitation instead.</span>}
          <span className="note">{cloudflare ? 'You can also copy the invitation and paste it into Togle on the other device.' : 'To pair without a camera, copy the invitation and paste it into Togle on your own phone.'}</span>
          <span className="control"><button className="ghost small" disabled={busy} onClick={() => {
            void navigator.clipboard.writeText(invite.code).then(() => setCopyStatus('Invitation copied.'), () => setCopyStatus('Could not copy the invitation.'))
          }}>Copy invitation</button></span>
          <span className="note" role="status">{copyStatus}</span>
        </>
      )}
      <span className="control"><button className="ghost small" disabled={busy} onClick={cancel}>Cancel</button></span>
    </div>
  )
}

function connectionWords(reach: ReachState): string {
  if (reach.link === 'member') {
    if (reach.connection === 'needs-pro') return 'Connect your devices with Togle Pro.'
    if (reach.connection === 'off') return 'The device connection is off for your Togle account.'
    return 'Your device connection is on.'
  }
  if (reach.link === 'refused') return 'This computer couldn’t connect to your devices.'
  return 'Not connected right now. Togle keeps working on this computer, and shows the others as offline.'
}

/** Add a device: type the code it shows, read what joins and as what, then say yes. */
function PairingApproval({ reach, busy, run }: PartProps) {
  const [allowControl, setAllowControl] = useState(false)
  const adding = reach.adding!
  const disabled = !!busy || adding.stage === 'adding'
  const confirm = (shareAccess = false) => void run('confirm', () => shareAccess
    ? api.reachConfirmAdd(adding.device!, false, true)
    : api.reachConfirmAdd(adding.device!, adding.canAllowControl && allowControl))
  return (
    <div className="setting stacked" role="group" aria-label="Add this device?">
      <span className="name">Add {adding.name}?</span>
      <span className="note">{adding.name} {JOINS_AS[adding.role ?? 'computer']}</span>
      {adding.canShareAccess && (
        <span className="note">Share the sessions, Chat replies, and task controls this device can use. Each host’s sharing settings apply. Terminal access is separate.</span>
      )}
      {!adding.canShareAccess && adding.role !== 'server' && (
        <span className="note">{adding.alreadyPaired ? 'It keeps its current access.' : 'View only on this computer by default.'}</span>
      )}
      {adding.canAllowControl && (
        <>
          <label className="reach-device-switch">
            <span>Allow remote control on this computer</span>
            <input type="checkbox" role="switch" className="switch" checked={allowControl} disabled={disabled} onChange={event => setAllowControl(event.target.checked)} />
          </label>
          {allowControl && adding.canAllowChat && <span className="note">Remote control includes Chat replies.</span>}
          {allowControl && !reach.actOnThis && <span className="note">To use this access, turn on Other devices may act on this computer in Devices.</span>}
        </>
      )}
      <span className="control row">
        <button className="primary" disabled={disabled || !adding.device} onClick={() => confirm(adding.canShareAccess)}>
          {adding.stage === 'adding' ? 'Adding…' : adding.canShareAccess ? 'Add and share access' : 'Add'}
        </button>
        {adding.canShareAccess && reach.canManageDevices && (
          <button className="ghost" disabled={disabled || !adding.device} onClick={() => confirm()}>Add with view only</button>
        )}
        <button className="ghost" disabled={disabled} onClick={() => void run('cancel-add', () => api.reachCancelAdd())}>Cancel</button>
      </span>
    </div>
  )
}

function AddDevice({ reach, busy, run }: PartProps) {
  const [code, setCode] = useState('')
  const [open, setOpen] = useOneOpen()
  const adding = reach.adding
  if (adding?.stage === 'confirm' || adding?.stage === 'adding') {
    return <PairingApproval key={adding.device} reach={reach} busy={busy} run={run} />
  }
  const shown = !reach.cloudflareOnly && (open || adding?.stage === 'joining')
  const cancel = (): void => { setOpen(false); if (adding) void run('cancel-add', () => api.reachCancelAdd()) }
  if (reach.invite) return <PairingInvite key={reach.invite.code} invite={reach.invite} busy={!!busy} cancel={cancel} cloudflare={reach.cloudflareOnly} />
  const shareAfterPairing = reach.hostedBeta && adding?.stage === 'added' && adding.role === 'phone' && !sharesRecentSessions(reach)
  // The row stays where it is while its form is open under it, over the page.
  return (
    <>
      <Row label={false} name="Add a device" note={adding?.stage === 'added' ? `${adding.name} was added.${adding.message ? ` ${adding.message}` : ''}` : adding?.stage === 'failed' ? adding.message : reach.cloudflareOnly ? 'Create an invitation for your phone, computer, or server.' : 'Show a QR code for your phone or enter the code from another computer or server.'}>
        <div className="row">
          <button className="small" disabled={!!busy || !!shown || reach.connection !== 'on' || reach.link !== 'member'} onClick={() => void run('invite', () => api.reachInvite())}>{reach.cloudflareOnly ? 'Show invitation' : 'Show QR code'}</button>
          {!reach.cloudflareOnly && <button className="ghost small" aria-expanded={shown} disabled={!!busy || reach.connection !== 'on' || reach.link !== 'member'} onClick={() => { if (shown) cancel(); else { setCode(''); setOpen(true) } }}>Enter a code</button>}
        </div>
      </Row>
      {shareAfterPairing && (
        <Row label={false} className="reach-pairing-share" name="See this computer’s sessions on your phone"
          note={reach.sharedFolder ? (
            <>Share recent conversations in <span className="free-text">{reach.sharedFolder}</span> and its subfolders, including terminal conversations.</>
          ) : 'Choose a project folder to share recent conversations in it and its subfolders.'}>
          <ShareSessionsButton reach={reach} busy={busy} run={run} />
        </Row>
      )}
      {shown && (
        <FormOver label="Add a device" busy={!!busy} onClose={cancel} onSubmit={() => void run('add', async () => { await api.reachAdd(code); setOpen(false) })}>
          <span className="tasks-label">Add a device</span>
          <Field name="Its code" note={adding?.stage === 'joining' ? 'Checking the code with the other device…' : 'The other device shows it: eight letters and digits, like 7F3K-92QD.'}>
            <input aria-label="Code" maxLength={12} spellCheck={false} autoComplete="off" value={code} disabled={!!busy || adding?.stage === 'joining'} onChange={(event) => setCode(event.target.value.toUpperCase())} />
          </Field>
          <div className="row">
            <button className="primary" disabled={!!busy || code.replace(/[\s-]/g, '').length !== 8}>{busy === 'add' ? 'Checking…' : 'Next'}</button>
            <button type="button" className="ghost" disabled={!!busy} onClick={cancel}>Cancel</button>
          </div>
        </FormOver>
      )}
    </>
  )
}
