import { config } from './config.generated';

// The same name appears in the launcher and inside the app when builds are installed together.
export function appName() {
  if (config.channel === 'dev') return 'Togle Dev';
  if (config.channel === 'beta') return 'Togle Beta';
  return 'Togle';
}
