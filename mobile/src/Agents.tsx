import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Linking,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { deviceUpdateInstructions } from '../../src/shared/reach';
import { mobileProduct } from './brand';
import { CHAT_PREVIEW_WAIT_MS } from '../../src/shared/reach-time';
import { matchesSessionFilter, RECENT_SESSION_HINT, SESSION_FILTERS, sessionFilterCounts, type SessionFilter } from '../../src/shared/session-filters';
import { sessionStatus } from '../../src/shared/session-status';
import type { Device, Task } from './device-client';
import { AgentMark, agentName, Icon } from './icons';
import { Appear, Turn } from './motion';
import {
  AccountLimits,
  UsageReadings,
  usePhoneReportState,
  type KeptReports,
  type LoadReport,
} from './ReportUsage';
import { SessionUpdated, StatusPill } from './Session';
import { refreshWhileVisible } from './refresh';
import { Block, Button, Rounded, usePageTitle, useTheme } from './ui';

type Props = {
  devices: Device[];
  active: boolean;
  loadReport: LoadReport;
  loadMoreSessions?(device: string): Promise<void>;
  action?: React.ReactNode;
  notice?: React.ReactNode;
  /** The line under the heading while no computer is listed. */
  hint?: string;
  /** Usage read before: the list opens with it and reads again behind it. */
  kept?: KeptReports;
  /** A finger went down on a session's row: a moment's head start for reading its conversation. */
  onPeek?(device: Device, task: Task): void;
  onOpen(device: Device, task: Task): void;
};

const many = (count: number, one: string) =>
  `${count} ${one}${count === 1 ? '' : 's'}`;

