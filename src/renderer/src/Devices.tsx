import { Fragment, useEffect, useState, type ReactNode } from 'react'
import { deviceUpdateInstructions, type ReachDevice, type ReachState } from '@shared/reach'
import { desktopProduct } from '@shared/product'
import { Field, FormOver, openedInView, Row, Section, useOneOpen } from './Rows'
import { Choice } from './Choice'
import { keepAnswer, keptAnswer } from './kept'

// Settings → Devices: view and manage the devices connected through Togle Pro.

const api = window.togle
const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')

const ROLE_WORDS: Record<ReachDevice['role'], string> = {
  computer: 'Computer',
  server: 'Server',
  phone: 'Phone'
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
  if (!reach.account) return <Row label={false} name="Connect your devices" note="Sign in under Accounts to use remote access or pair this computer." />
  if (reach.waitingForRecovery) return <>
    <Row label={false} name="Reconnect this computer" note={reach.problem ?? 'Open Settings → Devices on the replacement computer to approve this device.'} />
    <JoinByInvitation reach={reach} busy={busy} run={run} />
  </>
  if (reach.needsInvitation) return <JoinByInvitation reach={reach} busy={busy} run={run} />
  const connecting = reach.link === 'connecting'
  return (
    <>
      <Row label={false} name="Enable remote access" note="Use this computer to manage a new group and share its agent sessions.">
        <button className="small" disabled={!!busy || connecting} onClick={() => void run('connect', () => api.reachConnect())}>{busy === 'connect' || connecting ? 'Enabling…' : 'Enable remote access'}</button>
      </Row>
      <JoinByInvitation reach={reach} busy={busy} run={run} />
      <Row label={false} name="Recover your devices" note="Use your saved recovery key to replace a lost managing computer.">
        <button className="ghost small" disabled={!!busy || connecting} onClick={() => setRecovering(true)}>Use recovery key</button>
      </Row>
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
  if (reach.joiningInvitation) return (
    <Row label={false} name="Join your devices" note="Approve this computer on the device that invited it.">
      <button className="ghost small" disabled={!!busy} onClick={() => void run('cancel-pair', () => api.reachCancelInvitation())}>Cancel</button>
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

/** What removing a device does, said before it is done: the device is cut off, and so is every device that was added from it. */
function removalWords(device: ReachDevice, devices: ReachDevice[]): string {
  const names = (device.alsoRemoves ?? []).map(id => devices.find(other => other.device === id)?.name).filter((name): name is string => !!name)
  const others = names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)} were added from it and are removed too. `
    : names.length ? `${names[0]} was added from it and is removed too. ` : ''
  return `Removing ${device.name} cuts it off from your other devices. ${others}A removed device needs a new invitation to come back, and joins as a new device: access it had or gave is not restored.`
}

function DeviceName({ device }: { device: ReachDevice }) {
  return (
    <span className="reach-device">
      <span className={`reach-dot ${device.online ? 'on' : ''}`} aria-hidden="true" />
      <span className="free-text">{device.name}</span>
    </span>
  )
}

/** Keep the selection by ID even if the host stops sharing its access list while this row is open. */
function PhoneAccess({ device, reach, busy, run, remove }: PartProps & { device: ReachDevice; remove: ReactNode }) {
  const [selected, setSelected] = useState<{ device: string; name: string; lastAllowed?: boolean }>()
  const [requested, setRequested] = useState<{ level: 'chat' | 'view'; expired?: true }>()
  const hosts = reach.canManageDevices ? reach.devices.filter(peer => !peer.me && peer.role !== 'phone' &&
    peer.phoneAccess?.some(entry => entry.device === device.device)) : []
  const host = selected && hosts.find(peer => peer.device === selected.device)
  const targetHost = selected ? host : reach.devices.find(item => item.me)
  const terminal = targetHost?.phoneAccess?.find(entry => entry.device === device.device)?.terminal
  const access = host?.phoneAccess?.find(entry => entry.device === device.device)?.access
  const unavailable = !!selected && (!host?.online || !access || reach.link !== 'member' || reach.connection !== 'on')
  const allowed = selected ? unavailable ? selected.lastAllowed : access === 'chat' || access === 'control' : device.remoteControl
  const chat = selected ? access === 'chat' : device.chatReplies
  const awaiting = !!requested && !unavailable && access !== requested.level
  const confirming = awaiting && !requested.expired
  useEffect(() => {
    if (selected && !unavailable && selected.lastAllowed !== allowed) setSelected({ ...selected, lastAllowed: allowed })
  }, [selected, unavailable, allowed])
  useEffect(() => {
    if (!awaiting) { setRequested(undefined); return }
    if (requested.expired) return
    // An action receipt can precede the host's updated device list. Never grant optimistically.
    const timer = setTimeout(() => setRequested({ ...requested, expired: true }), 8000)
    return () => clearTimeout(timer)
  }, [requested, awaiting])
  const targets = [{ value: '', label: 'This computer' }, ...hosts.map(peer => ({
    value: peer.device, note: ROLE_WORDS[peer.role],
    label: peer.name === 'This computer' || hosts.some(other => other !== peer && other.name === peer.name)
      ? `${peer.name} · ${peer.device.slice(-6)}` : peer.name
  }))]
  if (selected && !host) targets.push({ value: selected.device, label: selected.name })
  const hostName = targets.find(target => target.value === selected?.device)?.label
  const status = unavailable ? 'Host unavailable' : confirming ? 'Confirming access…'
    : awaiting ? 'Access unconfirmed. Check the host.'
    : !allowed ? 'View only' : chat === false ? 'Task controls only' : terminal ? 'Chat, Terminal and YOLO' : 'Chat and task controls'
  const note = device.updateRequired || (!selected && allowed === undefined) ? deviceNote(device) : `Phone${device.online ? '' : ' · offline'} · ${status}${encryptionNote(device)}`
  const control = (selected || allowed !== undefined) &&
    <ControlSwitch name={selected ? `${device.name} on ${hostName}` : device.name}
      checked={!!allowed} disabled={!!busy || unavailable || confirming} chat={!!selected || device.chatReplies !== undefined} phone
      onChange={on => void run(`control-${device.device}`, async () => {
        if (!selected) return api.reachControlAccess(device.device, on)
        await api.reachHostPhoneAccess(selected.device, device.device, on)
        setRequested({ level: on ? 'chat' : 'view' })
      })} />
  const terminalAction = targetHost && terminal !== undefined && (terminal || (chat && allowed)) &&
    <button type="button" className="link reach-phone-terminal" disabled={!!busy || unavailable || confirming}
      onClick={() => void run('phone-terminal-' + device.device,
        () => api.reachPhoneTerminal(targetHost.device, device.device, !terminal))}>
      {terminal ? 'Revoke Terminal and YOLO' : 'Allow Terminal and YOLO'}
    </button>
  if (targets.length === 1) return (
    <Row label={false} name={<DeviceName device={device} />} note={note}>{terminalAction}{control}{remove}</Row>
  )
  return (
    <div className="setting noted" role="group" aria-label={`Access for ${device.name}`}>
      <span className="name"><DeviceName device={device} /></span>
      <span className="note" aria-live="polite">{note}</span>
      <span className="control">{remove}</span>
      <div className="reach-phone-access">
        <div className="reach-host-choice">
          On
          <Choice label={`Host for ${device.name}`} title={hostName ?? 'This computer'} value={selected?.device ?? ''}
            options={targets} disabled={!!busy} onChange={id => {
              setRequested(undefined)
              if (!id) { setSelected(undefined); return }
              const target = targets.find(option => option.value === id)
              if (target) setSelected({ device: target.value, name: target.label })
            }} />
        </div>
        {terminalAction}
        {control}
      </div>
    </div>
  )
}

function Member({ reach, busy, run }: PartProps) {
  const manages = reach.canManageDevices === true
  const [optionsDevice, setOptionsDevice] = useState('')
  const [removingDevice, setRemovingDevice] = useState('')
  const connection = connectionWords(reach)
  return (
    <>
      {connection && <Row label={false} name="Connection" note={connection} />}
      {reach.canReconnectDevices && <ReconnectDevices key={reach.me?.device} busy={busy} run={run} />}
      {(manages || reach.canPairDevices) && <AddDevice reach={reach} busy={busy} run={run} />}
      {reach.devices.map(device => {
        const hasOptions = !device.me && device.role === 'computer' &&
          (device.notifications !== undefined || reach.terminalPeers !== undefined)
        const open = hasOptions && optionsDevice === device.device
        const canRemove = manages && !device.me
        const removing = canRemove && removingDevice === device.device
        const remove = canRemove && (
          <button className="quiet-action" aria-label={`Remove ${device.name}`} aria-expanded={removing} disabled={!!busy}
            onClick={() => {
              if (!open) setOptionsDevice('')
              setRemovingDevice(removing ? '' : device.device)
            }}>
            {busy === `remove-${device.device}` ? 'Removing…' : 'Remove'}
          </button>
        )
        return (
          <Fragment key={device.device}>
            {device.role === 'phone' ? (
              <PhoneAccess device={device} reach={reach} busy={busy} run={run} remove={remove} />
            ) : <Row label={false} name={<DeviceName device={device} />} note={device.me ? 'This computer' : deviceNote(device, reach.terminalPeers?.includes(device.device))}>
              {device.remoteControl !== undefined && (
                <ControlSwitch name={device.name} checked={device.remoteControl} disabled={!!busy} chat={device.chatReplies !== undefined}
                  onChange={on => void run(`control-${device.device}`, () => api.reachControlAccess(device.device, on))} />
              )}
              {device.role === 'server' && device.updateRequired &&
                <button type="button" className="quiet-action" onClick={() => api.openExternal(desktopProduct.serverLink)}>{desktopProduct.serverLabel}</button>}
              {device.role === 'server' && device.notifications !== undefined &&
                <DeviceNotifications device={device} busy={busy} run={run} inline />}
              {hasOptions ? (
                <button className="quiet-action" aria-label={`Options for ${device.name}`} aria-expanded={open}
                  onClick={() => {
                    setRemovingDevice('')
                    setOptionsDevice(open ? '' : device.device)
                  }}>Options</button>
              ) : remove}
            </Row>}
            {open && <DeviceOptions device={device} reach={reach} busy={busy} run={run} remove={remove} />}
            {manages && device.role === 'server' && <HostUpdate device={device} busy={busy} run={run} />}
            {removing && (
              <div ref={openedInView} className="setting-detail" role="group" aria-label={`Remove ${device.name}?`}>
                <p className="hint">{removalWords(device, reach.devices)}</p>
                <div className="row">
                  <button className="primary small" disabled={!!busy} onClick={() => { setRemovingDevice(''); void run(`remove-${device.device}`, () => api.reachRemove(device.device)) }}>Remove</button>
                  <button className="ghost small" onClick={() => setRemovingDevice('')}>Keep</button>
                </div>
              </div>
            )}
          </Fragment>
        )
      })}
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

// A terminal shows what Chat hides: paths, and any password or key a program prints.
const PHONE_WATCHES = ' A phone can then also watch agent terminals, and it sees everything they show.'

function ControlSwitch({ name, checked, disabled, chat = true, phone = false, onChange }: {
  name: string; checked: boolean; disabled: boolean; chat?: boolean; phone?: boolean; onChange: (on: boolean) => void
}) {
  return (
    <label className="reach-device-switch" title={chat ? `Allow Chat replies and task controls.${phone ? PHONE_WATCHES : ''}` : 'Allow task controls.'}>
      <span>Allow control</span>
      <input type="checkbox" role="switch" className="switch" aria-label={`Allow control for ${name}`}
        checked={checked} disabled={disabled} onChange={event => onChange(event.target.checked)} />
    </label>
  )
}

function DeviceNotifications({ device, busy, run, inline }: Pick<PartProps, 'busy' | 'run'> & { device: ReachDevice; inline?: true }) {
  const note = 'Show approval requests and questions from this device.'
  const control = <input type="checkbox" role="switch" className="switch" aria-label={`Notifications from ${device.name}`}
    checked={device.notifications === true} disabled={!!busy} onChange={event => {
      const on = event.target.checked
      void run(`notifications-${device.device}`, () => api.reachDeviceNotifications(device.device, on))
    }} />
  return inline
    ? <label className="reach-device-switch" title={note}><span>Allow notifications</span>{control}</label>
    : <Row name="Notifications" note={note}>{control}</Row>
}

function HostUpdate({ device, busy, run }: Pick<PartProps, 'busy' | 'run'> & { device: ReachDevice }) {
  const update = device.update
  const version = update?.available
  if (device.updateRequired || !update?.canUpdate || !version || update.phase === 'queued' || update.phase === 'installing') return null
  return (
    <div className="setting-detail" role="group" aria-label={`Update ${device.name}`}>
      <div className="row">
        <button className="small" disabled={!!busy || !device.online}
          onClick={() => void run(`update-${device.device}`, () => api.reachHostUpdate(device.device, version, 'now'))}>Update now</button>
        <button className="ghost small" disabled={!!busy || !device.online}
          onClick={() => void run(`update-${device.device}`, () => api.reachHostUpdate(device.device, version, 'when-idle'))}>Update when idle</button>
      </div>
    </div>
  )
}

function DeviceOptions({ device, reach, busy, run, remove }: PartProps & { device: ReachDevice; remove: ReactNode }) {
  const terminal = reach.terminalPeers
  const hasTerminal = terminal?.includes(device.device) === true
  return (
    <div ref={openedInView} className="setting-detail" role="group" aria-label={`Options for ${device.name}`}>
      {device.notifications !== undefined && <DeviceNotifications device={device} busy={busy} run={run} />}
      <div className="row">
        {terminal && (
          <button className="quiet-action" disabled={!!busy || (!hasTerminal && !device.remoteControl)}
            title={device.remoteControl ? 'Lets this desktop use agent terminals in the work folder.' : 'Turn on Allow control for this desktop first.'}
            onClick={() => void run(`terminal-${device.device}`, () => api.reachTerminalAccess(device.device, !hasTerminal))}>
            {hasTerminal ? 'Revoke Terminal access' : 'Allow remote Terminal'}
          </button>
        )}
        {remove}
      </div>
    </div>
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
    : devices.length ? 'Select the devices you recognize. Configure control and Terminal access after they reconnect.'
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

const encryptionNote = (device: ReachDevice): string => device.olderEncryption ? ' · Update Togle on it for stronger encryption' : ''

function deviceNote(device: ReachDevice, terminal = false): string {
  if (device.updateRequired) return `Update required. ${deviceUpdateInstructions(device.role, desktopProduct)}`
  const access = device.remoteControl === false ? ' · View only'
    : terminal ? (device.chatReplies === false ? ' · Chat replies off · Terminal allowed' : ' · Terminal allowed')
    : device.remoteControl && device.chatReplies === false ? ' · Task controls only' : ''
  const kind = ROLE_WORDS[device.role] + (device.online ? '' : ' · offline') + access + encryptionNote(device)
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

function PairingInvite({ invite, busy, cancel }: { invite: NonNullable<ReachState['invite']>; busy: boolean; cancel: () => void }) {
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
    <div className="setting stacked reach-code" role="group" aria-label="Device pairing invitation">
      <span className="name">Pair a device</span>
      {invite.joined ? <span className="note">Checking the device…</span> : (
        <>
          <span className="note">In Togle on your phone, sign in and choose Scan QR code.</span>
          {image?.code === invite.code && <img src={image.url} alt="One-time Togle pairing QR code" width={200} height={200} />}
          {failed && <span className="note" role="status">The QR code could not open. You can copy the invitation instead.</span>}
          <span className="note">You can also copy the invitation and paste it into Togle on the other device.</span>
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

function connectionWords(reach: ReachState): string | undefined {
  if (reach.link === 'member') {
    if (reach.connection === 'needs-pro') return 'Connect your devices with Togle Pro.'
    if (reach.connection === 'off') return 'The device connection is off for your Togle account.'
    return
  }
  if (reach.link === 'refused') return 'This computer couldn’t connect to your devices.'
  return 'Not connected right now. Togle keeps working on this computer, and shows the others as offline.'
}

/** Add a device: read what joins and as what, then say yes. */
function PairingApproval({ reach, busy, run }: PartProps) {
  const adding = reach.adding!
  const [allowControl, setAllowControl] = useState(false)
  const canChooseControl = adding.canShareAccess && reach.canManageDevices
  const disabled = !!busy || adding.stage === 'adding'
  const confirm = () => void run('confirm', () => api.reachConfirmAdd(adding.device!, canChooseControl ? allowControl : adding.canShareAccess === true))
  return (
    <div className="setting stacked" role="group" aria-label="Add this device?">
      <span className="name">Add {adding.name}?</span>
      <span className="note">{ROLE_WORDS[adding.role ?? 'computer']}</span>
      {canChooseControl ? (
        <>
          <span className="note">
            This device can view shared sessions{adding.role === 'phone' ? ' and usage' : ''}. Allow control to enable Chat replies and task controls.
            {adding.role === 'phone' ? PHONE_WATCHES : ''}
          </span>
          <ControlSwitch name={adding.name ?? 'this device'} checked={allowControl} disabled={disabled} phone={adding.role === 'phone'}
            onChange={setAllowControl} />
        </>
      ) : adding.canShareAccess ? <span className="note">It will share this computer’s access to your devices.</span>
        : adding.alreadyPaired && <span className="note">It keeps its current access.</span>}
      <span className="control row">
        <button className="primary" disabled={disabled || !adding.device} onClick={confirm}>
          {adding.stage === 'adding' ? 'Adding…' : 'Add device'}
        </button>
        <button className="ghost" disabled={disabled} onClick={() => void run('cancel-add', () => api.reachCancelAdd())}>Cancel</button>
      </span>
    </div>
  )
}

function AddDevice({ reach, busy, run }: PartProps) {
  const adding = reach.adding
  if (adding?.stage === 'confirm' || adding?.stage === 'adding') {
    return <PairingApproval key={adding.device} reach={reach} busy={busy} run={run} />
  }
  const cancel = (): void => { if (adding) void run('cancel-add', () => api.reachCancelAdd()) }
  if (reach.invite) return <PairingInvite key={reach.invite.code} invite={reach.invite} busy={!!busy} cancel={cancel} />
  return (
    <>
      <Row label={false} name="Add a device" note={adding?.stage === 'added' ? `${adding.name} was added.${adding.message ? ` ${adding.message}` : ''}` : adding?.stage === 'failed' ? adding.message : 'Create an invitation for your phone, computer, or server.'}>
        <div className="row">
          <button className="small" disabled={!!busy || reach.connection !== 'on' || reach.link !== 'member'} onClick={() => void run('invite', () => api.reachInvite())}>Show invitation</button>
        </div>
      </Row>
    </>
  )
}
