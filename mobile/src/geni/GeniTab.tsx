import React, { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  ActivityIndicator, BackHandler, Keyboard, Pressable, ScrollView, StyleSheet, Text, View,
} from 'react-native';
import { deviceStore } from '../account';
import type { Device, PhoneClient, Task } from '../device-client';
import { Icon } from '../icons';
import { Button, useGutter, useKeyboardSpace, usePageTitle, useTheme } from '../ui';
import { GENI_LOCAL, type GeniSession } from '../../../src/shared/geni';
import { GeniClient, displayState, otherNotices, type GeniPage } from '../../../src/shared/geni-client';
import { Card, GeniContext, GeniMark, Glyph, Item, SwitchBar, g, type PhoneActions, type Status } from './Common';
import { AgentHome, AgentPage } from './AgentPages';
import { CallPage } from './Calls';
import { MeetingHome, MeetingPage } from './Meetings';
import { Preferences } from './Preferences';
import { Chat, Composer } from './Chat';

type Props = Omit<PhoneActions, 'open'> & {
  userId: string;
  active: boolean;
  phone?: PhoneClient;
  devices: Device[];
  onStatus(status: Status, count: number): void;
  openSession(device: Device, task: Task): void;
};

const preference = 'geni-desktop-v1';

function usable(device: Device) {
  return device.role === 'computer' && device.online && !device.updateRequired && !!device.geni?.allowed;
}

/** Remember one choice per signed-in user. The preference is a device ID,
 * never chat history. Losing a grant unmounts the entire conversation. */
export function GeniTab(props: Props) {
  const { userId, active, phone, devices, agents, onStatus } = props;
  const { s } = useTheme();
  const gutter = useGutter();
  const title = usePageTitle();
  const computers = devices.filter(d => d.role === 'computer');
  const available = computers.filter(usable);
  const store = useMemo(() => deviceStore(userId), [userId]);
  const [selected, select] = useState<string>();
  const [chooser, showChooser] = useState(false);
  const [entered, enter] = useState(false);
  const [warning, warn] = useState('');
  const only = available.length === 1 ? available[0].device : undefined;

  useEffect(() => {
    if (active) enter(true);
  }, [active]);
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
    if (active && selected === '' && only && phone?.queryGeni && !chooser) {
      select(only);
      store.write(preference, only).catch(() => warn('Couldn’t save your desktop preference.'));
    }
  }, [active, chooser, only, phone, selected, store]);

  const host = phone?.queryGeni && available.find(device => device.device === selected);
  const picking = !host || chooser;
  useEffect(() => {
    const idle = selected === '' && only ? available.find(item => item.device === only) : host;
    const badge = idle?.geni?.badge;
    if (badge || !idle) onStatus(badge?.status ?? 'offline', badge?.count ?? 0);
  }, [host, selected, only, available, onStatus]);
  useEffect(() => {
    if (!active || !picking) return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      if (host) showChooser(false);
      else agents();
      return true;
    });
    return () => back.remove();
  }, [active, picking, host, agents]);

  const choose = (device: string) => {
    Keyboard.dismiss();
    select(device);
    showChooser(false);
    warn('');
    store.write(preference, device).catch(() => warn('Couldn’t save your desktop preference.'));
  };

  if (!entered && !active) return null;
  if (selected === undefined) return <ActivityIndicator style={s.grow} />;
  return (
    <View style={s.fill}>
      {!!warning && <Text style={s.error}>{warning}</Text>}
      {host && phone && (
        <View style={chooser ? styles.hidden : s.grow}>
          <Connected key={host.device} {...props} active={active && !chooser} host={host} phone={phone}
            choose={() => { Keyboard.dismiss(); showChooser(true); }} />
        </View>
      )}
      {picking && (
        <ScrollView contentContainerStyle={[s.page, styles.column, {paddingHorizontal: gutter}]}>
          <View style={g.row}>
            {host && <Glyph label="Back to Geni" icon="left" onPress={() => showChooser(false)} />}
            <Text accessibilityRole="header" style={[title, s.grow]}>Ask Geni</Text>
          </View>
          <Text style={s.h2}>Choose a desktop</Text>
          <Text style={s.secondary}>{host ?
            'Each desktop has its own Geni. Switching clears unsent Geni drafts on this phone.' :
            'Geni uses the AI connection on your desktop to follow shared agents and prepare meetings.'}</Text>
          {!!computers.length && phone && (
            <Card>
              {computers.map((device, index) => {
                const canUse = usable(device) && !!phone.queryGeni;
                const detail = !device.online ? 'Offline' : !phone.queryGeni || device.updateRequired ? 'Update Togle' :
                  canUse ? 'Available' : device.geni ? 'Enable phone access on this desktop' : 'Waiting for Geni or a desktop update';
                return <Item key={device.device} icon="laptop" title={device.name} selected={selected === device.device}
                  disabled={!canUse} divider={index > 0} detail={detail} onPress={() => choose(device.device)} />;
              })}
            </Card>
          )}
          {(!phone || !computers.length) ? (
            <>
              <Text style={s.text}>Pair with a computer in Agents to get started.</Text>
              <Button title="Open Agents" primary onPress={agents} />
            </>
          ) : (
            <>
              <Text style={s.secondary}>On the desktop, allow actions and replies in Devices. Then open Ask Geni, tap the wrench and allow this phone under Phone access.</Text>
              <Button title="Check again" onPress={() => {
                phone.refreshSessions?.();
                computers.filter(d => d.online && !usable(d)).forEach(d => phone.refreshGeni?.(d.device));
              }} />
            </>
          )}
        </ScrollView>
      )}
    </View>
  );
}

