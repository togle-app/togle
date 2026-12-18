import { createHash, createPrivateKey, randomUUID, X509Certificate } from 'node:crypto';
import { mkdir, readFile, realpath, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { sign } from '../../scripts/release-key.mjs';
import channels from '../../scripts/channels.cjs';
import config from '../updates/config.json' with { type: 'json' };
import { signedManifestPart } from '../updates/protocol.mjs';

export async function prepareUpdate({ platform, channel, exportDir, output, signingKey }) {
  if (platform !== 'android' && platform !== 'ios') throw new Error('Choose android or ios.');
  const runtimes = config[platform];
  if (!Object.hasOwn(runtimes, channel)) throw new Error('Choose beta or production.');
  const root = await realpath(exportDir);
  const { fileMetadata } = JSON.parse(await readFile(path.join(root, 'metadata.json'), 'utf8'));
  const platformExport = fileMetadata?.[platform];
  if (!platformExport?.bundle || !Array.isArray(platformExport.assets)) {
    throw new Error(`Export the ${platform} bundle first.`);
  }
  await mkdir(output, { recursive: true });

  async function writeAsset(relative, extension, isLaunchAsset = false) {
    if (!/^[a-z0-9]+$/i.test(extension)) throw new Error('Invalid Expo asset extension.');
    const exportedPath = relative.replaceAll('\\', '/');
    const source = await realpath(path.resolve(root, exportedPath));
    const inside = path.relative(root, source);
    if (inside === '..' || inside.startsWith(`..${path.sep}`) || path.isAbsolute(inside)) {
      throw new Error('Expo assets must be inside the export directory.');
    }
    const bytes = await readFile(source);
    const hash = createHash('sha256').update(bytes).digest();
    const name = `ota-${hash.toString('hex')}.${extension}`;
    await writeFile(path.join(output, name), bytes);
    return {
      key: isLaunchAsset ? hash.toString('hex') : path.posix.basename(exportedPath),
      hash: hash.toString('base64url'),
      contentType: 'application/octet-stream',
      url: new URL(name, config.assets).href,
    };
  }

  const launch = await writeAsset(platformExport.bundle, path.extname(platformExport.bundle).slice(1), true);
  const assets = await Promise.all(platformExport.assets.map(async asset => ({
    ...await writeAsset(asset.path, asset.ext),
    fileExtension: `.${asset.ext}`,
  })));
  const runtimeVersion = runtimes[channel];
  const manifest = JSON.stringify({
    id: randomUUID(),
    createdAt: new Date().toISOString(),
    runtimeVersion,
    launchAsset: { ...launch, contentType: 'application/javascript' },
    assets,
    metadata: { channel },
    extra: {},
  });
  const filename = path.join(output, `${runtimeVersion}.multipart`);
  await writeFile(filename, signedManifestPart(manifest, sign(signingKey, Buffer.from(manifest))));
  return filename;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [channel, exportDir, output, platform = 'android'] = process.argv.slice(2);
  const keyFile = process.env.TOGLE_UPDATE_SIGNING_KEY_FILE;
  if (!channel || !exportDir || !output || !keyFile) {
    throw new Error('Set TOGLE_UPDATE_SIGNING_KEY_FILE and run npm run update:prepare -- <beta|production> <expo-export> <output> [android|ios].');
  }
  const branch = channels.currentBranch();
  if (branch && (channel === 'beta' ? branch !== 'beta' : channel !== 'production' || branch !== 'main')) {
    throw new Error('Prepare signed Togle Beta updates on beta and Togle production updates on main.');
  }
  const cert = new X509Certificate(await readFile(new URL('../updates/certificate.pem', import.meta.url)));
  const key = createPrivateKey(await readFile(keyFile));
  if (!cert.checkPrivateKey(key)) throw new Error('The signing key does not match the certificate pinned in Togle.');
  const now = Date.now();
  if (now < Date.parse(cert.validFrom) || now >= Date.parse(cert.validTo)) throw new Error('The pinned update certificate is outside its validity period.');
  console.log('Prepared signed update', await prepareUpdate({ platform, channel, exportDir, output, signingKey: key }));
}
