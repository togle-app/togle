import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  BackHandler,
  Keyboard,
  Linking,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from 'react-native';
import { DEV_GUIDE } from '../../src/shared/product';
import { account } from './account';
import { config } from './config.generated';
import { Appear } from './motion';
import {
  Block,
  Button,
  ErrorMessage,
  useGutter,
  useInsets,
  useKeyboardSpace,
  useTheme,
} from './ui';

/**
 * What to tell a person when sending or checking the code failed. The account service words its errors for developers
 * ("Token has expired or is invalid"), so its code and status are read and the sentence is ours.
 */
export function signInProblem(failure: unknown, action: 'send' | 'verify') {
  const problem = (failure ?? {}) as {
    code?: unknown;
    status?: unknown;
    name?: unknown;
    message?: unknown;
  };
  const code = typeof problem.code === 'string' ? problem.code : '';
  const said =
    typeof problem.message === 'string' ? problem.message.toLowerCase() : '';
  if (problem.status === 429 || code.startsWith('over_'))
    return 'Wait a minute, then ask for a new code.';
  if (
    problem.name === 'AuthRetryableFetchError' ||
    problem.status === 0 ||
    said.includes('network request failed')
  )
    return 'Could not reach Togle. Check your connection and try again.';
  if (action === 'verify') {
    return code === 'otp_expired' || problem.status === 403
      ? 'That code is wrong or has expired. Check it, or ask for a new one.'
      : 'Sign-in did not finish. Try again.';
  }
  return code === 'email_address_invalid' || code === 'validation_failed'
    ? 'Check the email address and try again.'
    : 'Could not send the code. Try again.';
}

