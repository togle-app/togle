import config from './config.json' with { type: 'json' };
import { contentType, responseHeaders } from './protocol.mjs';

const platformsByRuntime = new Map(['android', 'ios'].flatMap(platform =>
  [...Object.values(config[platform]), ...config.previousRuntimes[platform]].map(runtime => [runtime, platform])));

export default {
  async fetch(request) {
    const { pathname } = new URL(request.url);
    const runtime = pathname.startsWith('/updates/') ? pathname.slice('/updates/'.length) : '';
    const platform = platformsByRuntime.get(runtime);
    if (!platform) return new Response(null, { status: 404 });
    if (request.method !== 'GET') {
      return new Response(null, { status: 405, headers: { allow: 'GET' } });
    }

    const headers = request.headers;
    if (headers.get('expo-protocol-version') !== '1' || headers.get('expo-platform') !== platform ||
        headers.get('expo-runtime-version') !== runtime || !headers.has('expo-expect-signature') ||
        !/(?:multipart\/mixed|\*\/\*)/i.test(headers.get('accept') ?? '')) {
      return new Response(null, { status: 406, headers: responseHeaders });
    }

    try {
      const upstream = await fetch(new URL(`${runtime}.multipart`, config.assets), {
        signal: AbortSignal.timeout(5000),
        cf: { cacheEverything: true, cacheTtlByStatus: { '200-299': 30, '404': 30, '500-599': 0 } },
      });
      if (upstream.status === 404) return new Response(null, { status: 204, headers: responseHeaders });
      if (upstream.ok) {
        return new Response(upstream.body, { headers: { ...responseHeaders, 'content-type': contentType } });
      }
      console.error(JSON.stringify({ event: 'mobile_update_origin_error', status: upstream.status }));
    } catch {
      console.error(JSON.stringify({ event: 'mobile_update_origin_unavailable' }));
    }
    return new Response(null, { status: 503, headers: responseHeaders });
  },
};
