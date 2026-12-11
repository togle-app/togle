import { ATTACHMENT_BYTES, ATTACHMENT_CHUNK, ATTACHMENT_REQUESTS_AT_ONCE, LARGE_ATTACHMENT_CHUNK, previewType, type PictureChunk } from './remote-attachments'

/** Read one chunk in either negotiated format on desktop and mobile. */
export function attachmentChunkBytes(data: unknown): Uint8Array | undefined {
  if (data instanceof Uint8Array) return data.length > 0 && data.length <= LARGE_ATTACHMENT_CHUNK ? data : undefined
  if (typeof data !== 'string' || data.length > ATTACHMENT_CHUNK * 4 / 3 || !/^[A-Za-z0-9_-]+$/.test(data)) return
  const bytes = Buffer.from(data, 'base64url')
  if (bytes.length) return bytes
}

/** Assemble one picture while access still holds. Each chunk must describe the same picture. */
export async function readChatPicture(allowed: () => boolean,
  fetchChunk: (offset: number, largeChunks: boolean, current: () => boolean) => Promise<PictureChunk<string | Uint8Array> | null | undefined>,
  maxBytes = ATTACHMENT_BYTES): Promise<string | null> {
  if (!allowed()) return null
  let failed = false
  const current = () => !failed && allowed()
  const read = async (offset: number, largeChunks: boolean) => {
    const chunk = await fetchChunk(offset, largeChunks, current)
    if (!current() || !chunk || !previewType(chunk.type) || !Number.isSafeInteger(chunk.size) ||
        chunk.size <= 0 || chunk.size > Math.min(maxBytes, ATTACHMENT_BYTES) ||
        (chunk.largeChunks === true && (!largeChunks || !(chunk.data instanceof Uint8Array)))) return
    const chunkSize = chunk.largeChunks === true ? LARGE_ATTACHMENT_CHUNK : ATTACHMENT_CHUNK
    const bytes = attachmentChunkBytes(chunk.data)
    if (bytes?.length === Math.min(chunkSize, chunk.size - offset)) return { type: chunk.type, size: chunk.size, bytes, chunkSize }
  }
  const first = await read(0, true)
  if (!first) return null
  const { size, type, chunkSize } = first
  const largeChunks = chunkSize === LARGE_ATTACHMENT_CHUNK
  const count = Math.ceil(size / chunkSize)
  const parts = [first.bytes]
  let next = 1
  const receive = async (): Promise<void> => {
    while (current() && next < count) {
      const index = next++
      const chunk = await read(index * chunkSize, largeChunks)
      if (!chunk || chunk.size !== size || chunk.type !== type || chunk.chunkSize !== chunkSize) { failed = true; return }
      parts[index] = chunk.bytes
    }
  }
  try {
    await Promise.all(Array.from({ length: Math.min(ATTACHMENT_REQUESTS_AT_ONCE, count - 1) }, receive))
  } catch (error) {
    failed = true
    throw error
  }
  return current() ? `data:${type};base64,${Buffer.concat(parts, size).toString('base64')}` : null
}