export function Agents({
  devices: paired,
  active,
  loadReport,
  loadMoreSessions,
  notice,
  action,
  hint,
  kept,
  onPeek,
  onOpen,
}: Props) {
  const { s, colors } = useTheme();
  const devices = paired.map(device => ({...device,tasks:device.tasks.filter(task => !task.background)}));
  const heading = usePageTitle();
  const { width, fontScale } = useWindowDimensions();
  // A narrow phone gets tighter rows, a tablet two columns of computers.
  const compact = width <= 390;
  const columns = width >= 800 && width / fontScale >= 700 ? 2 : 1;
  const stackStatus = width / columns / fontScale < 360;
  const [byPriority, setByPriority] = useState(false);
  const [search, find] = useState('');
  const term = search.trim().toLowerCase();
  const [filter, setFilter] = useState<SessionFilter>('all');
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (active) return refreshWhileVisible(() => setNow(Date.now()), 60_000).stop;
  }, [active]);
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [usageOpen, setUsageOpen] = useState(false);
  const usage = devices
    .map(device => ({
      device,
      providers: [...new Set(device.tasks.map(task => agentName(task.agent)))],
    }))
    .filter(row => row.device.role === 'computer' || row.providers.length || row.device.agentUsage !== undefined);
  const count = usage.reduce(
    (total, group) => total + group.providers.length,
    0,
  );
  const online = devices.filter(device => device.online).length;
  const summary = online === devices.length
    ? many(count, 'agent') + ' across ' + many(online, 'device')
    : online
    ? online + ' of ' + devices.length + ' devices online'
    : many(devices.length, 'paired device');
  const counts = sessionFilterCounts(devices, now);
  const ordered = [...devices].sort(
    (a, b) =>
      Number(b.tasks.length > 0) - Number(a.tasks.length > 0) ||
      Number(b.online) - Number(a.online) ||
      a.name.localeCompare(b.name),
  );
  // When every session disappears, keep the paired devices visible. Restore the filter when sessions return.
  const visibleFilter = counts.all ? filter : 'all';
  const canLoadEarlier = (device: Device) =>
    visibleFilter !== 'recent' && !!loadMoreSessions && device.online && !device.updateRequired && !!device.moreSessions;
  const shown = ordered
    .map(device => ({
      device,
      tasks: device.tasks.filter(task => matchesSessionFilter(task, visibleFilter, now, device.online) &&
        (!term || [device.name, agentName(task.agent), task.folder, task.title].join(' ').toLowerCase().includes(term))),
    }))
    .filter(entry => (!term && visibleFilter === 'all') || entry.tasks.length || entry.device.updateRequired || canLoadEarlier(entry.device));
  const sections = byPriority ? priorityGroups(shown) : [];
  const deviceRows = byPriority ? shown.filter(entry => !entry.tasks.length || canLoadEarlier(entry.device) || entry.device.updateRequired)
    .map(entry => ({...entry, tasks: []})) : shown;
  const rows: (typeof shown)[] = [];
  for (let index = 0; index < deviceRows.length; index += columns)
    rows.push(deviceRows.slice(index, index + columns));

  const toggle = (key: string) =>
    setFolded(value => ({ ...value, [key]: !value[key] }));
  const card = ({ device, tasks }: (typeof shown)[number], priority = false) => (
    <DeviceCard
      key={device.device}
      device={device}
      byPriority={priority}
      tasks={tasks}
      active={active}
      compact={compact}
      stackStatus={stackStatus}
      folded={folded}
      toggle={toggle}
      loadMore={loadMoreSessions && canLoadEarlier(device) ? () => loadMoreSessions(device.device) : undefined}
      onPeek={onPeek && (task => onPeek(device, task))}
      onOpen={task => onOpen(device, task)}
    />
  );
  return (
    <>
      <View style={styles.heading}>
        <View style={s.topRow}>
          <Text accessibilityRole="header" style={[heading, s.grow]}>Agents</Text>
          {action}
        </View>
        {devices.length ? (
          <Text style={s.subtitle}>{summary}</Text>
        ) : (
          !!hint && <Text style={s.subtitle}>{hint}</Text>
        )}
      </View>
      {notice}
      {!!usage.length && (
        <View style={[s.panel, styles.usage]}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Agent usage"
            accessibilityState={{ expanded: usageOpen }}
            onPress={() => setUsageOpen(open => !open)}
            android_ripple={{ color: colors.line }}
            style={styles.usageHeading}
          >
            <Icon name="usage" color={colors.muted} size={18} />
            <Text style={[styles.usageTitle, s.strong, s.grow]}>
              Agent usage
            </Text>
            <Turn open={usageOpen}>
              <Icon name="right" color={colors.muted} size={14} />
            </Turn>
          </Pressable>
          {usageOpen &&
            usage.map(({ device, providers }) => (
              <DeviceUsage
                key={device.device}
                device={device}
                providers={providers}
                active={active}
                loadReport={loadReport}
                kept={kept}
                folded={folded}
                toggle={toggle}
              />
            ))}
        </View>
      )}
      {(counts.all > 0 || !!search) && (
        <View style={styles.searchLine}>
          <View style={[styles.find, s.grow, {borderColor: colors.line, backgroundColor: colors.surface}]}>
            <TextInput accessibilityLabel="Search agents" value={search} onChangeText={find}
              autoCorrect={false} autoCapitalize="none" placeholder="Search sessions" returnKeyType="search"
              placeholderTextColor={colors.muted} style={[s.grow, s.message, styles.search]} />
            {!!search && <Pressable accessibilityRole="button" accessibilityLabel="Clear search" hitSlop={10} onPress={() => find('')}>
              <Icon name="close" color={colors.muted} size={17} />
            </Pressable>}
          </View>
          <Pressable accessibilityRole="button" accessibilityLabel={byPriority ? 'By device' : 'By priority'}
            style={({pressed}) => [styles.order, {backgroundColor: pressed || byPriority ? colors.tint : colors.surface, borderColor: colors.line}]}
            onPress={() => setByPriority(!byPriority)}>
            <Icon name={byPriority ? 'laptop' : 'alert'} color={colors.accent} size={15} />
            <Text style={[s.label, {color: colors.accent}]}>{byPriority ? 'By device' : 'By priority'}</Text>
          </Pressable>
        </View>
      )}
      {counts.all > 0 && (
        <View style={styles.filters}>
          {SESSION_FILTERS.map(([value, label]) => {
            const all = value === 'all';
            const name = all ? 'All agents' : label;
            const amount = all ? undefined : counts[value];
            return (
            <Rounded key={value} radius={24}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={
                  amount === undefined ? name : `${name} ${amount}`
                }
                accessibilityState={{ selected: filter === value }}
                accessibilityHint={value === 'recent' ? RECENT_SESSION_HINT : undefined}
                onPress={() => setFilter(value)}
                android_ripple={{ color: colors.line }}
                style={[
                  styles.filter,
                  compact && styles.filterCompact,
                  filter === value
                    ? {
                        backgroundColor: colors.tint,
                        borderColor: colors.accent,
                      }
                    : {
                        backgroundColor: colors.surface,
                        borderColor: colors.line,
                      },
                ]}
              >
                <Text
                  style={[
                    s.label,
                    { color: filter === value ? colors.accent : colors.muted },
                  ]}
                >
                  {name}
                  {amount !== undefined && (
                    <Text style={styles.amount}>{' ' + amount}</Text>
                  )}
                </Text>
              </Pressable>
            </Rounded>
            );
          })}
        </View>
      )}
      {sections.map(section => (
        <View key={section.title} style={[s.panel, styles.group]}>
          <Text accessibilityRole="header" style={[s.section, styles.groupHead]}>{section.title} · {section.count}</Text>
          {section.hosts.map(row => card(row, true))}
        </View>
      ))}
      {columns === 1
        ? deviceRows.map(entry => card(entry))
        : rows.map(row => (
            <View key={row[0].device.device} style={styles.columns}>
              {row.map(entry => (
                <View key={entry.device.device} style={s.grow}>
                  {card(entry)}
                </View>
              ))}
              {row.length < columns && <View style={s.grow} />}
            </View>
          ))}
      {!!term && !shown.some(row => row.tasks.length) ? (
        <Block style={styles.empty}>
          <Text style={s.title}>No matching sessions</Text>
          <Button title="Clear search" onPress={() => find('')} />
        </Block>
      ) : visibleFilter !== 'all' && counts[visibleFilter] === 0 && (
        <Block style={styles.empty}>
          <Text accessibilityRole="header" style={s.h2}>
            {devices.some(canLoadEarlier) ? 'No matches in loaded sessions'
              : visibleFilter === 'recent' ? 'No sessions updated in the last day.' : 'No agents ' + filter}
          </Text>
          <Button title="Show all agents" onPress={() => setFilter('all')} />
        </Block>
      )}
    </>
  );
}

