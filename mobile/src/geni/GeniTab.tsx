import { useTurnScroll } from '../StickyTurn';
import React, { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  ActivityIndicator, Animated, AppState, BackHandler, Keyboard, Pressable, ScrollView, StyleSheet, Text, View,
} from 'react-native';
import { deviceStore } from '../account';
import type { Device, PhoneClient, Task } from '../device-client';
import { Icon } from '../icons';
import { Button, useGutter, useKeyboardSpace, useTheme } from '../ui';
import { GENI_LOCAL, type GeniSession } from '../../../src/shared/geni';
import { chatNotices, type ChatNotice } from '../../../src/shared/geni-notices';
import { assistantName, assistantStatus } from '../../../src/shared/geni-presence';
import { GeniClient, displayState, otherNotices, type GeniPage } from '../../../src/shared/geni-client';
import { Card, GeniContext, GeniMark, Item, g, type PhoneActions, type Status } from './Common';
import { AgentPage } from './AgentPages';
import { CallPage } from './Calls';
import { MeetingPage } from './Meetings';
import { MeetingAgenda } from '../MeetingAgenda';
import { Preferences } from './Preferences';
import { Chat, Composer } from './Chat';
import { greeting } from '../../../src/shared/work';
import { useWork } from '../Work';

type Props = Omit<PhoneActions, 'open'> & {
  userId: string;
  active: boolean;
  workTab?: string;
  onLink?(value?: DesktopLink): void;
  connection?: React.ReactNode;
  pairing?: boolean;
  openAccount?(): void;
  openSettings?(): void;
  phone?: PhoneClient;
  devices: Device[];
  onStatus(status: Status, count: number): void;
  selectedName: string;
  onName(name: string): void;
  openSession(device: Device, task: Task): void;
};

function PhoneSettings({openSettings, openAccount}: Pick<Props, 'openSettings' | 'openAccount'>) {
  if (!openSettings && !openAccount) return null;
  return <Card>
    {openSettings && <Item icon="wrench" title="Togle settings" onPress={openSettings} />}
    {openAccount && <Item icon="lock" title="Togle account" divider={!!openSettings} onPress={openAccount} />}
  </Card>;
}

const preference = 'geni-desktop-v1';

function usable(device: Device) {
  return device.role === 'computer' && device.online && !device.updateRequired && !!device.geni?.allowed;
}

/** Remember one choice per signed-in user. The preference is a device ID,
 * never chat history. Losing a grant unmounts the entire conversation. */
