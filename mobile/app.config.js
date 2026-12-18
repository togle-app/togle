// Android and iOS already shipped the Beta as app.togle.mobile. Preserve its identity.
module.exports = ({ config }) => {
  const dev = process.env.TOGLE_RELEASE_CHANNEL === 'dev';
  const production = !dev && process.env.TOGLE_MOBILE_UPDATE_CHANNEL === 'production';
  const id = dev ? 'app.togle.mobile.dev' : production ? 'app.togle.mobile.production' : 'app.togle.mobile';
  return {
    ...config,
    name: dev ? 'Togle Dev' : production ? 'Togle' : 'Togle Beta',
    android: { ...config.android, package: id },
    ios: { ...config.ios, bundleIdentifier: id },
    updates: dev ? { enabled: false } : config.updates,
  };
};