function DeviceUsage({
  device,
  providers,
  active,
  loadReport,
  kept,
  folded,
  toggle,
}: {
  device: Device;
  providers: string[];
  active: boolean;
  loadReport: LoadReport;
  kept?: KeptReports;
  folded: Record<string, boolean>;
  toggle(key: string): void;
}) {
  const { s, colors } = useTheme();
  const { report, status, clockProblem, retry } = usePhoneReportState(
    device,
    active,
    loadReport,
    undefined,
    undefined,
    kept,
  );
  const agents = report?.kind === 'usage' ? report.agents : [];
  const rows = report?.kind === 'usage'
    ? agents.map(entry => ({ name: agentName(entry.name), key: entry.runner, entry }))
    : providers.map(name => ({ name, key: name, entry: undefined }));
  return (
    <Appear rise={4} style={[s.divider, styles.usageGroup]}>
      <Text style={[s.label, styles.usageHost, { color: colors.muted }]}>
        {device.name}
      </Text>
      {status === 'failed' || clockProblem ? (
        <View style={styles.usageProblem}>
          <Text style={s.meta} accessibilityLiveRegion="polite">
            {clockProblem ?? 'Couldn’t read usage from this device.'}
          </Text>
          <Button
            title="Try again"
            accessibilityLabel={'Retry usage on ' + device.name}
            onPress={retry}
          />
        </View>
      ) : null}
      {status === 'failed' ? null : status === 'off' || (report?.kind === 'usage' && !agents.length) ? (
        <Text style={[s.meta, styles.usageNote]}>
          {device.online
            ? device.agentUsage === true
              ? 'No agent usage reported yet.'
              : device.agentUsage === false
              ? 'Agent usage is private on this device.'
              : 'This device isn’t sharing agent usage.'
            : 'Usage is unavailable while this device is offline.'}
        </Text>
      ) : (
        rows.map(({ name, key: runner, entry }, index) => {
          const limits = entry?.usage.limits;
          const key = JSON.stringify([
            'limits',
            device.device,
            runner,
          ]);
          const open = !!folded[key];
          return (
            <View
              key={runner}
              style={[styles.usageAgent, index > 0 && s.divider]}
            >
              <AgentMark agent={name} size={25} />
              <View style={s.grow}>
                <View style={styles.usageLine}>
                  <Text style={[styles.usageTitle, s.strong]}>{name}</Text>
                  {status === 'ready' && (
                    <View style={styles.usageValue}>
                      <UsageReadings readings={entry?.usage.readings} end />
                    </View>
                  )}
                </View>
                {!!limits?.length && (
                  <>
                    <Rounded radius={8} style={styles.limitsFrame}>
                      <Pressable
                        accessibilityRole="button"
                        accessibilityLabel={`${name} account limits on ${device.name}`}
                        accessibilityState={{ expanded: open }}
                        onPress={() => toggle(key)}
                        android_ripple={{ color: colors.line }}
                        style={styles.limits}
                      >
                        <Text style={s.small}>Account limits</Text>
                        <Turn open={open}>
                          <Icon name="right" color={colors.muted} size={12} />
                        </Turn>
                      </Pressable>
                    </Rounded>
                    {open && (
                      <Appear rise={4} style={styles.limitRows}>
                        <AccountLimits limits={limits} />
                      </Appear>
                    )}
                  </>
                )}
              </View>
            </View>
          );
        })
      )}
    </Appear>
  );
}