export function GeniTab(props: Props) {
  const { userId, active, phone, devices, agents, onStatus, selectedName } = props;
  const { s, colors } = useTheme();
  const gutter = Math.max(18, useGutter());
  const keyboard = useKeyboardSpace();
  const {connection, pairing} = props;
  const computers = devices.filter(d => d.role === 'computer');
  const available = computers.filter(usable);
  const store = useMemo(() => deviceStore(userId), [userId]);
  const [selected, select] = useState<string>();
  const [chooser, showChooser] = useState(false);
  const [entered, enter] = useState(false);
  const [warning, warn] = useState('');
  const [checking, check] = useState<{revisions: string; expired?: boolean}>();
  const only = available.length === 1 ? available[0].device : undefined;
  const online = computers.filter(d => d.online && !d.updateRequired);
  const denied = online.filter(d => d.geni && !d.geni.allowed);
  const needChat = denied.some(d => !d.canAct || (d.phoneAccessViaManager && d.phoneAccessViaManager !== 'chat'));
  const revisions = JSON.stringify(online.filter(d => !usable(d)).map(d => [d.device, d.geni?.revision]));
  const waiting = !!checking && checking.revisions === revisions && !checking.expired;
  useEffect(() => {
    if (!checking) return;
    if (!active || checking.revisions !== revisions) { check(undefined); return; }
    if (checking.expired) return;
    const timer = setTimeout(() => check({revisions, expired: true}), 8000);
    return () => clearTimeout(timer);
  }, [active, checking, revisions]);

  useEffect(() => {
    if (active || props.workTab) enter(true);
  }, [active, props.workTab]);
  useEffect(() => {
    if (!phone?.queryGeni && !entered) return;
    if (selected !== undefined) return;
    let mounted = true;
    store.read<unknown>(preference).then(value => {
      if (mounted) select(typeof value === 'string' ? value : '');
    }, () => { if (mounted) select(''); });
    return () => { mounted = false; };
  }, [phone?.queryGeni, entered, store, selected]);

  // First use on an unambiguous desktop. Once chosen, never silently transfer
  // a private request or draft to a different manager, even after disconnect.
  useEffect(() => {
    if ((active || props.workTab) && selected === '' && only && phone?.queryGeni && !chooser) {
      select(only);
      store.write(preference, only).catch(() => warn('Couldn’t save your desktop preference.'));
    }
  }, [active, props.workTab, chooser, only, phone, selected, store]);

  const host = phone?.queryGeni && available.find(device => device.device === selected);
  const picking = !host || chooser;
  const subtitle = !phone || !computers.length ? 'No desktop connected' : host ? host.name :
    available.length ? 'Choose a desktop' : denied.length ? 'Desktop connected · Access needed' :
    online.length ? 'Checking desktop access' : computers.some(d => d.updateRequired) ? 'Update required' : 'Desktop offline';
  useEffect(() => {
    const idle = phone?.queryGeni && selected === '' && only ? available.find(item => item.device === only) : host;
    const badge = idle?.geni?.badge;
    if (badge || !idle) onStatus(badge?.status ?? 'offline', badge?.count ?? 0);
  }, [host, selected, only, available, onStatus, phone?.queryGeni]);
  useEffect(() => {
    if (!active || !picking || pairing) return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      if (host) showChooser(false);
      else agents();
      return true;
    });
    return () => back.remove();
  }, [active, picking, host, agents, pairing]);

  const choose = (device: string) => {
    Keyboard.dismiss();
    select(device);
    showChooser(false);
    warn('');
    store.write(preference, device).catch(() => warn('Couldn’t save your desktop preference.'));
  };

  // Tasks needs the selected desktop client. The picker and its offline
  // animation belong only to the visible chat, even while the phone pairs.
  if (!active && (!host || !entered && !props.workTab)) return null;
  if (selected === undefined) return <ActivityIndicator style={s.grow} />;
  return (
    <View style={[s.fill, {backgroundColor: colors.surface}]}>
      {!!warning && <Text style={s.error}>{warning}</Text>}
      {host && phone && (
        <View style={chooser ? styles.hidden : s.grow}>
          <Connected key={host.device} {...props} active={active && !chooser} host={host} phone={phone}
            selectHost={choose} choose={() => { Keyboard.dismiss(); showChooser(true); }} />
        </View>
      )}
      {active && picking && (
        <View ref={keyboard.ref} onLayout={keyboard.onLayout} style={[s.grow, styles.column, {paddingBottom: keyboard.space}]}>
          <View style={[styles.head, {paddingHorizontal: gutter}]}>
            <View style={styles.title}>
              <View style={g.leading}>
                <Text accessibilityRole="header" style={[s.h2, styles.headline]} numberOfLines={1}>Ask {selectedName}</Text>
                <View style={styles.name}>
                  <View style={[styles.dot, {backgroundColor: phone && online.length ? colors.good : colors.muted}]} />
                  <Text style={[s.small, styles.short]} numberOfLines={1}>{subtitle}</Text>
                </View>
              </View>
            </View>
          </View>
          <ScrollView keyboardShouldPersistTaps="handled"
            contentContainerStyle={[styles.page, {paddingHorizontal: gutter}]}>
              {host && <Button title={'Back to ' + selectedName} link onPress={() => showChooser(false)} />}
              {phone && computers.length ? <>
                <Text style={s.h2}>{!available.length && denied.length ? 'Allow Ask Geni on your desktop' : 'Choose a desktop'}</Text>
                <Text style={s.secondary}>{host
                  ? 'Switching desktops clears unsent drafts. Your task list stays the same.'
                  : 'Geni runs on one desktop at a time. Choose where to manage agents and prepare meetings.'}</Text>
                <Card>
                  {computers.map((device, index) => {
                    const canUse = usable(device) && !!phone.queryGeni;
                    const detail = !phone.queryGeni || device.updateRequired ? 'Update Togle' : !device.online ? 'Offline' :
                      canUse ? device.geni?.badge?.status === 'paused' ? 'Paused' : 'Available' :
                      device.geni ? 'Phone access is off' : 'Waiting for Geni or a desktop update';
                    return <Item key={device.device} icon="laptop" title={device.name} selected={selected === device.device}
                      disabled={!canUse} divider={index > 0} detail={detail} onPress={() => choose(device.device)} />;
                  })}
                </Card>
                {available.length !== computers.length && <>
                  {denied.length > 0 && <>
                    <Text style={s.secondary}>On {denied.length === 1 ? denied[0].name : 'the desktop you want to use'}, open Settings → Devices. Find this phone and select This computer if a host menu appears.</Text>
                    <Text style={s.secondary}>{needChat ? 'Turn on Allow control for Chat first. ' : ''}Choose Review Geni access, then Allow access for your workspace. This permission is separate from Chat and Terminal.</Text>
                  </>}
                  {checking?.expired && <Text accessibilityRole="alert" style={s.secondary}>No new access status yet. Check that Togle is open on your desktop.</Text>}
                  <Button title={waiting ? 'Checking access…' : 'Check again'} disabled={waiting} onPress={() => {
                    if (online.some(d => !usable(d))) check({revisions});
                    phone.refreshSessions?.();
                    online.filter(d => !usable(d)).forEach(d => phone.refreshGeni?.(d.device));
                  }} />
                </>}
              </> : <>
                {!pairing && <View style={[styles.setup, {backgroundColor: colors.bg}]}>
                  <GeniMark status="offline" />
                  <Text style={s.title}>Geni runs on your desktop</Text>
                  <Text style={s.secondary}>Connect to follow your agents and prepare meetings here. Your desktop supplies the AI.</Text>
                </View>}
                {connection}
                {phone && !computers.length && <Button title="Open Agents" link onPress={agents} />}
              </>}
              {!pairing && !host && <PhoneSettings {...props} />}
          </ScrollView>
        </View>
      )}
    </View>
  );
}

