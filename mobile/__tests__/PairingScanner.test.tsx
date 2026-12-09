import React from 'react';
import { CameraView, useCameraPermissions } from 'expo-camera';
import { Linking, Text } from 'react-native';
import Renderer from 'react-test-renderer';
import { PairingScanner } from '../src/PairingScanner';
import { Button } from '../src/ui';

const props = { cloudflareOnly: true, onRead: jest.fn(), onClose: jest.fn(), onPaste: jest.fn() };
const permission = (status: 'undetermined' | 'denied' | 'granted', canAskAgain = true) =>
  ({ status, granted: status === 'granted', canAskAgain, expires: 'never' }) as NonNullable<ReturnType<typeof useCameraPermissions>[0]>;

test('the first scan opens the native permission prompt and reads a Cloudflare QR once', async () => {
  const request = jest.fn().mockResolvedValue(permission('granted'));
  const get = jest.fn().mockResolvedValue(permission('granted'));
  const usePermission = jest.mocked(useCameraPermissions);
  usePermission.mockReturnValue([permission('undetermined'), request, get]);
  const onRead = jest.fn();
  let tree!: Renderer.ReactTestRenderer;
  try {
    await Renderer.act(async () => { tree = Renderer.create(<PairingScanner {...props} onRead={onRead} />); });
    expect(request).toHaveBeenCalledTimes(1);
    expect(tree.root.findAllByType(CameraView)).toHaveLength(0);

    usePermission.mockReturnValue([permission('granted'), request, get]);
    await Renderer.act(async () => tree.update(<PairingScanner {...props} onRead={onRead} />));
    const scan = tree.root.findByType(CameraView).props.onBarcodeScanned;
    const invitation = `togle-pair:v2:${'A'.repeat(220)}.${'B'.repeat(86)}:${'C'.repeat(64)}`;
    await Renderer.act(async () => {
      scan({ data: invitation });
      scan({ data: invitation });
    });
    expect(onRead).toHaveBeenCalledTimes(1);
    expect(onRead).toHaveBeenCalledWith(invitation);
  } finally {
    if (tree) await Renderer.act(() => tree.unmount());
  }
});

test('a blocked camera permission gives settings and paste actions', async () => {
  const request = jest.fn().mockResolvedValue(permission('denied', false));
  jest.mocked(useCameraPermissions).mockReturnValue([permission('denied', false), request, request]);
  const settings = jest.spyOn(Linking, 'openSettings').mockResolvedValue(undefined);
  const paste = jest.fn();
  let tree!: Renderer.ReactTestRenderer;
  try {
    await Renderer.act(async () => { tree = Renderer.create(<PairingScanner {...props} onPaste={paste} />); });
    expect(tree.root.findAllByType(CameraView)).toHaveLength(0);
    expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Allow camera access to scan an invitation.')).toBe(true);
    const press = (title: string) => tree.root.findAllByType(Button).find(node => node.props.title === title)!.props.onPress();
    await Renderer.act(async () => press('Open settings'));
    expect(settings).toHaveBeenCalledTimes(1);
    await Renderer.act(async () => press('Paste invitation'));
    expect(paste).toHaveBeenCalledTimes(1);
    expect(request).not.toHaveBeenCalled();
  } finally {
    settings.mockRestore();
    if (tree) await Renderer.act(() => tree.unmount());
  }
});