function Connected({ phone, devices, host, active, onStatus, openSession, agents, todo, addTodo, choose }:
  Props & {host: Device; phone: PhoneClient; choose(): void}) {
  const { colors, s } = useTheme();
  const gutter = useGutter();
  const keyboard = useKeyboardSpace();
  const device = host.device;
  const client = useMemo(() => new GeniClient(query => phone.queryGeni!(device, query)), [phone, device]);
  const state = useSyncExternalStore(client.subscribe, client.get);
  const { view, error, notice, mode, event } = state;
  const status = state.offline ? 'offline' : displayState(view);
  const revision = host.geni?.revision;
  const [seeking, seek] = useState<{row: GeniSession; source: string; page: GeniPage}>();
  const scroll = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const first = useRef(true);
  const page = client.page;
  const home = page.page === 'home';
  const current = view?.spaces?.find(item => item.current);
  const elsewhere = otherNotices(view);
  const settings = state.stack.some(item => item.page === 'settings');
  const showBack = !home || (mode === 'meeting' && !!event);
  const canChat = home && status === 'online';
  const [pausing, pause] = useState(false);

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
    if (!active) { first.current = true; return; }
    if (first.current) {
      first.current = false;
      client.refresh();
      return;
    }
    // Several device notes can describe one turn. Only fetch a full snapshot
    // for the foreground tab and coalesce rapid changes.
    const timer = setTimeout(() => { client.refresh(); }, 240);
    return () => clearTimeout(timer);
  }, [active, client, revision]);
  useEffect(() => active ? client.watchProgress() : undefined, [client, active]);
  useEffect(() => client.attach(), [client]);
  useEffect(() => {
    scroll.current?.scrollTo({y: 0, animated: false});
  }, [page, mode, event]);
  const last = state.messages[state.messages.length - 1]?.id;
  const sentHere = useRef(false);
  useEffect(() => {
    if (state.pending) sentHere.current = true;
    if (!active || !home || !sentHere.current) return;
    const timer = setTimeout(() => {
      scroll.current?.scrollToEnd({animated: false});
      if (!state.pending) sentHere.current = false;
    }, 60);
    return () => clearTimeout(timer);
  }, [active, home, last, state.pending]);

  function open(row: GeniSession) {
    const source = devices.find(d => d.device === (row.device === GENI_LOCAL ? device : row.device));
    const task = source?.tasks.find(item => item.key === row.key);
    if (source && task) { seek(undefined); openSession(source, task); return; }
    if (!source?.online || !source.moreSessions || !phone.loadMoreSessions) {
      client.error('This session isn’t shared with Agents on this phone. Open it on ' + row.host + '.');
      return;
    }
    seek({row, source: source.device, page});
    client.tell('Looking for this session…');
  }
  const origin = seeking && devices.find(d => d.device === seeking.source);
  const requested = useRef<{search: typeof seeking; count: number} | undefined>(undefined);
  useEffect(() => {
    if (!seeking) { requested.current = undefined; return; }
    if (!active || page !== seeking.page || !view?.enabled || view.paused) {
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
      client.error('This session isn’t shared with Agents on this phone. Open it on ' + seeking.row.host + '.');
      return;
    }
    // Reach publishes a new device list after each successful page. Do not
    // ask again for a page until the previous one added more sessions.
    if (requested.current?.search === seeking && requested.current.count >= origin.tasks.length) return;
    const request = requested.current = {search: seeking, count: origin.tasks.length};
    phone.loadMoreSessions(origin.device).catch(reason => {
      if (requested.current === request) { seek(undefined); client.error(reason); }
    });
  }, [active, client, openSession, origin, page, phone, seeking, view?.enabled, view?.paused]);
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
    try { await client.change({ op: 'pause', paused: !view.paused }); }
    finally { pause(false); }
  };

  return (
    <View style={[s.fill, styles.column, {paddingBottom: keyboard.space}]} ref={keyboard.ref} onLayout={keyboard.onLayout}>
      <View style={[styles.head, {paddingHorizontal: gutter, borderColor: colors.line, backgroundColor: colors.surface}]}>
        <View style={styles.title}>
          {showBack && <Glyph icon="left" label="Back in Geni" onPress={client.back} />}
          {!showBack && <GeniMark status={status} />}
          <View style={g.leading}>
            {current && (view?.spaces?.length ?? 0) > 1 ?
              <Pressable accessibilityRole="button" accessibilityLabel={'Choose workspace, ' + current.name}
                accessibilityHint={elsewhere ? elsewhere + ' to review in other workspaces' : undefined}
                onPress={() => client.push({page:'spaces'})} style={styles.name}>
                <Text style={[s.device,styles.short]} numberOfLines={1}>Ask Geni · {current.name}</Text>
                {!!elsewhere && <Text style={[s.small,{color:colors.wait}]}>{elsewhere > 9 ? '9+' : elsewhere}</Text>}
                <Icon name="down" color={colors.muted} size={12} />
              </Pressable> :
              <Text style={s.device} accessibilityRole="header" numberOfLines={1}>Ask Geni{current ? ' · ' + current.name : ''}</Text>}
            <Pressable style={styles.name} accessibilityRole="button" accessibilityLabel={'Choose desktop, ' + host.name} onPress={choose}>
              <Text style={[s.small, styles.short]} numberOfLines={1}>{host.name}</Text>
              <Icon name="down" color={colors.muted} size={12} />
              <Text style={[s.small, {color: status === 'online' ? colors.good : status === 'paused' ? colors.wait : colors.muted}]}>
                {view ? status : 'connecting'}
              </Text>
            </Pressable>
          </View>
          <Glyph icon={view?.paused ? 'play' : 'pause'} label={view?.paused ? 'Resume Geni' : 'Pause Geni'}
            onPress={togglePause} disabled={pausing || !view?.enabled || state.offline} />
          <Glyph icon="wrench" label="Geni settings" active={settings} disabled={!view} onPress={client.settings} />
        </View>
        {home && <SwitchBar value={mode} options={[['agents', 'Manage agents'], ['meeting', 'Meeting help']]} onSelect={client.mode} />}
      </View>
      {!!(error || notice) && (
        <Pressable onPress={() => client.tell()} accessibilityRole="button" accessibilityHint="Dismiss">
          <Text accessibilityLiveRegion="polite" style={[s.secondary, styles.flash, {
            paddingHorizontal: gutter, color: error ? colors.danger : colors.good, backgroundColor: error ? colors.dangerSoft : colors.green,
          }]}>{error || notice}</Text>
        </Pressable>
      )}
      {state.offline ? <Button title="Reconnect" onPress={() => { client.refresh(); }} /> :
        !view ? <ActivityIndicator style={s.grow} /> : (
          <GeniContext.Provider value={{client, state, view, open, agents, todo, addTodo}}>
            <ScrollView ref={scroll} style={s.grow} keyboardShouldPersistTaps="handled"
              contentContainerStyle={[styles.page, { paddingHorizontal: gutter }]}>
              {home ? (
                status === 'paused' ? (
                  <Card>
                    <Text style={s.h2}>Geni is paused</Text>
                    <Text style={s.text}>Agent monitoring, scheduled calls and live suggestions are paused on {host.name}. You can still work in Agents.</Text>
                    <Button title="Resume on this desktop" primary disabled={pausing} onPress={togglePause} />
                  </Card>
                ) : (
                  <>
                    {status === 'offline' && <Card>
                      <Text style={s.title}>Check your AI connection on {host.name}</Text>
                      <Item icon="agents" title="Open Agents" onPress={agents} />
                    </Card>}
                    {mode === 'agents' ? <AgentHome /> : <MeetingHome />}
                    <Chat />
                  </>
                )
              ) : (
                <React.Fragment key={page.page + '/' + state.stack.length}>
                  <AgentPage page={page} />
                  <CallPage page={page} />
                  <MeetingPage page={page} />
                  <Preferences page={page} />
                </React.Fragment>
              )}
            </ScrollView>
            {canChat && <Composer />}
          </GeniContext.Provider>
        )}
    </View>
  );
}

const styles = StyleSheet.create({
  column: { width: '100%', maxWidth: 700, alignSelf: 'center' },
  hidden: { display: 'none' },
  page: { paddingVertical: 16, gap: 13 },
  head: { borderBottomWidth: 1, gap: 9, paddingVertical: 10 },
  title: { flexDirection: 'row', gap: 5, alignItems: 'center' },
  name: { flexDirection: 'row', gap: 4, alignItems: 'center' },
  short: { flexShrink: 1 },
  flash: { paddingVertical: 9 },
});
