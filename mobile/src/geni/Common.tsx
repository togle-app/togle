import React, { createContext, useContext, useEffect, useState } from 'react';
import {
  Animated, Clipboard, Easing, Image, Pressable, StyleSheet, Text, TextInput,
  View, type TextInputProps,
} from 'react-native';
import {
  GENI_SOURCE_LIMIT, GENI_TEXT_LIMIT, geniDate, geniTaskName, type GeniSession, type GeniSnapshot,
} from '../../../src/shared/geni';
import type { GeniClient, GeniPage, GeniUI } from '../../../src/shared/geni-client';
import { fromLocalFields, localFields, matchesSession } from '../../../src/shared/geni-logic';
import { AgentMark, Icon } from '../icons';
import { useStill } from '../motion';
import { useTheme } from '../ui';

export type Status = 'online' | 'offline' | 'paused';
export type Page<T extends GeniPage['page']> = Extract<GeniPage, {page: T}>;
export type PhoneActions = {
  open(session: GeniSession): void;
  agents(): void;
  todo(): void;
  addTodo(title: string): boolean;
};
export const GeniContext = createContext<(PhoneActions & {
  client: GeniClient;
  view: GeniSnapshot;
  state: GeniUI;
}) | null>(null);

export const useGeni = () => {
  const ctx = useContext(GeniContext);
  if (!ctx) throw new Error('Open Ask Geni from your phone.');
  return ctx;
};

export type SymbolName = React.ComponentProps<typeof Icon>['name'];
export const g = StyleSheet.create({
  row: { flexDirection: 'row', alignItems: 'center', gap: 9 },
  wrap: { flexDirection: 'row', alignItems: 'center', flexWrap: 'wrap', gap: 8 },
  stack: { gap: 10 },
  tight: { gap: 4 },
  card: { borderWidth: 1, borderRadius: 14, padding: 14, gap: 10 },
  item: { minHeight: 54, paddingVertical: 9, gap: 12, flexDirection: 'row', alignItems: 'center' },
  chip: { flexDirection: 'row', paddingHorizontal: 13, paddingVertical: 9, minHeight: 41, alignItems: 'center', justifyContent: 'center', gap: 6, borderRadius: 12, borderWidth: 1 },
  symbol: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center', borderRadius: 13 },
  bar: { padding: 3, gap: 2, flexDirection: 'row', borderRadius: 13 },
  segment: { flex: 1, flexDirection: 'row', gap: 6, minHeight: 40, paddingHorizontal: 4, justifyContent: 'center', alignItems: 'center', borderRadius: 9 },
  segmentLabel: { flexShrink: 1, textAlign: 'center' },
  input: { fontSize: 15 },
  multi: { minHeight: 104, maxHeight: 225, textAlignVertical: 'top' },
  mark: { alignItems: 'center', justifyContent: 'center' },
  halo: { ...StyleSheet.absoluteFill, borderStyle: 'dashed', borderRadius: 18, borderWidth: 1.5 },
  paused: { opacity: 0.68 },
  layer: { position: 'absolute' },
  space: { marginTop: 8 },
  smallGap: { gap: 7 },
  half: { flex: 1, minWidth: 105 },
  tip: { borderRadius: 10, padding: 11 },
  leading: { flex: 1, minWidth: 0, gap: 3 },
  subdued: { opacity: 0.5 },
});

// Generated from the desktop mark by scripts/render-geni.cjs. Each orbit
// turns independently on the UI thread, even while session updates arrive.
const orbits = [
  { source: require('../../assets/icons/geniOrbit.png'), duration: 4500, end: '360deg' },
  { source: require('../../assets/icons/geniInner.png'), duration: 7200, end: '-360deg' },
  { source: require('../../assets/icons/geniOuter.png'), duration: 9000, end: '360deg' },
];
const breathe = Easing.inOut(Easing.bezier(0.42, 0, 0.58, 1));

