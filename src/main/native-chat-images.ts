import { ATTACHMENT_BYTES, type FileInput } from '@shared/remote-attachments'

const png = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
const jpeg = Buffer.from([0xff, 0xd8, 0xff])

export function encodeNativeDraftImages(input: unknown): { name: string; data: string }[] {
  if (input === undefined) return []
  if (!Array.isArray(input) || input.length > 4)
    throw new Error('A Native Dev draft copy can contain up to four images.')
  let total = 0
  return input.map((file: Partial<FileInput> | null) => {
    if (!file || typeof file.name !== 'string' || !file.name || [...file.name].length > 180 ||
        file.name === '.' || file.name === '..' || /[\\/:\x00-\x1f\x7f-\x9f\u2028-\u202e\u2066-\u2069]/.test(file.name) ||
        !(file.bytes instanceof Uint8Array))
      throw new Error('Choose a local image with a valid filename.')
    total += file.bytes.length
    if (file.bytes.length > 8 * 1024 * 1024 || total > ATTACHMENT_BYTES)
      throw new Error('Choose images up to 8 MB each and 16 MB total.')
    const bytes = Buffer.from(file.bytes.buffer, file.bytes.byteOffset, file.bytes.byteLength)
    if (bytes.length < 8 || !bytes.subarray(0, 8).equals(png) && !bytes.subarray(0, 3).equals(jpeg))
      throw new Error(`Native Dev draft copies support PNG and JPEG images. ${file.name} was left in the original draft.`)
    return { name: file.name, data: bytes.toString('base64') }
  })
}
