import React, { useEffect, useState } from 'react';
import { AppState, DeviceEventEmitter, NativeModules, Platform, StyleSheet, Switch, Text, View } from 'react-native';
import { AndroidUpdates, type AndroidUpdateBridge, type AndroidUpdateState } from './android-updates';
import { config } from './config.generated';
import { Button, useTheme } from './ui';

const bridge = Platform.OS === 'android' ? NativeModules.TogleUpdates as AndroidUpdateBridge | undefined : undefined;

export function useAndroidUpdates() {
  const [state, setState] = useState<AndroidUpdateState>();
  const [updates] = useState(() => bridge?.supported && config.releaseKey ? new AndroidUpdates(bridge, config.releaseKey, setState) : undefined);
  useEffect(() => {
    if (!updates) return;
    const progress = DeviceEventEmitter.addListener('TogleUpdateProgress', event => updates.progress(event.tag, event.received, event.total));
    const app = AppState.addEventListener('change', value => { if (value === 'active') updates.checkIfDue(); });
    const timer = setInterval(() => { if (AppState.currentState === 'active') updates.checkIfDue(); }, 60_000);
    updates.start();
    return () => { progress.remove(); app.remove(); clearInterval(timer); };
  }, [updates]);
  return updates ? { updates, state: state ?? updates.status() } : undefined;
}

export function UpdateSettings({ updates, state }: { updates: AndroidUpdates; state: AndroidUpdateState }) {
  const { s, colors } = useTheme();
  const percent = state.progress ? Math.round(state.progress.received / state.progress.total * 100) : 0;
  const version = state.tag?.slice(1);
  const status = state.phase === 'checking' ? 'Checking for updates…' : state.phase === 'downloading' ? `Downloading ${version}… ${percent}%`
    : state.phase === 'ready' ? `${version} is ready to install.` : state.phase === 'available' ? `${version} is available.`
      : state.phase === 'failed' ? 'Update check failed.' : 'You’re up to date.';
  return (
    <>
      <Text accessibilityRole="header" style={s.h2}>Updates</Text>
      <Text style={s.secondary}>Installed version {state.current}</Text>
      <View style={styles.setting}>
        <Text style={s.text}>Download updates automatically</Text>
        <Switch value={state.automatic} onValueChange={on => { updates.automatic(on); }} accessibilityLabel="Download updates automatically" />
      </View>
      <Text style={s.secondary} accessibilityLiveRegion="polite">{status}</Text>
      {state.phase === 'downloading' ? (
        <View accessibilityRole="progressbar" accessibilityLabel="Update download" accessibilityValue={{ min: 0, max: 100, now: percent }}
          style={[styles.track, { backgroundColor: colors.line }]}>
          <View style={[styles.bar, { width: `${percent}%`, backgroundColor: colors.accent }]} />
        </View>
      ) : null}
      {state.message ? <Text style={s.secondary} accessibilityLiveRegion="polite">{state.message}</Text> : null}
      {state.phase === 'available' ? <Button title="Download update" primary onPress={() => { updates.download(); }} /> : null}
      {state.phase === 'ready' ? <Button title="Install update" primary onPress={() => { updates.install(); }} /> : null}
      <Button title="Check for updates" link disabled={state.phase === 'checking' || state.phase === 'downloading'} onPress={() => { updates.check(); }} />
    </>
  );
}

const styles = StyleSheet.create({
  setting: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 8 },
  track: { height: 6, borderRadius: 3, overflow: 'hidden' },
  bar: { height: 6 },
});