export function GeniMark({ status, compact }: { status: Status; compact?: boolean }) {
  const { colors, isDark } = useTheme();
  const still = useStill();
  const [pulse] = useState(() => new Animated.Value(0));
  const [turns] = useState(() => orbits.map(() => new Animated.Value(0)));
  const online = status === 'online';
  const paused = status === 'paused';
  useEffect(() => {
    const values = [pulse, ...turns];
    values.forEach(value => value.setValue(0));
    if (still || paused) return;
    const loops = values.slice(0, online ? values.length : 1).map((value, i) =>
      Animated.loop(Animated.timing(value, {
        toValue: 1, duration: i ? orbits[i - 1].duration : online ? 3000 : 4000,
        easing: i ? Easing.linear : breathe, isInteraction: false, useNativeDriver: true,
      })),
    );
    loops.forEach(loop => loop.start());
    return () => loops.forEach(loop => loop.stop());
  }, [turns, pulse, still, online, paused]);
  const size = compact ? 21 : 32;
  const edge = size * 32 / 21;
  const layer = { width: edge, height: edge, left: (size - edge) / 2, top: (size - edge) / 2 };
  const cycle = (min: number) => pulse.interpolate({ inputRange: [0, 0.5, 1], outputRange: [1, min, 1] });
  const glow = { opacity: cycle(online ? 0.85 : 0.48), transform: [{scale: cycle(online ? 0.86 : 0.87)}] };
  const shade = paused ? (isDark ? '#a5a5a5' : '#5e5e5e') : colors.muted;
  return (
    <View accessible={false} pointerEvents="none" style={[g.mark, {width: size, height: size, borderRadius: size / 2},
      !online && {backgroundColor: colors.raised}, paused && g.paused]}>
      {online ? <>
        <Image fadeDuration={0} source={require('../../assets/icons/geniBase.png')} style={[g.layer, layer]} />
        {orbits.map((ring, i) => <Animated.Image key={ring.duration} fadeDuration={0} source={ring.source}
          style={[g.layer, layer, {transform: [{rotate: turns[i].interpolate({inputRange:[0, 1], outputRange:['0deg', ring.end]})}]}]} />)}
      </> : <Animated.View style={[g.halo, {borderColor: shade}, glow]} />}
      <Animated.Image fadeDuration={0} source={require('../../assets/icons/geniSpark.png')}
        style={[g.layer, layer, online ? glow : {tintColor: shade}]} />
    </View>
  );
}

type Action = {
  label: string;
  onPress(): void;
  active?: boolean;
  disabled?: boolean;
  danger?: boolean;
};

export function Glyph({ label, icon, onPress, active, disabled }: Action & { icon: SymbolName }) {
  const { colors } = useTheme();
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={label} disabled={disabled}
      accessibilityState={{ disabled: !!disabled, selected: active }} onPress={onPress}
      style={({pressed}) => [g.symbol, (pressed || active) && { backgroundColor: colors.tint }, disabled && g.subdued]}>
      <Icon name={icon} size={20} color={active ? colors.accent : colors.ink} />
    </Pressable>
  );
}

export function Chip({ label, icon, onPress, active, disabled, danger }: Action & { icon?: SymbolName }) {
  const { s, colors } = useTheme();
  const color = danger ? colors.danger : active ? colors.accent : colors.ink;
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={onPress} disabled={disabled}
      accessibilityState={{ selected: active, disabled: !!disabled }}
      style={({pressed}) => [g.chip, {
        borderColor: active ? colors.accent : colors.line,
        backgroundColor: active || pressed ? colors.tint : colors.surface,
      }, disabled && g.subdued]}>
      {icon && <Icon name={icon} color={color} size={16} />}
      <Text style={[s.label, {color}]}>{label}</Text>
    </Pressable>
  );
}

export function SwitchBar<T extends string>({ value, options, onSelect }: {
  value: T; options: readonly (readonly [T, string, SymbolName?])[]; onSelect(key: T): void;
}) {
  const { colors, s } = useTheme();
  return (
    <View style={[g.bar, {backgroundColor: colors.raised}]} accessibilityRole="radiogroup">
      {options.map(([key, label, icon]) => (
        <Pressable key={key} onPress={() => onSelect(key)}
          accessibilityRole="radio" accessibilityState={{checked: key === value}} accessibilityLabel={label}
          style={[g.segment, key === value && {backgroundColor: colors.surface}]}>
          {icon && <Icon name={icon} size={16}
            color={key === value ? colors.accent : colors.muted} />}
          <Text style={[s.label, g.segmentLabel, {color: key === value ? colors.ink : colors.muted}]}>{label}</Text>
        </Pressable>
      ))}
    </View>
  );
}

