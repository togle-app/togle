export const boundary = 'togle-expo-update';
export const responseHeaders = {
  'expo-protocol-version': '1',
  'expo-sfv-version': '0',
  'cache-control': 'private, max-age=0',
};
export const contentType = `multipart/mixed; boundary=${boundary}`;

export function signedManifestPart(manifest, signature) {
  return [
    `--${boundary}`,
    'Content-Disposition: form-data; name="manifest"',
    'Content-Type: application/expo+json',
    // Expo's Android SDK reads sig as a structured field string containing base64.
    `Expo-Signature: sig="${signature.toString('base64')}", keyid="root", alg="rsa-v1_5-sha256"`,
    '',
    manifest,
    `--${boundary}--`,
    '',
  ].join('\r\n');
}
