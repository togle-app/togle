import { createHash, randomUUID } from 'node:crypto'
import { createServer } from 'node:http'
import type { autoUpdater } from 'electron'

type MacUpdater = Pick<typeof autoUpdater, 'checkForUpdates' | 'setFeedURL' | 'on' | 'removeListener'>

/** Give Electron's macOS updater only the verified ZIP and only after a quit has been approved. */
export async function prepareMacUpdate(updater: MacUpdater, data: Buffer, version: string): Promise<void> {
  const route = '/' + randomUUID()
  const archive = route + '/update.zip'
  const sha256 = createHash('sha256').update(data).digest('hex')
  let url: string
  const server = createServer((request, response) => {
    if (request.method !== 'GET') { response.writeHead(405).end(); return }
    if (request.url === route) {
      response.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' })
      response.end(JSON.stringify({ name: version, url: url + archive, size: data.length, sha256 }))
    } else if (request.url === archive) {
      response.writeHead(200, { 'Content-Type': 'application/zip', 'Content-Length': data.length })
      response.end(data)
    } else response.writeHead(404).end()
  })
  try {
    const port = await new Promise<number>((resolve, reject) => {
      server.once('error', reject)
      server.listen(0, '127.0.0.1', () => {
        const address = server.address()
        if (address && typeof address !== 'string') resolve(address.port)
        else reject(new Error('Could not open the local macOS update feed.'))
      })
    })
    url = `http://127.0.0.1:${port}`
    await new Promise<void>((resolve, reject) => {
      const finish = (error?: Error): void => {
        clearTimeout(timeout)
        updater.removeListener('update-downloaded', downloaded)
        updater.removeListener('update-not-available', unavailable)
        updater.removeListener('error', finish)
        if (error) reject(error)
        else resolve()
      }
      const downloaded = (): void => finish()
      const unavailable = (): void => finish(new Error('macOS did not accept this update.'))
      const timeout = setTimeout(() => finish(new Error('macOS did not finish preparing the update.')), 60_000)
      updater.on('update-downloaded', downloaded)
      updater.on('update-not-available', unavailable)
      updater.on('error', finish)
      try {
        updater.setFeedURL({ url: url + route, serverType: 'default' })
        updater.checkForUpdates()
      } catch (error) { finish(error as Error) }
    })
  } finally {
    server.close()
    server.closeAllConnections()
  }
}