function Connected({ phone, devices, host, active, workTab, onLink, onStatus, onName, openSession, agents, todo, addTodo, choose, selectHost, openSettings }:
  Props & {host: Device; phone: PhoneClient; choose(): void; selectHost(device:string):void}) {
  const { colors, s } = useTheme();
  const gutter = Math.max(18, useGutter());
  const keyboard = useKeyboardSpace();
  const device = host.device;
  const readingChat = useRef(active);
  React.useLayoutEffect(() => { readingChat.current = active; }, [active]);
  const client = useMemo(() => new GeniClient(query => phone.queryGeni!(device, query), () => readingChat.current), [phone, device]);
  const work = useWork();
  const state = useSyncExternalStore(client.subscribe, client.get);
  const { view, error, notice, mode, event } = state;
  const status = state.offline ? 'offline' : displayState(view);
  const revision = host.geni?.revision;
  const [seeking, seek] = useState<{row: GeniSession; source: string; page: GeniPage}>();
  const scroll = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const {pin, scrollProps} = useTurnScroll([device, mode, event].join('/'));
  const currentSurface = useRef<{client: GeniClient; tab: string} | undefined>(undefined);
  const page = client.page;
  const home = page.page === 'home';
  const current = view?.spaces?.find(item => item.current);
  const elsewhere = otherNotices(view);
  const showBack = !home || (mode === 'meeting' && !!event);
  const canChat = status === 'online';
  const notices = canChat && home && mode === 'agents' && view ? chatNotices(view) : [];
  const review = (row: ChatNotice) => {
    if (row.kind === 'session') open(row.session);
    else if (row.kind === 'insight') client.insight(row.item);
    else client.push({page: row.kind});
  };
  const alternate = devices.find(d => d.device !== device && usable(d) && d.geni?.badge?.status === 'online');
  const name = assistantName(view);
  const now = view && !state.offline ? assistantStatus(view) : undefined;
  useEffect(() => {
    onName(name);
    return () => onName('Geni');
  }, [onName, name]);
  const [pausing, pause] = useState(false);
  useEffect(() => {
    if (!active || !notices.length || !view?.notices?.count) return;
    const read = () => { if (AppState.currentState === 'active') void client.readNotices(); };
    read();
    const subscription = AppState.addEventListener('change', read);
    return () => subscription.remove();
  }, [active, notices.length, client, view?.notices?.version, view?.notices?.count]);
  useEffect(() => {
    if (!host.geni?.badge && view) onStatus(status, 0);
  }, [onStatus, host.geni?.badge, status, view]);
  useEffect(() => {
    if (!active) return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      if (showBack) client.back();
      else agents();
      return true;
    });
    return () => back.remove();
  }, [active, client, showBack, agents]);

  useEffect(() => {
    const tab = active ? 'chat' : workTab;
    if (!tab) { currentSurface.current = undefined; return; }
    // Refresh on entry, even when switching between two tabs that both
    // show data from the same desktop. Only Ask Geni needs general history.
    if (currentSurface.current?.client !== client || currentSurface.current.tab !== tab) {
      currentSurface.current = {client, tab};
      client.refresh();
      return;
    }
    // Several device notes can describe one turn. Only fetch a full snapshot
    // for the foreground tab and coalesce rapid changes.
    const timer = setTimeout(() => { client.refresh(); }, 240);
    return () => clearTimeout(timer);
  }, [active, workTab, client, revision]);
  useEffect(() => active ? client.watchProgress() : undefined, [client, active]);
  useEffect(() => client.attach(), [client]);
  useEffect(() => {
    scroll.current?.scrollTo({y: 0, animated: false});
  }, [page, mode, event]);
  const last = state.messages[state.messages.length - 1]?.id;
  const sentHere = useRef(false);
  useEffect(() => {
    if (state.pending) sentHere.current = true;
    if (!active || !home || (!sentHere.current && !(view?.paused && last))) return;
    const timer = setTimeout(() => {
      scroll.current?.scrollToEnd({animated: false});
      if (!state.pending) sentHere.current = false;
    }, 60);
    return () => clearTimeout(timer);
  }, [active, home, last, state.pending, view?.paused]);

  const liveOpen = useRef(open);
  liveOpen.current = open;
  useEffect(() => {
    onLink?.({client, device, open: row => liveOpen.current(row)});
    return () => onLink?.();
  }, [client, device, onLink]);
  function open(row: GeniSession) {
    const source = devices.find(d => d.device === (row.device === GENI_LOCAL ? device : row.device));
    const task = source?.tasks.find(item => item.key === row.key);
    if (source && task) { seek(undefined); openSession(source, task); return; }
    if (!source?.online || !source.moreSessions || !phone.loadMoreSessions) {
      client.error('This session isn’t shared with this phone. Open it on ' + row.host + '.');
      return;
    }
    seek({row, source: source.device, page});
    client.tell('Looking for this session…');
  }
  useEffect(() => {
    if (!active) return;
    return client.connectNavigation((place, id) => {
      if (place === 'preferences') openSettings?.();
      if (place === 'agents') agents();
      if (place === 'todo') work ? work.follow({page:'tasks',workId:id}) : todo();
      if (place === 'inbox') work?.follow({page:'inbox',member:id});
      if (place === 'meetings') {
        if (work) work.follow({page:'meeting',event:id});
        else { client.mode('meeting'); client.push({page:'meeting-list'}); }
      }
      if (place === 'accounts') client.push({page:'workers'});
      if (place === 'session') {
        const row = view?.sessions.find(item => item.id === id);
        if (row) open(row);
      }
    });
  });
  const origin = seeking && devices.find(d => d.device === seeking.source);
  const requested = useRef<{search: typeof seeking; count: number} | undefined>(undefined);
  useEffect(() => {
    if (!seeking) { requested.current = undefined; return; }
    if ((!active && !workTab && home) || page !== seeking.page || !view?.enabled || view.paused) {
      seek(undefined);
      return;
    }
    const task = origin?.tasks.find(item => item.key === seeking.row.key);
    if (origin && task) {
      seek(undefined);
      client.tell();
      openSession(origin, task);
      return;
    }
    if (!origin?.online || !origin.moreSessions || !phone.loadMoreSessions) {
      seek(undefined);
      client.error('This session isn’t shared with this phone. Open it on ' + seeking.row.host + '.');
      return;
    }
    // Reach publishes a new device list after each successful page. Do not
    // ask again for a page until the previous one added more sessions.
    if (requested.current?.search === seeking && requested.current.count >= origin.tasks.length) return;
    const request = requested.current = {search: seeking, count: origin.tasks.length};
    phone.loadMoreSessions(origin.device).catch(reason => {
      if (requested.current === request) { seek(undefined); client.error(reason); }
    });
  }, [active, workTab, home, client, openSession, origin, page, phone, seeking, view?.enabled, view?.paused]);
  useEffect(() => {
    if (!seeking) return;
    const timer = setTimeout(() => {
      seek(undefined);
      client.error('Couldn’t find this session yet. Try again or open it on ' + seeking.row.host + '.');
    }, 25000);
    return () => clearTimeout(timer);
  }, [seeking, client]);
  const togglePause = async () => {
    if (!view || pausing) return;
    pause(true);
    try { await client.change({ op: 'pause', paused: !view.paused }, undefined, true); }
    finally { pause(false); }
  };

  return (
    <View style={[s.fill, styles.column, {paddingBottom: keyboard.space, backgroundColor: colors.surface}]} ref={keyboard.ref} onLayout={keyboard.onLayout}>
      <View style={[styles.head, {paddingHorizontal: gutter, borderColor: colors.line, backgroundColor: colors.surface}]}>
        <View style={styles.title}>
          <View style={g.leading}>
            {current && (view?.spaces?.length ?? 0) > 1 ?
              <Pressable accessibilityRole="button" accessibilityLabel={'Choose workspace, ' + current.name}
                accessibilityHint={elsewhere ? elsewhere + ' to review in other workspaces' : undefined}
                onPress={() => client.push({page:'spaces'})} style={styles.name}>
                <Text style={[s.h2, styles.headline, styles.short]} numberOfLines={1}>Ask {name} · {current.name}</Text>
                {!!elsewhere && <Text style={[s.small,{color:colors.wait}]}>{elsewhere > 9 ? '9+' : elsewhere}</Text>}
                <Icon name="down" color={colors.muted} size={12} />
              </Pressable> :
              <Text style={[s.h2, styles.headline]} accessibilityRole="header" numberOfLines={1}>Ask {name}{current ? ' · ' + current.name : ''}</Text>}
            <View style={styles.context}>
                <Pressable style={styles.name} accessibilityRole="button" accessibilityLabel={'Choose desktop, ' + host.name} onPress={choose}>
                  <View style={[styles.dot, {backgroundColor: status === 'online' ? colors.good : colors.muted}]} />
                  <Text style={[s.small, styles.short]} numberOfLines={1}>{host.name}</Text>
                  <Icon name="down" color={colors.muted} size={12} />
                </Pressable>
                {now && <Text style={[s.small, styles.model]} numberOfLines={1}>{now.model || now.connection}</Text>}
            </View>
          </View>
          {view?.paused && <Button title={'Resume '+name} disabled={pausing} onPress={togglePause} />}
          {mode === 'meeting' && <Button title="General chat" link onPress={() => client.mode('agents')} />}
        </View>
      </View>
      {!!(error || notice) && (
        <Pressable onPress={() => client.tell()} accessibilityRole="button" accessibilityHint="Dismiss">
          <Text accessibilityLiveRegion="polite" style={[s.secondary, styles.flash, {
            paddingHorizontal: gutter, color: error ? colors.danger : colors.good, backgroundColor: error ? colors.dangerSoft : colors.green,
          }]}>{error || notice}</Text>
        </Pressable>
      )}
      {state.offline ? <View style={[g.stack,{paddingHorizontal:gutter}]}>
        <Text style={s.secondary}>Can’t reach {host.name}. I’ll keep your draft here.</Text>
        <Button title="Try again" onPress={() => { client.refresh(); }}/>
        <Button title="Choose desktop" link onPress={choose}/>
      </View> :
        !view ? <ActivityIndicator style={s.grow} /> : (
          <GeniContext.Provider value={{client, state, view, open, agents, todo, addTodo}}>
            <Animated.ScrollView ref={scroll} style={s.grow} keyboardShouldPersistTaps="handled"
              {...scrollProps}
              contentContainerStyle={[styles.page, home && status === 'online' && styles.home, { paddingHorizontal: gutter }]}>
              {status === 'paused' ? (
                  <>
                    {mode === 'agents' && view.goal && <Text style={s.secondary}>Goal on hold · {view.goal.title}</Text>}
                    <View style={g.row}><Text style={[s.title, s.grow]}>Chat history</Text><Text style={s.meta}>Read only</Text></View>
                    {mode === 'agents' && <Button link title="Meeting history" onPress={() => client.mode('meeting')} />}
                    {mode === 'meeting' && (event
                      ? <Text style={s.title}>{view.events.find(e => e.id === event)?.title}</Text>
                      : view.events.filter(e => e.hasChat).map(e => <Item key={e.id} icon="calendar" title={e.title} onPress={() => client.meeting(e.id)} />))}
                    {!state.messages.length && <Text style={s.secondary}>No saved messages in this conversation.</Text>}
                    <Text style={s.meta}>{name} is paused</Text>
                    <Chat pin={pin} />
                  </>
                ) : status === 'offline' ? (
                  <View style={g.stack}>
                    <Text style={s.title}>{name}</Text>
                    <Text style={s.text}>{!view.enabled ? 'Turn on '+name+' on '+host.name+' to continue.' :
                      view.connection.expired ? 'Sign in again on '+host.name+' in Settings → Accounts. I’ll be ready here when you’re connected.' :
                      'Open Ask '+name+' on '+host.name+' and choose Set up AI. Connect ChatGPT or add an API key there.'}</Text>
                    {alternate ? <Button title={'Use '+alternate.name} primary onPress={() => selectHost(alternate.device)}/> :
                      <Button title="Choose desktop" link onPress={choose}/>}
                  </View>
                ) : (
                  <>
                    {!state.messages.length && !state.pending && <Text style={s.secondary}>{mode === 'meeting' ? 'What would you like to know about this meeting?' : greeting(view,true)}</Text>}
                    <Chat pin={pin} />
                  </>
                )}
            </Animated.ScrollView>
            {notices.length > 0 && <ScrollView style={[styles.notices, {marginHorizontal: gutter, borderColor: colors.line}]}
              keyboardShouldPersistTaps="handled" accessibilityLabel="Needs your attention">
              {notices.map(row => <Pressable key={row.id} accessibilityRole="button"
                accessibilityLabel={[row.action, row.title, row.detail].join(', ')}
                onPress={() => review(row)} style={styles.notice}>
                <View style={[styles.dot, {backgroundColor: colors.wait}]} />
                <View style={s.grow}>
                  <Text style={s.text} numberOfLines={2}>{row.title}</Text>
                  <Text style={s.small} numberOfLines={1}>{row.detail}</Text>
                </View>
                <Text style={[s.secondary, {color: colors.accent}]}>{row.action}</Text>
              </Pressable>)}
            </ScrollView>}
            {canChat && <Composer />}
          </GeniContext.Provider>
        )}
    </View>
  );
}

