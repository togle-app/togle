import { globalAgent as httpAgent, request as httpRequest } from 'node:http'
import { globalAgent as httpsAgent, request as httpsRequest } from 'node:https'
import { Readable } from 'node:stream'
import type { RelayPost } from '@shared/cloudflare-client'

export const relayAgent = (url: string) => url.startsWith('https:') || url.startsWith('wss:') ? httpsAgent : httpAgent

/** Use the same HTTP/1.1 connection pool as the WebSocket upgrade that follows admission. */
export const nodeRelayPost: RelayPost = (url, { method, headers, body, signal }) => new Promise((resolve, reject) => {
  const request = url.startsWith('https:') ? httpsRequest : httpRequest
  const reply = request(url, {
    agent: relayAgent(url), method, signal,
    headers: { ...headers, 'Accept-Encoding': 'identity', 'Content-Length': Buffer.byteLength(body) }
  }, response => {
    const status = response.statusCode ?? 502
    if (status >= 300 && status < 400) {
      response.destroy()
      reject(new Error('The relay redirected the admission request.'))
      return
    }
    try {
      const responseHeaders = new Headers()
      for (const [name, value] of Object.entries(response.headers)) {
        if (typeof value === 'string') responseHeaders.set(name, value)
        else if (value) for (const item of value) responseHeaders.append(name, item)
      }
      const stream = status === 204 || status === 205 ? null : Readable.toWeb(response) as ReadableStream<Uint8Array>
      if (!stream) response.resume()
      resolve(new Response(stream, { status, headers: responseHeaders }))
    } catch (error) {
      response.destroy()
      reject(error)
    }
  })
  reply.once('error', reject)
  reply.end(body)
})
