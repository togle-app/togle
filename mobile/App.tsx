import React, { useEffect, useRef, useState } from 'react';
import {
  ActivityIndicator,
  AppState,
  Image,
  Keyboard,
  Pressable,
  StatusBar,
  StyleSheet,
  Text,
  View,
} from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import type { Session } from '@supabase/supabase-js';
import {
  account,
  deviceStore,
  readPlan,
  type Plan,
} from './src/account';
import { Appear, Motion } from './src/motion';
import { SignIn } from './src/SignIn';
import { mobileProduct } from './src/brand';
import { recordedTerminals } from './src/terminal';
import {
  Block,
  Button,
  ErrorMessage,
  Palette,
  Sheet,
  useGutter,
  useInsets,
  useTheme,
} from './src/ui';
import { Workspace } from './src/Workspace';
import { UpdateSettings, useAndroidUpdates } from './src/UpdateSettings';

const logo = require('./assets/togle.png');
// Only a build made to try the terminal has recorded ones. The other builds never run this code.
const TerminalTrial: typeof import('./src/TerminalTrial').TerminalTrial | undefined =
  recordedTerminals && require('./src/TerminalTrial').TerminalTrial;
// The plan the account service gave last time, kept on the phone under the account's name.
const PLAN_KEPT = 'mobile-plan-v2';
const PLAN_LABELS: Record<Plan, string> = {
  free: 'Free',
  trial: 'Togle Pro trial',
  pro: 'Togle Pro',
  beta: 'Pro beta access',
};
// The top and the bottom of the screen are given room by the bar and by the tabs, in their own colour.
const SIDES = ['left', 'right'] as const;
type PlanStatus =
  | { plan: Plan; error?: never }
  | { plan?: never; error: string };

export default function App() {
  return (
    <SafeAreaProvider>
      <Palette>
        <Motion>
          <Togle />
        </Motion>
      </Palette>
    </SafeAreaProvider>
  );
}

