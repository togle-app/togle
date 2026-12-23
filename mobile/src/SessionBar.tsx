import React, { useEffect, useState } from 'react';
import { Keyboard, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { GENI_LOCAL } from '../../src/shared/geni';
import { accountLabel } from '../../src/shared/agent-account';
import { linkedTodo } from '../../src/shared/work';
import type { Device, PhoneChatAction, Task } from './device-client';
import { AgentMark, Icon } from './icons';
import { Button, Sheet, useTheme } from './ui';
import { canShowTerminals } from './terminal';
import { LinkTask, useWork } from './Work';

type Panel = 'details' | 'terminal' | 'yolo' | { confirm: string } | { problem: string };

export function SessionBar({ host, task, status, title, agent, terminal, compact, wide, side, active,
  children, onTerminal, onChatView, onMakeTask, onBack, send }: {
  host: Device;
  task?: Task;
  status: React.ReactNode;
  title: string;
  agent: string;
  terminal: boolean;
  compact: boolean;
  wide: boolean;
  side: number;
  active: boolean;
  children: React.ReactNode;
  onTerminal?(): void;
  onChatView?(): void;
  onMakeTask?(): void;
  onBack(): void;
  send?(action: PhoneChatAction): Promise<unknown>;
}) {
  const { s, colors } = useTheme();
  const [panel, setPanel] = useState<Panel>();
  const [busy, setBusy] = useState(false);
  const work = useWork();
  const view = work?.state?.view;
  const session = task && work?.link && view?.sessions?.find(row =>
    row.key === task.key && (row.device === GENI_LOCAL ? work.link?.device : row.device) === host.device);
  const source = session && { kind: 'session' as const, id: session.id };
  const linked = source && view && linkedTodo(view, source);
  const enabled = !!task?.yolo?.enabled;
  const token = send && host.online && !host.tasksPending ? task?.yolo?.token : undefined;
  useEffect(() => {
    if (!active || (typeof panel === 'object' && 'confirm' in panel && (panel.confirm !== token || enabled))) setPanel(undefined);
  }, [active, panel, token, enabled]);

  function show(next: Panel) {
    Keyboard.dismiss();
    setPanel(next);
  }
  function yolo(value: boolean) {
    if (!token || !send || busy) return;
    setPanel(undefined);
    setBusy(true);
    void send({ what: 'set-yolo', enabled: value, token }).catch(error => {
      show({problem: error.message || 'Check the session before trying again.'});
    }).finally(() => setBusy(false));
  }
  const account = accountLabel(agent);
  const destination = terminal ? 'Open task' : 'Open agent';
  const back = terminal ? 'Agents' : 'Tasks';
  const switchSection = () => {
    Keyboard.dismiss();
    if (terminal) onChatView?.();
    else if (onTerminal) onTerminal();
    else show('terminal');
  };
  const titleLine = <Text accessibilityRole="header" numberOfLines={1}
    style={[compact ? s.strong : s.h2, !compact && s.grow, styles.title]}>{title}</Text>;
  return (
    <View testID="session-navigation-band" style={[styles.bar, {paddingHorizontal: side, borderColor: colors.line}]}>
      <View style={styles.row}>
        <Pressable accessibilityRole="button" accessibilityLabel={'Back to ' + back}
          onPress={onBack} style={styles.back}>
          <Icon name="left" color={colors.accent} size={17}/>
          {!compact && <Text style={[s.small, {color: colors.accent}]}>{back}</Text>}
        </Pressable>
        {compact && <>
          <View style={styles.compactTitle}>
            {titleLine}
            {!wide && <Text numberOfLines={1} ellipsizeMode="middle" style={s.meta}>
              {[host.name, task?.folder].filter(Boolean).join(' · ')}
            </Text>}
          </View>
          <View style={[styles.agent, styles.account, {backgroundColor:colors.tint}]} accessible accessibilityLabel={agent}>
            <AgentMark agent={agent} size={15} bare />
            <Text style={[s.small, styles.shrink, {color:colors.ink}]} numberOfLines={1}>{account ?? agent}</Text>
          </View>
        </>}
        {(!compact || wide) && <>
          <View style={[styles.host, {backgroundColor: colors.tint}]}>
            <Icon name={host.role === 'server' ? 'server' : 'laptop'} size={13} color={colors.accent}/>
            <Text numberOfLines={1} style={[s.small, styles.shrink, {color: colors.accent}]}>{host.name}</Text>
          </View>
          {!compact && <Text numberOfLines={1} ellipsizeMode="middle" style={[s.meta, s.grow]}>{task?.folder}</Text>}
        </>}
        <Pressable accessibilityRole="button" accessibilityLabel="Session details" accessibilityState={{expanded:panel==='details'}}
          onPress={() => show('details')} style={styles.more}>
          <Icon name="more" color={colors.muted} size={19}/>
        </Pressable>
      </View>
      {!compact && <View testID="session-identity" style={styles.row}>
        {titleLine}
        {!!linked && !onChatView && <Pressable accessibilityRole="button" accessibilityLabel="View task" hitSlop={6}
          onPress={() => work?.follow({page:'tasks',workId:linked.workId || linked.task})}>
          <Text style={[s.small,{color:colors.accent}]}>{linked.text.match(/\b[A-Z][A-Z0-9_]*-\d+\b/)?.[0] ?? 'View task'}</Text>
        </Pressable>}
        <View style={styles.agent}>
          <AgentMark agent={agent} size={16} bare />
          <Text style={[s.small,styles.shrink]} numberOfLines={1}>{agent}</Text>
        </View>
      </View>}
      <View style={[styles.row, styles.controls, compact && {marginTop:0}]}>
        {status}
        <View style={styles.actions}>
          <Pressable accessibilityRole="switch" accessibilityLabel="YOLO mode"
            accessibilityState={{ checked: enabled, busy, disabled:busy }} disabled={busy} hitSlop={{top:5,bottom:5}}
            style={[styles.button, styles.mode, {borderColor:enabled ? colors.danger : colors.line}]}
            onPress={() => !token ? show('yolo') : enabled ? yolo(false) : show({confirm:token})}>
            <Text style={[s.small, {color:enabled ? colors.danger : colors.ink}]} maxFontSizeMultiplier={1.4}>
              {busy ? 'Updating…' : enabled ? 'YOLO on' : 'YOLO off'}
            </Text>
          </Pressable>
          {(!terminal || onChatView) && <Pressable accessibilityRole="button" accessibilityLabel={destination} onPress={switchSection}
            hitSlop={{top:5,bottom:5}} style={[styles.button, styles.mode, {borderColor:colors.line}]}>
            <Text maxFontSizeMultiplier={1.3} numberOfLines={1} style={[s.small, {color:colors.accent}]}>{destination}</Text>
          </Pressable>}
        </View>
      </View>
      <Sheet open={!!panel} onClose={() => setPanel(undefined)}>
        {panel === 'details' ? <ScrollView keyboardShouldPersistTaps="handled">
          <Text style={s.h2}>{title}</Text>
          <Text style={s.secondary}>{host.name} · {agent}</Text>
          {!!task?.folder && <Text selectable style={s.secondary}>{task.folder}</Text>}
          {children}
          {source && <LinkTask source={source}/>}
          {(!source || !view?.work) && onMakeTask && <Button title="Make task" onPress={()=>{
            setPanel(undefined);
            onMakeTask();
          }}/>}
        </ScrollView> : typeof panel === 'object' && 'confirm' in panel ? <>
          <Text accessibilityRole="header" style={s.h2}>Enable YOLO for this session?</Text>
          <Text style={s.text}>{title} · {host.name}</Text>
          <Text style={s.secondary}>Togle will approve eligible commands, file access and Claude Code connector calls, including requests already waiting. You’ll still handle sign-ins, questions and prompts that require a person.</Text>
          <Button title="Enable YOLO" danger onPress={() => yolo(true)} disabled={!token || token !== panel.confirm || busy}/>
        </> : typeof panel === 'object' ? <Text style={s.error}>{panel.problem}</Text> : panel && <>
          <Text style={s.h2}>{panel === 'terminal' ? 'Terminal' : 'YOLO mode'}</Text>
          <Text style={s.secondary}>{!host.online ? 'Reconnect to ' + host.name + ' first.' :
            panel === 'terminal' && !canShowTerminals() ? 'Update Togle on this phone to use Terminal.' :
            !task?.mine ? 'Continue this session on ' + host.name + ' first.' :
            panel === 'yolo' && task.panes ? 'This agent handles permissions in its own terminal.' :
            'On the managing computer, open Settings → Devices. Select this phone and ' + host.name + ', then allow Terminal and YOLO for the project folder.'}</Text>
        </>}
        <Button link title={typeof panel === 'object' && 'confirm' in panel ? 'Cancel' : 'Done'} onPress={() => setPanel(undefined)}/>
      </Sheet>
    </View>
  );
}

const styles = StyleSheet.create({
  bar: {borderBottomWidth: 1, paddingBottom: 9},
  row: {flexDirection:'row', gap:8, alignItems:'center', minWidth:0},
  title: {flexShrink:1, minWidth:0},
  compactTitle: {flex:1, minWidth:0, paddingVertical:5},
  account: {borderRadius:7, paddingHorizontal:6, paddingVertical:4, maxWidth:'36%'},
  host: {flexDirection:'row', gap:4, alignItems:'center', borderRadius:6, paddingHorizontal:6, paddingVertical:3, maxWidth:'45%'},
  shrink: {flexShrink:1},
  back: {flexDirection:'row', alignItems:'center', gap:4, minHeight:42, paddingRight:5, minWidth:32},
  more: {width:36,height:42,marginRight:-8,alignItems:'center',justifyContent:'center'},
  agent: {flexDirection:'row',alignItems:'center',gap:5,maxWidth:'40%'},
  controls: {marginTop:8, flexWrap:'wrap', rowGap:6},
  actions: {marginLeft:'auto',flexDirection:'row',flexWrap:'wrap',gap:7},
  mode: {flexDirection:'row',alignItems:'center',overflow:'hidden',borderRadius:9,borderWidth:1},
  button: {minHeight:32,paddingHorizontal:9,justifyContent:'center',alignItems:'center'},
});