export function Card({ children, tint }: { children: React.ReactNode; tint?: boolean }) {
  const { colors } = useTheme();
  return <View style={[g.card, {borderColor: colors.line, backgroundColor: tint ? colors.tint : colors.surface}]}>{children}</View>;
}

export function Item({ title, detail, icon, agent, onPress, selected, disabled, danger, divider, label }: {
  title: string; detail?: string; icon?: SymbolName; agent?: string; onPress?(): void;
  selected?: boolean; disabled?: boolean; danger?: boolean; divider?: boolean; label?: string;
}) {
  const { s, colors } = useTheme();
  const color = danger ? colors.danger : selected ? colors.accent : colors.ink;
  const content = (
    <>
      {agent ? <AgentMark agent={agent} /> : icon && <Icon name={icon} color={selected ? colors.accent : colors.muted} size={19} />}
      <View style={g.leading}>
        <Text style={[s.title, {color}]}>{title}</Text>
        {!!detail && <Text style={s.meta}>{detail}</Text>}
      </View>
      {selected ? <Icon name="check" color={colors.accent} size={18} /> :
        onPress && selected === undefined && !disabled && <Icon name="right" color={colors.muted} size={15} />}
    </>
  );
  const style = [g.item, divider && s.divider, disabled && g.subdued];
  if (!onPress) return <View style={style}>{content}</View>;
  return (
    <Pressable accessibilityRole={selected === undefined ? 'button' : 'checkbox'} accessibilityLabel={label || title}
      accessibilityHint={detail} accessibilityState={{disabled: !!disabled, checked: selected}}
      disabled={disabled} onPress={onPress}
      style={({pressed}) => [style, pressed && {backgroundColor: colors.tint}]}>
      {content}
    </Pressable>
  );
}

export function Tip({ children, warn }: { children: React.ReactNode; warn?: boolean }) {
  const { s, colors } = useTheme();
  return <Text style={[s.secondary, g.tip, {backgroundColor: warn ? colors.amber : colors.raised, color: warn ? colors.wait : colors.muted}]}>{children}</Text>;
}

export function Field({ label, ...props }: TextInputProps & {label: string}) {
  const { s, colors } = useTheme();
  return (
    <View style={g.smallGap}>
      <Text style={s.label}>{label}</Text>
      <TextInput accessibilityLabel={label} placeholderTextColor={colors.muted} maxLength={GENI_TEXT_LIMIT}
        style={[s.field, g.input, props.multiline && g.multi]} {...props} />
    </View>
  );
}

export function Copy({ text }: { text: string }) {
  const { client } = useGeni();
  return (
    <Chip label="Copy" icon="copy" onPress={() => {
      try {
        Clipboard.setString(text);
        client.tell('Copied to this phone.');
      } catch {
        client.error('Select the text to copy it.');
      }
    }} />
  );
}

