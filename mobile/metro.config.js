const fs = require('node:fs');
const path = require('node:path');
const { getDefaultConfig } = require('expo/metro-config');

const config = getDefaultConfig(__dirname);
config.watchFolders.push(path.resolve(__dirname, '../src/shared'));
// Shared rendering code also runs in phone-only builds with no desktop node_modules.
config.resolver.nodeModulesPaths = [...(config.resolver.nodeModulesPaths ?? []), path.resolve(__dirname, 'node_modules')];
// A Dev bundle must never fall back to the last Beta account or relay configuration.
const standaloneDev = process.env.TOGLE_DEV_BUNDLE === '1' || process.env.TOGLE_RELEASE_CHANNEL === 'dev';
const resolveRequest = config.resolver.resolveRequest;
config.resolver.resolveRequest = (context, name, platform) => {
  if ((name === './config.generated' || name === './device-client') &&
      path.dirname(context.originModulePath) === path.join(__dirname, 'src')) {
    const dev = standaloneDev || context.dev;
    const folder = path.join(__dirname, dev ? 'dev-generated' : 'src');
    const expected = dev ? 'dev' : process.env.TOGLE_MOBILE_UPDATE_CHANNEL ?? 'beta';
    const settings = fs.readFileSync(path.join(folder, 'config.generated.ts'), 'utf8');
    if (!settings.includes('"channel":"' + expected + '"')) {
      throw new Error('Mobile settings changed. Run npm run ' + (dev ? 'configure:dev' : 'configure') + ' in mobile for ' + expected + '.');
    }
    const file = name === './config.generated' ? 'config.generated.ts' : 'device-client.js';
    return { type: 'sourceFile', filePath: path.join(folder, file) };
  }
  return (resolveRequest ?? context.resolveRequest)(context, name, platform);
};
module.exports = config;
