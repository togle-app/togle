import React, { useEffect, useRef, useState } from 'react';
import { ActivityIndicator, AppState, Linking, Modal, StyleSheet, Text, View } from 'react-native';
import { CameraView, useCameraPermissions, type BarcodeScanningResult } from 'expo-camera';
import { readPhoneInvitation } from '../../src/shared/reach-invitation';
import { isAppVisible } from './refresh';
import { Button, ErrorMessage, useInsets, useTheme } from './ui';

const qrOnly = { barcodeTypes: ['qr'] as ['qr'] };

export function PairingScanner({ cloudflareOnly, onRead, onClose, onPaste }: {
  cloudflareOnly: boolean;
  onRead(invitation: string): void;
  onClose(): void;
  onPaste(): void;
}) {
  const { colors, s } = useTheme();
  const insets = useInsets();
  const [permission, requestPermission, getPermission] = useCameraPermissions();
  const [active, setActive] = useState(isAppVisible);
  const [unavailable, setUnavailable] = useState(false);
  const [problem, setProblem] = useState('');
  const opened = useRef(false);
  const read = useRef(false);

  useEffect(() => {
    if (permission?.status !== 'undetermined' || opened.current) return;
    opened.current = true;
    requestPermission().catch(() => setUnavailable(true));
  }, [permission?.status, requestPermission]);

  useEffect(() => {
    const listener = AppState.addEventListener('change', state => {
      setActive(state === 'active');
      if (state === 'active') getPermission().catch(() => setUnavailable(true));
    });
    return () => listener?.remove();
  }, [getPermission]);

  function scanned({ data }: BarcodeScanningResult) {
    if (read.current) return;
    if (!readPhoneInvitation(data, cloudflareOnly)) {
      setProblem('Scan the pairing invitation shown in Togle.');
      return;
    }
    read.current = true;
    onRead(data);
  }

  return (
    <Modal onRequestClose={onClose}>
      <View style={[styles.page, { backgroundColor: colors.bg, paddingTop: insets.top + 12, paddingBottom: insets.bottom + 12 }]}>
        <View style={styles.row}>
          <Text accessibilityRole="header" style={[s.h2, s.grow]}>Scan pairing QR code</Text>
          <Button title="Cancel" link onPress={onClose} />
        </View>
        {unavailable ? (
          <ErrorMessage message="The camera is unavailable. Paste the invitation to continue." />
        ) : !permission ? (
          <ActivityIndicator color={colors.accent} accessibilityLabel="Opening camera" />
        ) : !permission.granted ? (
          <View style={styles.permission}>
            <Text style={s.text}>Allow camera access to scan an invitation.</Text>
            {permission.canAskAgain ? (
              <Button title="Allow camera" onPress={() => {
                requestPermission().catch(() => setUnavailable(true));
              }} />
            ) : (
              <Button title="Open settings" onPress={() => {
                Linking.openSettings().catch(() => setUnavailable(true));
              }} />
            )}
          </View>
        ) : (
          <View style={s.grow}>
            <Text style={s.secondary}>Point the camera at the invitation shown in Togle.</Text>
            {active && <CameraView
              style={[s.grow, styles.preview]}
              facing="back"
              barcodeScannerSettings={qrOnly}
              onBarcodeScanned={scanned}
              onMountError={() => setUnavailable(true)}
            />}
            <ErrorMessage message={problem} />
          </View>
        )}
        <Button title="Paste invitation" onPress={onPaste} />
      </View>
    </Modal>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, gap: 12, paddingHorizontal: 16 },
  row: { flexDirection: 'row', alignItems: 'center', gap: 12 },
  permission: { gap: 10 },
  preview: { marginVertical: 8 },
});