function Togle() {
  const { s, colors, isDark } = useTheme();
  const gutter = useGutter();
  const insets = useInsets();
  const [session, setSession] = useState<Session | null | undefined>(undefined);
  const [authError, setAuthError] = useState('');
  const [retry, setRetry] = useState(0);
  const [planRetry, setPlanRetry] = useState(0);
  const [showAccount, setShowAccount] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showTerminal, setShowTerminal] = useState(false);
  const updateSettings = useAndroidUpdates();
  const [signingOut, setSigningOut] = useState(false);
  const [signOutError, setSignOutError] = useState('');
  const userId = session?.user.id;
  const email = session?.user.email;
  const [entitlement, setEntitlement] = useState<{
    user: string;
    status: PlanStatus;
  }>();
  const current =
    entitlement?.user === userId ? entitlement?.status : undefined;

  useEffect(() => {
    if (!account) {
      setSession(null);
      return;
    }
    const client = account;
    let active = true;
    let sessionChanged = false;
    const {
      data: { subscription },
    } = client.auth.onAuthStateChange((event, next) => {
      if (!active || event === 'INITIAL_SESSION') return;
      sessionChanged = true;
      setAuthError('');
      setSession(next);
      if (!next) {
        setShowAccount(false);
        setEntitlement(undefined);
      }
    });
    client.auth.getSession().then(
      ({ data, error }) => {
        if (!active || sessionChanged) return;
        setAuthError(error ? 'Could not restore your account. Try again.' : '');
        setSession(data.session);
      },
      () => {
        if (!active || sessionChanged) return;
        setSession(null);
        setAuthError('Could not open your account. Try again.');
      },
    );
    const refresh = (state: string) => {
      if (state === 'active') client.auth.startAutoRefresh();
      else client.auth.stopAutoRefresh();
    };
    if (AppState.currentState) refresh(AppState.currentState);
    const listener = AppState.addEventListener('change', refresh);
    return () => {
      active = false;
      subscription.unsubscribe();
      listener.remove();
      client.auth.stopAutoRefresh();
    };
  }, [retry]);

  useEffect(() => {
    if (!userId) return;
    let active = true;
    let request = 0;
    let answered = false;
    const store = deviceStore(userId);
    // The app opens at once on the plan it knew last time, and the account service is asked behind it. What a plan
    // allows is decided by Togle's services, not by what the phone remembers.
    store.read<Plan>(PLAN_KEPT).then(
      plan => {
        if (!active || answered) return;
        if (plan === 'free' || plan === 'trial' || plan === 'pro' || plan === 'beta')
          setEntitlement(previous =>
            previous?.user === userId && previous.status.plan
              ? previous
              : { user: userId, status: { plan } },
          );
      },
      () => {},
    );
    const check = () => {
      const revision = ++request;
      const update = (status: PlanStatus) => {
        if (active && revision === request) {
          answered = answered || !!status.plan;
          setEntitlement(previous =>
            status.error && previous?.user === userId && previous.status.plan
              ? previous
              : { user: userId, status },
          );
        }
      };
      readPlan(userId).then(
        plan => {
          if (!active || revision !== request) return;
          update({ plan });
          store.write(PLAN_KEPT, plan).catch(() => {});
        },
        error =>
          update({
            error:
              error instanceof Error
                ? error.message
                : 'Could not check your Togle plan.',
          }),
      );
    };
    check();
    const listener = AppState.addEventListener('change', state => {
      if (state === 'active') check();
    });
    return () => {
      active = false;
      listener.remove();
    };
  }, [userId, planRetry]);

  async function signOut() {
    if (!account || signingOut) return;
    setSigningOut(true);
    setSignOutError('');
    try {
      const result = await account.auth.signOut({ scope: 'local' });
      if (result.error) throw result.error;
      setShowAccount(false);
      setEntitlement(undefined);
    } catch {
      setSignOutError('Could not sign out. Try again.');
    } finally {
      setSigningOut(false);
    }
  }

  const tryAgain = () => {
    setAuthError('');
    setEntitlement(undefined);
    setRetry(value => value + 1);
  };
  const openAccount = () => {
    Keyboard.dismiss();
    setSignOutError('');
    setShowAccount(true);
  };
  const page = [s.page, { paddingHorizontal: gutter }];
  // The first screen after the start is simply there. Signing in or out changes the screen: the next one fades in.
  const settled = useRef(false);
  useEffect(() => {
    if (session !== undefined) settled.current = true;
  }, [session]);

  // Ask Geni supplies its own full-height tab header.
  const header = (
    <View
      style={[
        s.header,
        {
          paddingHorizontal: gutter,
          paddingTop: insets.top,
          minHeight: 60 + insets.top,
        },
      ]}
    >
      <View style={s.topRow}>
        <Image source={logo} style={s.logo} />
        <Text style={s.wordmark} numberOfLines={1}>{mobileProduct().name}</Text>
      </View>
      <View style={styles.headerControls}>
        {TerminalTrial ? <Button title="Terminal" link onPress={() => setShowTerminal(true)} /> : null}
        {updateSettings ? <Button title="Settings" link onPress={() => setShowSettings(true)} /> : null}
        {email && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Togle account"
            accessibilityState={{ expanded: showAccount }}
            onPress={openAccount}
            android_ripple={{
              color: colors.line,
              borderless: true,
              radius: 22,
            }}
            style={styles.account}
          >
            <View style={[styles.avatar, { backgroundColor: colors.tint }]}>
              <Text
                maxFontSizeMultiplier={1.4}
                style={[s.small, { color: colors.accent }]}
              >
                {email.slice(0, 2).toUpperCase()}
              </Text>
            </View>
          </Pressable>
        )}
      </View>
    </View>
  );

  return (
    <SafeAreaView style={s.fill} edges={SIDES}>
      <StatusBar barStyle={isDark ? 'light-content' : 'dark-content'} />
      {session === undefined || authError || !userId || !email ? header : null}
      {session === undefined ? (
        <View style={s.loading}>
          <ActivityIndicator color={colors.accent} accessibilityLabel="Opening your account" />
        </View>
      ) : authError ? (
        <View style={page}>
          <Block>
            <ErrorMessage message={authError} />
            <Button title="Try again" onPress={tryAgain} />
          </Block>
        </View>
      ) : !userId || !email ? (
        <Appear on={settled.current} rise={0} style={s.fill}>
          <SignIn />
        </Appear>
      ) : (
        <>
          <Appear on={settled.current} rise={0} style={s.fill}>
            <Workspace
              key={userId}
              header={header}
              openAccount={openAccount}
              openSettings={updateSettings ? () => setShowSettings(true) : undefined}
              userId={userId}
              email={email}
              plan={current?.plan}
              planError={current?.error}
              onRetryPlan={() => setPlanRetry(value => value + 1)}
            />
          </Appear>
          <Sheet open={showAccount} onClose={() => setShowAccount(false)}>
            <Text accessibilityRole="header" style={s.h2}>
              Togle account
            </Text>
            <View>
              <View style={styles.fact}>
                <Text style={s.subtitle}>Email</Text>
                <Text selectable style={[s.subtitle, s.strong, styles.value]}>
                  {email}
                </Text>
              </View>
              {current?.plan && (
                <View style={[styles.fact, s.divider]}>
                  <Text style={s.subtitle}>Plan</Text>
                  <Text style={[s.subtitle, s.strong, styles.value]}>
                    {PLAN_LABELS[current.plan]}
                  </Text>
                </View>
              )}
            </View>
            <ErrorMessage message={signOutError} />
            <Button
              title={signingOut ? 'Signing out…' : 'Sign out'}
              disabled={signingOut}
              onPress={signOut}
            />
            <Button title="Close" link onPress={() => setShowAccount(false)} />
          </Sheet>
        </>
      )}
      {updateSettings ? (
        <Sheet open={showSettings} onClose={() => setShowSettings(false)}>
          <UpdateSettings {...updateSettings} />
          <Button title="Close" link onPress={() => setShowSettings(false)} />
        </Sheet>
      ) : null}
      {TerminalTrial && showTerminal ? (
        <TerminalTrial onClose={() => setShowTerminal(false)} />
      ) : null}
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  headerControls: { flexDirection: 'row', alignItems: 'center', gap: 4 },
  // A 48 target around the 34 circle of the design.
  account: {
    width: 48,
    height: 48,
    alignItems: 'center',
    justifyContent: 'center',
  },
  avatar: {
    width: 34,
    height: 34,
    borderRadius: 17,
    alignItems: 'center',
    justifyContent: 'center',
  },
  fact: {
    minHeight: 48,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 16,
    paddingVertical: 10,
  },
  value: { flexShrink: 1, textAlign: 'right' },
});