export type DesktopLink = {client: GeniClient; device: string; open(row: GeniSession): void};

/** Tasks, Agents and Meetings share the chat's selected
 * desktop, current revision and request guards. */
export function PhoneWork({link, agenda, agents, todo, addTodo, openAccount, openSettings}: {
  link: DesktopLink; agenda?: boolean;
} & Omit<PhoneActions,'open'> & Pick<Props,'openAccount'|'openSettings'>) {
  const {client,open} = link;
  const state = useSyncExternalStore(client.subscribe, client.get);
  const {view} = state;
  const {s} = useTheme();
  const page = client.page;
  useEffect(() => {
    if (agenda) return;
    const handle = BackHandler.addEventListener('hardwareBackPress', () => {client.back();return true;});
    return () => handle.remove();
  }, [client, agenda]);
  if (!view || state.offline) return null;
  return <GeniContext.Provider value={{client,state,view,open,agents,todo,addTodo}}>
    {agenda ? <MeetingAgenda key={view.context}/> : <View style={g.stack}>
        <Button link title="Back" onPress={client.back}/>
        <React.Fragment key={page.page + '/' + state.stack.length}>
          <AgentPage page={page} />
          <CallPage page={page} />
          <MeetingPage page={page} />
          <Preferences page={page} />
          {page.page === 'settings' && <PhoneSettings openAccount={openAccount} openSettings={openSettings} />}
        </React.Fragment>
      {!!(state.error || state.notice) && <Text style={state.error ? s.error : s.secondary}>{state.error || state.notice}</Text>}
    </View>}
  </GeniContext.Provider>;
}