/** A travelling phone edits dates in the selected computer's zone. */
export function TimeFields({ at, onChange }: {at: number; onChange(when: number): void}) {
  const { view } = useGeni();
  const { s } = useTheme();
  const [fields, set] = useState(() => localFields(Number.isFinite(at) ? at : view.now, view.zone));
  const update = (values: typeof fields) => {
    set(values);
    onChange(fromLocalFields(values.day, values.time, view.zone));
  };
  const day = (tomorrow: boolean) => {
    const today = localFields(view.now, view.zone).day;
    const next = new Date(today + 'T00:00:00Z');
    next.setUTCDate(next.getUTCDate() + Number(tomorrow));
    update({ ...fields, day: next.toISOString().slice(0, 10) });
  };
  return (
    <View style={g.stack}>
      <View style={g.row}>
        <View style={g.half}>
          <Field label="Date" placeholder="YYYY-MM-DD" value={fields.day} autoCorrect={false} maxLength={10}
            onChangeText={value => update({ ...fields, day: value })} />
        </View>
        <View style={g.half}>
          <Field label="Time" placeholder="HH:MM" value={fields.time} autoCorrect={false} maxLength={5}
            onChangeText={value => update({ ...fields, time: value })} />
        </View>
      </View>
      <View style={g.wrap}>
        <Chip label="Today" onPress={() => day(false)} />
        <Chip label="Tomorrow" onPress={() => day(true)} />
        <Chip label="+15 min" disabled={!Number.isFinite(at)} onPress={() => update(localFields(at + 900000, view.zone))} />
      </View>
      <Text style={s.meta}>{Number.isFinite(at) ? geniDate(at, view.zone) + ' · ' + view.zone :
        'Use YYYY-MM-DD and HH:MM in ' + view.zone + '.'}</Text>
    </View>
  );
}

export function Links({ ids }: { ids: string[] }) {
  const { view, open } = useGeni();
  return (
    <View>
      {[...new Set(ids)].map((id, index) => {
        const session = view.sessions.find(row => row.id === id);
        return session ? <Item key={id} title={session.title} agent={session.agent} detail={geniTaskName(session)}
          divider={index > 0} label={'Open ' + session.title} onPress={() => open(session)} /> :
          <Item key={id} title="No longer shared" disabled />;
      })}
    </View>
  );
}

export function SourcePicker({ value, onChange, sessions }: { value: string[]; onChange(ids: string[]): void; sessions?: GeniSession[] }) {
  const { s } = useTheme();
  const { view, client } = useGeni();
  const [search, setSearch] = useState('');
  const groups = new Map<string, GeniSession[]>();
  const update = (ids: string[]) => {
    const next = ids.every(id => value.includes(id)) ? value.filter(id => !ids.includes(id)) : [...new Set([...value, ...ids])];
    if (next.length > GENI_SOURCE_LIMIT) client.error('Choose up to ' + GENI_SOURCE_LIMIT + ' sessions.');
    else { client.error(); onChange(next); }
  };
  const available = sessions ?? view.sessions;
  for (const row of available) {
    if (!row.online && !value.includes(row.id)) continue;
    if (!matchesSession(row, search)) continue;
    const key = JSON.stringify([row.device, row.runner]);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(row);
  }
  return (
    <View style={g.stack}>
      <View style={g.row}>
        <Text style={[s.title, s.grow]}>{value.length} of {GENI_SOURCE_LIMIT} selected</Text>
        {!!value.length && <Chip label="Clear" onPress={() => onChange([])} />}
      </View>
      {available.length > 5 && <Field label="Search sessions" value={search} onChangeText={setSearch} placeholder="Agent, project or device" />}
      {!groups.size && <Text style={s.secondary}>{search ? 'No matching sessions.' : 'No shared sessions are online.'}</Text>}
      {[...groups].map(([key, rows]) => {
        const ids = rows.map(row => row.id);
        if (rows.length === 1) {
          const row = rows[0];
          return <Item key={key} agent={row.agent} title={row.title}
            detail={geniTaskName(row) + ' · ' + (row.online ? row.status : 'Offline')}
            selected={value.includes(row.id)} onPress={() => update(ids)} />;
        }
        return (
          <Card key={key}>
            <Item agent={rows[0].agent} title={geniTaskName(rows[0])} detail={'Select all ' + rows.length + ' sessions'}
              selected={ids.every(id => value.includes(id))} onPress={() => update(ids)} />
            {rows.map(row => <Item key={row.id} divider title={row.title} detail={[row.project, row.online ? row.status : 'Offline'].filter(Boolean).join(' · ')}
              selected={value.includes(row.id)} onPress={() => update([row.id])} />)}
          </Card>
        );
      })}
      {value.some(id => !available.some(row => row.id === id)) &&
        <Chip label="Remove unavailable sessions" onPress={() => onChange(value.filter(id => available.some(row => row.id === id)))} />}
    </View>
  );
}