export function SignIn() {
  const { s, colors } = useTheme();
  const gutter = useGutter();
  const insets = useInsets();
  const keyboard = useKeyboardSpace();
  const { width, height } = useWindowDimensions();
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState<'send' | 'verify'>();
  const submitting = useRef<'send' | 'verify' | undefined>(undefined);
  const attempt = useRef(0);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  // The first page is simply there. The step to the code's page, and back, is a short movement.
  const stepped = useRef(false);
  useEffect(() => {
    stepped.current = true;
  }, []);
  const address = email.trim();
  const development = config.channel === 'dev';
  const needsSetup = development && !account;
  const devMailbox = config.accountUrl === 'http://127.0.0.1:55431';
  function heading() {
    if (needsSetup) return 'Set up Togle Dev';
    if (sent) return devMailbox ? 'Check your Dev mailbox' : 'Check your email';
    return development ? 'Sign in to Togle Dev' : 'Sign in to your Togle account';
  }

  function instructions() {
    if (needsSetup) {
      return 'To sign in, configure a local or team Dev account service on your computer, then rebuild this app.';
    }
    if (sent) {
      if (devMailbox) return 'Find your code at http://127.0.0.1:55434 on your computer. After signing in, open Agents to pair this phone.';
      return busy === 'send'
        ? 'Requesting a code for ' + address + '…'
        : 'Enter the sign-in code sent to ' + address + '.';
    }
    if (devMailbox) return 'Use the same test email on all Dev devices. Your code goes to the Dev mailbox on your computer.';
    if (development) return 'Use the same test email on all Dev devices. After signing in, open Agents to pair this phone.';
    return 'Use your computer’s Togle account. With Togle Pro, you can pair this phone to see your agents.';
  }

  // The card sits a little down the page and takes more room inside on a tablet.
  const card = {
    marginTop: Math.round(Math.min(70, Math.max(8, height * 0.06))),
    padding: Math.round(Math.min(36, Math.max(20, width / 20))),
  };

  const changeAddress = useCallback(() => {
    if (submitting.current === 'verify') return;
    ++attempt.current;
    submitting.current = undefined;
    setBusy(undefined);
    setSent(false);
    setCode('');
    setError('');
    setNote('');
  }, []);

  useEffect(() => {
    if (!sent) return;
    const subscription = BackHandler.addEventListener(
      'hardwareBackPress',
      () => {
        changeAddress();
        return true;
      },
    );
    return () => subscription.remove();
  }, [sent, changeAddress]);

  async function run(action: 'send' | 'verify') {
    if (!account || submitting.current) return;
    if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(address)) {
      setError('Enter an email address, like you@example.com.');
      return;
    }
    if (action === 'verify' && code.length < 6) {
      setError('Enter the full code from your email.');
      return;
    }
    const id = ++attempt.current;
    submitting.current = action;
    setBusy(action);
    setError('');
    setNote('');
    if (action === 'send' && !sent) {
      setCode('');
      setSent(true);
    }
    try {
      const result =
        action === 'send'
          ? await account.auth.signInWithOtp({ email: address })
          : await account.auth.verifyOtp({
              email: address,
              token: code,
              type: 'email',
            });
      if (attempt.current !== id) return;
      if (result.error) throw result.error;
      if (action === 'send') {
        // Asked for again from the code's page: say that it worked, the page stays the same.
        if (sent) setNote('A new code is on its way.');
      } else Keyboard.dismiss();
    } catch (failure) {
      if (attempt.current === id) {
        if (action === 'send' && !sent) setSent(false);
        setError(signInProblem(failure, action));
      }
    } finally {
      if (attempt.current === id) {
        submitting.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return (
    <View
      ref={keyboard.ref}
      onLayout={keyboard.onLayout}
      style={[s.fill, { paddingBottom: keyboard.space }]}
    >
      <ScrollView
        contentContainerStyle={[
          s.page,
          styles.form,
          {
            paddingHorizontal: gutter,
            paddingBottom: 26 + insets.bottom,
            maxWidth: 460 + 2 * gutter,
          },
        ]}
        keyboardShouldPersistTaps="handled"
      >
        <Block style={card}>
          {/* The card stays where it is. What it holds changes with a short movement when a code is on its way. */}
          <Appear
            key={sent ? 'code' : 'email'}
            on={stepped.current}
            style={styles.card}
          >
            <Text accessibilityRole="header" style={[s.h1, styles.heading]}>
              {heading()}
            </Text>
            <Text style={s.secondary}>{instructions()}</Text>
            {account ? (
              <View style={styles.fields}>
                <View style={styles.field}>
                  <Text style={s.label}>{sent ? 'Code' : 'Email'}</Text>
                  {sent ? (
                    <TextInput
                      accessibilityLabel="Code from the email"
                      testID="account-code"
                      autoFocus
                      autoComplete="one-time-code"
                      keyboardType="number-pad"
                      maxLength={10}
                      onChangeText={value => {
                        setCode(value.replace(/\D/g, ''));
                        setError('');
                      }}
                      editable={busy !== 'verify'}
                      style={s.field}
                      value={code}
                      returnKeyType="go"
                      onSubmitEditing={() => run('verify')}
                    />
                  ) : (
                    <TextInput
                      accessibilityLabel="Email address"
                      testID="account-email"
                      autoCapitalize="none"
                      autoCorrect={false}
                      autoComplete="email"
                      keyboardType="email-address"
                      placeholder="you@example.com"
                      placeholderTextColor={colors.muted}
                      maxLength={254}
                      editable={!busy}
                      onChangeText={value => {
                        setEmail(value);
                        setError('');
                      }}
                      style={s.field}
                      value={email}
                      returnKeyType="go"
                      onSubmitEditing={() => run('send')}
                    />
                  )}
                </View>
                <ErrorMessage message={error} />
                {!!note && (
                  <Text accessibilityLiveRegion="polite" style={s.secondary}>
                    {note}
                  </Text>
                )}
                <Button
                  title={
                    busy === 'verify'
                      ? 'Signing in…'
                      : sent
                      ? 'Sign in'
                      : busy === 'send'
                      ? 'Sending code…'
                      : 'Email me a code'
                  }
                  primary
                  disabled={!!busy || !(sent ? code : address)}
                  onPress={() => run(sent ? 'verify' : 'send')}
                />
                {sent && (
                  <View style={[s.actions, styles.links]}>
                    <Button
                      title={busy === 'send' ? 'Sending code…' : 'Resend code'}
                      link
                      disabled={!!busy}
                      onPress={() => run('send')}
                    />
                    <Button
                      title="Use another address"
                      link
                      disabled={busy === 'verify'}
                      onPress={changeAddress}
                    />
                  </View>
                )}
              </View>
            ) : needsSetup ? (
              <>
                <Button
                  title="Open setup guide"
                  primary
                  onPress={() =>
                    Linking.openURL(DEV_GUIDE + '#first-run').catch(() =>
                      setError('Open docs/development.md in your Togle checkout.'),
                    )
                  }
                />
                <ErrorMessage message={error} />
              </>
            ) : (
              <Text style={s.secondary}>
                Togle account sign-in is unavailable in this build.
              </Text>
            )}
          </Appear>
        </Block>
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  form: { alignSelf: 'center', width: '100%' },
  card: { gap: 20 },
  heading: { fontSize: 30, letterSpacing: -1.35 },
  fields: { gap: 14 },
  field: { gap: 7 },
  links: { justifyContent: 'center' },
});