const styles = StyleSheet.create({
  column: { width: '100%', maxWidth: 700, alignSelf: 'center' },
  hidden: { display: 'none' },
  page: { paddingTop: 12, paddingBottom: 16, gap: 11 },
  home: { paddingTop: 1 },
  setup: { alignItems: 'flex-start', gap: 10, padding: 18, borderRadius: 12 },
  headline: { fontSize: 24, lineHeight: 29 },
  context: { flexDirection: 'row', flexWrap: 'wrap', flexShrink: 1, alignItems: 'center', columnGap: 7, rowGap: 1 },
  model: { maxWidth: '100%' },
  head: { gap: 14, paddingTop: 14, paddingBottom: 6 },
  dot: { height: 7, width: 7, borderRadius: 4, marginRight: 2 },
  now: { flexDirection: 'row', alignItems: 'center', gap: 7, minHeight: 46, marginTop: -4, paddingBottom: 9, borderBottomWidth: StyleSheet.hairlineWidth },
  back: { flexDirection: 'row', alignItems: 'center', gap: 6, minHeight: 40, alignSelf: 'flex-start' },
  pause: { minHeight: 40, minWidth: 44, borderRadius: 10, justifyContent: 'center', flexDirection: 'row', alignItems: 'center', gap: 5, paddingHorizontal: 8 },
  title: { flexDirection: 'row', gap: 5, alignItems: 'center' },
  name: { flexDirection: 'row', maxWidth: '100%', gap: 4, alignItems: 'center' },
  short: { flexShrink: 1 },
  notices: {flexGrow: 0, maxHeight: '28%', borderTopWidth: StyleSheet.hairlineWidth},
  notice: {flexDirection: 'row', alignItems: 'center', gap: 8, paddingVertical: 8, minHeight: 48},
  flash: { paddingVertical: 9 },
});
