import React from 'react';
import { profileAgent } from '../../src/shared/agent-account';
import { remoteDeliveryLabel } from '../../src/shared/chat-delivery';
import { Image, StyleSheet, Text, View } from 'react-native';
import { Pop } from './motion';
import type { PhoneReceipt } from './phone-report';
import { useTheme } from './ui';

const icons = {
  search: require('../assets/icons/search.png'),
  inbox: require('../assets/icons/inbox.png'),
  email: require('../assets/icons/email.png'),
  jira: require('../assets/icons/jira.png'),
  slack: require('../assets/icons/slack.png'),
  quote: require('../assets/icons/quote.png'),
  geniList: require('../assets/icons/geniList.png'),
  geniWave: require('../assets/icons/geniWave.png'),
  geniUsage: require('../assets/icons/geniUsage.png'),
  geniPause: require('../assets/icons/geniPause.png'),
  geniExternal: require('../assets/icons/geniExternal.png'),
  geniChat: require('../assets/icons/geniChat.png'),
  wrench: require('../assets/icons/wrench.png'),
  pause: require('../assets/icons/pause.png'),
  play: require('../assets/icons/play.png'),
  calendar: require('../assets/icons/calendar.png'),
  slash: require('../assets/icons/slash.png'),
  arrowUp: require('../assets/icons/arrowUp.png'),
  copy: require('../assets/icons/copy.png'),
  refresh: require('../assets/icons/refresh.png'),
  plus: require('../assets/icons/plus.png'),
  sparkle: require('../assets/icons/sparkle.png'),
  alert: require('../assets/icons/alert.png'),
  history: require('../assets/icons/history.png'),
  stop: require('../assets/icons/stop.png'),
  link: require('../assets/icons/link.png'),
  close: require('../assets/icons/close.png'),
  todo: require('../assets/icons/todo.png'),
  agents: require('../assets/icons/agents.png'),
  bot: require('../assets/icons/bot.png'),
  laptop: require('../assets/icons/laptop.png'),
  server: require('../assets/icons/server.png'),
  left: require('../assets/icons/left.png'),
  right: require('../assets/icons/right.png'),
  down: require('../assets/icons/down.png'),
  more: require('../assets/icons/more.png'),
  check: require('../assets/icons/check.png'),
  doubleCheck: require('../assets/icons/check-double.png'),
  usage: require('../assets/icons/usage.png'),
  clock: require('../assets/icons/clock.png'),
  lock: require('../assets/icons/lock.png'),
  send: require('../assets/icons/send.png'),
};

const agents = {
  codex: { name: 'Codex', image: require('../assets/icons/codex.png') },
  claudecode: {
    name: 'Claude Code',
    image: require('../assets/icons/claude.png'),
  },
  githubcopilot: {
    name: 'GitHub Copilot',
    image: require('../assets/icons/github-copilot.png'),
  },
  hermes: { name: 'Hermes', image: require('../assets/icons/hermes.png') },
  cline: { name: 'Cline', image: require('../assets/icons/cline.png') },
};

function agentKey(agent: string) {
  const id = agent.toLowerCase().replace(/[^a-z0-9]/g, '');
  if (id === 'claude') return 'claudecode';
  if (id === 'copilot' || id === 'githubcopilotcli') return 'githubcopilot';
  if (id === 'hermesagent') return 'hermes';
  return id;
}

function provider(agent: string) {
  const id = agentKey(agent);
  return Object.hasOwn(agents, id)
    ? agents[id as keyof typeof agents]
    : undefined;
}

/** Keep the full profile label. Only the icon inherits the underlying CLI. */
export function agentIconName(agent: string, runner?: string) {
  const cli = runner && profileAgent(runner).replace(/^(codex|claude)[-_ ]account[-_ ]?\d+$/i, '$1');
  if (cli && provider(cli)) return cli;
  const base = agent.split(/\s+·\s+|[-_ ]account[-_ ]?\d+$/i, 1)[0];
  return provider(base) ? base : agent;
}

export function agentName(agent: string) {
  return provider(agent)?.name ?? agent;
}

export function Icon({
  name,
  color,
  size = 20,
}: {
  name: keyof typeof icons;
  color: string;
  size?: number;
}) {
  return (
    <Image
      source={icons[name]}
      accessible={false}
      style={{ width: size, height: size, tintColor: color }}
    />
  );
}

const deliveryMarks = { sending: 'clock', sent: 'check', delivered: 'doubleCheck' } as const;

export function DeliveryTicks({ state }: { state: PhoneReceipt | 'sending' }) {
  const { colors } = useTheme();
  const icon = deliveryMarks[state];
  const label = remoteDeliveryLabel[state];
  return (
    <View
      accessible
      accessibilityRole="image"
      accessibilityLabel={label}
      accessibilityLiveRegion="polite"
    >
      {/* A clock that becomes a tick, a tick that becomes two: a small bounce says that something arrived. */}
      <Pop mark={state}>
        <Icon
          name={icon}
          color={state === 'delivered' ? colors.accent : colors.muted}
          size={16}
        />
      </Pop>
    </View>
  );
}

/** An agent's mark in its grey tile, or bare beside the agent's name. */
export function AgentMark({
  agent,
  runner,
  size = 31,
  bare,
}: {
  agent: string;
  runner?: string;
  size?: number;
  bare?: boolean;
}) {
  const { colors, s } = useTheme();
  const mark = provider(agentIconName(agent, runner));
  const drawn = Math.round(size * (bare ? 0.9 : 0.64));
  return (
    <View
      style={[
        styles.mark,
        { width: size, height: size },
        !bare && {
          backgroundColor: colors.raised,
          borderRadius: Math.round(size * 0.28),
        },
      ]}
    >
      {mark ? (
        <Image
          source={mark.image}
          accessible={false}
          style={{ width: drawn, height: drawn, tintColor: colors.ink }}
        />
      ) : (
        <Text style={bare ? s.small : s.label}>
          {agent.trim().charAt(0).toUpperCase()}
        </Text>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  mark: { alignItems: 'center', justifyContent: 'center' },
});
