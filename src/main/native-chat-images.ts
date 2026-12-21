import { ATTACHMENT_BYTES, type FileInput } from '@shared/remote-attachments'
import type { NativeChatWindowCopy } from '@shared/native-chat-copy'

const png = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
const jpeg = Buffer.from([0xff, 0xd8, 0xff])

export function encodeNativeChatCopy(copy: NativeChatWindowCopy, files: unknown, queued: unknown) {
  if (queued !== undefined && (!Array.isArray(queued) || queued.length !== copy.unsent.length))
    throw new Error('The receipt copy no longer matches the pending images.')
  const size = { total: 0 }
  const draftImages = encodeImages(files, size)
  const unsent = copy.unsent.map((message, index) => {
    const images = encodeImages(Array.isArray(queued) ? queued[index] : undefined, size)
    return images.length ? { ...message, images } : message
  })
  return { ...copy, unsent, ...(draftImages.length ? { draft_images: draftImages } : {}) }
}

function encodeImages(input: unknown, size: { total: number }): { name: string; data: string }[] {
  if (input === undefined) return []
  if (!Array.isArray(input) || input.length > 4)
    throw new Error('A copied message or draft can contain up to four images.')
  return input.map((file: Partial<FileInput> | null) => {
    if (!file || typeof file.name !== 'string' || !file.name || [...file.name].length > 180 ||
        file.name === '.' || file.name === '..' || /[\\/:\x00-\x1f\x7f-\x9f\u2028-\u202e\u2066-\u2069]/.test(file.name) ||
        !(file.bytes instanceof Uint8Array))
      throw new Error('Choose a local image with a valid filename.')
    size.total += file.bytes.length
    if (file.bytes.length > 8 * 1024 * 1024 || size.total > ATTACHMENT_BYTES)
      throw new Error('Choose images up to 8 MB each and 16 MB total.')
    const bytes = Buffer.from(file.bytes.buffer, file.bytes.byteOffset, file.bytes.byteLength)
    if (bytes.length < 8 || !bytes.subarray(0, 8).equals(png) && !bytes.subarray(0, 3).equals(jpeg))
      throw new Error(`Native Dev window copies support PNG and JPEG images. Review ${file.name} in the original conversation.`)
    return { name: file.name, data: bytes.toString('base64') }
  })
}