/** Priority changes the reading order only. Every row still opens the
 * original device and uses the same access and preview checks. */
function priorityGroups(shown: {device: Device; tasks: Task[]}[]) {
  const names = {waiting: 'Waiting for you', failed: 'Needs attention', working: 'Working',
    watching: 'Background', idle: 'Idle', stopped: 'Stopped', offline: 'Offline'};
  return (Object.keys(names) as (keyof typeof names)[]).map(key => {
    const hosts = shown.map(({device, tasks}) => ({
      device,
      tasks: tasks.filter(task => (device.online ? sessionStatus(task).state : 'offline') === key),
    })).filter(entry => entry.tasks.length);
    return {title: names[key], hosts, count: hosts.reduce((sum, host) => sum + host.tasks.length, 0)};
  }).filter(section => section.count);
}

function DeviceCard({
  byPriority,
  device,
  tasks,
  active,
  compact,
  stackStatus,
  folded,
  toggle,
  loadMore,
  onPeek,
  onOpen,
}: {
  device: Device;
  byPriority: boolean;
  tasks: Task[];
  active: boolean;
  compact: boolean;
  stackStatus: boolean;
  folded: Record<string, boolean>;
  toggle(key: string): void;
  loadMore?(): Promise<void>;
  onPeek?(task: Task): void;
  onOpen(task: Task): void;
}) {
  const { s, colors } = useTheme();
  const [loadingMore, setLoadingMore] = useState(false);
  const [moreError, setMoreError] = useState(false);
  const showEarlier = async (): Promise<void> => {
    if (!loadMore || loadingMore) return;
    setLoadingMore(true);
    setMoreError(false);
    try { await loadMore(); }
    catch { setMoreError(true); }
    finally { setLoadingMore(false); }
  };
  const deviceKey = JSON.stringify([device.device]);
  const expanded = byPriority || !folded[deviceKey];
  const canPreview = active && expanded && device.online && !!onPeek;
  const preview = useRef({ tasks, onPeek });
  preview.current = { tasks, onPeek: canPreview ? onPeek : undefined };
  const pendingPreview = useRef<{ key: string; timer: ReturnType<typeof setTimeout> }>(undefined);
  const cancelPreview = useCallback((key?: string) => {
    const pending = pendingPreview.current;
    if (!pending || (key !== undefined && key !== pending.key)) return;
    clearTimeout(pending.timer);
    pendingPreview.current = undefined;
  }, []);
  useEffect(() => {
    if (canPreview) return cancelPreview;
  }, [canPreview, cancelPreview]);
  const schedulePreview = (key: string) => {
    cancelPreview();
    const timer = setTimeout(() => {
      pendingPreview.current = undefined;
      const latest = preview.current;
      const task = latest.tasks.find(item => item.key === key);
      if (task) latest.onPeek?.(task);
    }, CHAT_PREVIEW_WAIT_MS);
    pendingPreview.current = { key, timer };
  };
  const product = mobileProduct();
  const server = device.role === 'server';
  const noSessions = server
    ? device.phoneReports ? 'No recent sessions shared.' : 'Finish setup in the server terminal to share a project folder.'
    : device.phoneReports
    ? 'No recent sessions shared.'
    : 'This computer hasn’t shared any sessions yet.';
  const [ink, fill] = !device.online
    ? [colors.muted, colors.raised]
    : server
    ? [colors.good, colors.green]
    : [colors.accent, colors.tint];
  // A computer with one folder lists its sessions straight away: a row names its folder.
  const folders = new Set(device.tasks.map(task => task.folder));
  const groups = new Map<string, Task[]>();
  const prioritized = [...tasks].sort(
    (a, b) => Number(b.state === 'waiting') - Number(a.state === 'waiting'),
  );
  for (const item of prioritized) {
    const name = folders.size > 1 ? item.folder : '';
    const folder = groups.get(name);
    if (folder) folder.push(item);
    else groups.set(name, [item]);
  }
  const side = compact && styles.sideCompact;
  const sessionRow = (item: Task) => {
    const stacked = stackStatus || !!item.waitingOn;
    const status = <StatusPill task={item} online={device.online} active={active} />;
    return (
      <Pressable
        key={item.key}
        accessibilityRole="button"
        accessibilityHint={'Opens the conversation on ' + device.name}
        onPressIn={canPreview ? () => schedulePreview(item.key) : undefined}
        onPressOut={canPreview ? () => cancelPreview(item.key) : undefined}
        onPress={() => { cancelPreview(item.key); onOpen(item); }}
        android_ripple={{ color: colors.line }}
        style={({ pressed }) => [
          styles.row,
          side,
          compact && styles.rowCompact,
          s.divider,
          pressed &&
            Platform.OS !== 'android' && {
              backgroundColor: colors.raised,
            },
        ]}
      >
        <AgentMark agent={item.agent} size={compact ? 27 : 31} />
        <View style={s.grow}>
          <Text style={[s.title, compact && styles.titleCompact]}>
            {item.title}
          </Text>
          <Text style={[s.meta, styles.sub]}>
            {[agentName(item.agent), byPriority && device.name, item.folder].filter(Boolean).join(' · ')}
          </Text>
          <SessionUpdated at={item.updatedAt} />
          {stacked && <View style={styles.stackedStatus}>{status}</View>}
        </View>
        {!stacked && status}
        {!compact && (
          <Icon name="right" color={colors.muted} size={15} />
        )}
      </Pressable>
    );
  };
  if (byPriority) return <>{tasks.map(sessionRow)}</>;
  return (
    <View style={[s.panel, styles.group]}>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ expanded }}
        onPress={() => toggle(deviceKey)}
        android_ripple={{ color: colors.line }}
        style={[styles.deviceHead, side]}
      >
        <View style={[styles.deviceIcon, { backgroundColor: fill }]}>
          <Icon name={server ? 'server' : 'laptop'} color={ink} size={19} />
        </View>
        <View style={s.grow}>
          <Text style={s.device}>{device.name}</Text>
          <View style={[s.topRow, styles.deviceMeta]}>
            <View
              style={[
                styles.dot,
                device.online
                  ? { backgroundColor: colors.good }
                  : [styles.dotOff, { borderColor: colors.muted }],
              ]}
            />
            <Text style={s.meta}>
              {device.updateRequired ? 'Update required' : device.online ? 'Online' : 'Offline'} ·{' '}
              {server ? 'Server' : 'Computer'}
            </Text>
          </View>
        </View>
        <Turn open={expanded}>
          <Icon name="right" color={colors.muted} size={19} />
        </Turn>
      </Pressable>
      {expanded &&
        (tasks.length ? (
          [...groups].map(([folder, items]) => {
            const key = JSON.stringify([device.device, folder]);
            return (
              <React.Fragment key={key}>
                {!!folder && (
                  <Pressable
                    accessibilityRole="button"
                    accessibilityState={{ expanded: !folded[key] }}
                    android_ripple={{ color: colors.line }}
                    style={[styles.folder, s.divider]}
                    onPress={() => toggle(key)}
                  >
                    <Turn open={!folded[key]}>
                      <Icon name="right" color={colors.muted} size={14} />
                    </Turn>
                    <Text style={[s.label, s.grow, { color: colors.muted }]}>
                      {folder}
                    </Text>
                  </Pressable>
                )}
                {!(folder && folded[key]) &&
                  items.map(sessionRow)}
              </React.Fragment>
            );
          })
        ) : loadMore ? null : (
          <Text style={[s.secondary, s.divider, styles.none]}>
            {device.updateRequired
              ? deviceUpdateInstructions(device.role, product)
              : device.tasksPending
              ? 'Loading shared sessions…'
              : device.online
              ? noSessions
              : 'Shared sessions appear when this device is online.'}
          </Text>
        ))}
      {expanded && loadMore && (
        <View style={[s.divider, styles.moreSessions]}>
          <Button title={loadingMore ? 'Loading…' : 'Show earlier sessions'} link
            disabled={loadingMore} onPress={showEarlier} />
          {moreError && <Text accessibilityRole="alert" style={s.secondary}>Couldn’t load earlier sessions. Try again.</Text>}
        </View>
      )}
      {expanded && server && device.updateRequired && (
        <Text
          accessibilityRole="link"
          style={[s.secondary, styles.none, { color: colors.accent }]}
          onPress={() => Linking.openURL(product.serverLink).catch(() => undefined)}
        >
          {product.serverLabel}
        </Text>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  moreSessions: { paddingHorizontal: 12, paddingVertical: 6 },
  heading: { gap: 5, marginBottom: 3 },
  group: { borderRadius: 14 },
  groupHead: { paddingVertical: 14, paddingHorizontal: 16 },
  searchLine: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  order: { minHeight: 46, flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 12, borderRadius: 12, borderWidth: 1 },
  find: { flexDirection: 'row', minHeight: 46, alignItems: 'center', gap: 6, paddingHorizontal: 13, borderWidth: 1, borderRadius: 12 },
  search: { minHeight: 44, padding: 0 },
  usage: { borderRadius: 12 },
  usageHeading: {
    minHeight: 48,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 7,
    paddingHorizontal: 13,
  },
  usageTitle: { fontSize: 14 },
  usageGroup: { paddingHorizontal: 13, paddingBottom: 4 },
  usageHost: { paddingTop: 11, paddingBottom: 5 },
  usageNote: { paddingBottom: 8 },
  usageProblem: { alignItems: 'flex-start', gap: 6, paddingBottom: 8 },
  usageAgent: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    gap: 8,
    paddingVertical: 9,
  },
  usageLine: {
    minHeight: 25,
    flexDirection: 'row',
    flexWrap: 'wrap',
    alignItems: 'center',
    justifyContent: 'space-between',
    columnGap: 9,
    rowGap: 3,
  },
  usageValue: { flexShrink: 1, marginLeft: 'auto' },
  limits: {
    minHeight: 48,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    // Room around the words for the touch ripple.
    paddingHorizontal: 8,
  },
  // The room is taken back outside, so the words stay where they were.
  limitsFrame: { alignSelf: 'flex-start', marginHorizontal: -8 },
  limitRows: { paddingBottom: 5 },
  filters: {
    flexDirection: 'row',
    alignItems: 'center',
    flexWrap: 'wrap',
    gap: 7,
    marginBottom: 7,
  },
  filter: {
    minHeight: 48,
    justifyContent: 'center',
    borderWidth: 1,
    borderRadius: 24,
    paddingHorizontal: 15,
  },
  filterCompact: { paddingHorizontal: 9 },
  amount: { opacity: 0.8 },
  columns: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    gap: 18,
    marginBottom: 4,
  },
  empty: { alignItems: 'center', paddingVertical: 26, gap: 10 },
  deviceHead: {
    minHeight: 73,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 12,
    padding: 15,
  },
  deviceIcon: {
    width: 39,
    height: 39,
    borderRadius: 12,
    alignItems: 'center',
    justifyContent: 'center',
  },
  deviceMeta: { gap: 6, marginTop: 3 },
  dot: { width: 6, height: 6, borderRadius: 3 },
  dotOff: { borderWidth: 1 },
  folder: {
    minHeight: 48,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    paddingHorizontal: 14,
    paddingVertical: 5,
  },
  row: {
    minHeight: 65,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    paddingHorizontal: 15,
    paddingVertical: 11,
  },
  sideCompact: { paddingHorizontal: 11 },
  rowCompact: { gap: 8 },
  titleCompact: { fontSize: 14 },
  sub: { marginTop: 3 },
  stackedStatus: { alignSelf: 'flex-start', marginTop: 5 },
  none: { padding: 15 },
});
