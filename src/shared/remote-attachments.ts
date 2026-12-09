export const ATTACHMENT_BYTES = 16 * 1024 * 1024
export const ATTACHMENT_COUNT = 8
export const ATTACHMENT_CHUNK = 96 * 1024
/** With one Base64 encoding, this fits the frame budget of a legacy 96 KiB chunk. */
export const LARGE_ATTACHMENT_CHUNK = 128 * 1024
export const ATTACHMENT_REQUESTS_AT_ONCE = 3

export type FileInput = { name: string; bytes: Uint8Array }
export type FileOffer = { name: string; size: number; digest: string }
export type ChatAttachment = { name: string; picture?: string }
export type PictureChunk<Data extends string | Uint8Array = string> = { type: string; size: number; data: Data; largeChunks?: true }
export type AttachmentScope = 'terminal' | 'start'
export type AttachmentAction<Data extends string | Uint8Array = string> =
  | { what: 'attachment-begin'; task: string; id: string; files: FileOffer[]; scope?: AttachmentScope; transfer?: string; binary?: true; largeChunks?: true }
  | { what: 'attachment-chunk'; task: string; id: string; file: number; offset: number; data: Data; scope?: AttachmentScope; transfer?: string }
  | { what: 'attachment-terminal'; task: string; id: string; files: FileOffer[] }
  | { what: 'attachment-picture'; task: string; picture: string; offset: number; binary?: true; largeChunks?: true }

export function attachmentName(name: string): string {
  const clean = name.replace(/[\\/:*?"<>|\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, '_').trim().replace(/[. ]+$/, '') || 'Attachment'
  const reserved = /^(?:con|conin\$|conout\$|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])$/i.test(clean.split('.')[0].trimEnd())
  const filename = reserved ? '_' + clean : clean
  if (filename.length <= 80) return filename
  const extension = /\.[a-z0-9]{1,10}$/i.exec(filename)?.[0] ?? ''
  return filename.slice(0, 80 - extension.length).trimEnd().replace(/\.+$/, '') + extension
}

export const attachmentId = (value: unknown): value is string => typeof value === 'string' && /^[a-f0-9]{24}$/.test(value)
export const pictureId = (value: unknown): value is string => typeof value === 'string' && /^[\w-]{43}$/.test(value)

export function fileOffers(value: unknown): value is FileOffer[] {
  return Array.isArray(value) && value.length > 0 && value.length <= ATTACHMENT_COUNT && value.every(file =>
    file && typeof file.name === 'string' && file.name.length > 0 && file.name === attachmentName(file.name) &&
    Number.isSafeInteger(file.size) && file.size >= 0 && pictureId(file.digest)) &&
    value.reduce((total, file) => total + file.size, 0) <= ATTACHMENT_BYTES
}

const pictureTypes = new Map([['png', 'image/png'], ['jpg', 'image/jpeg'], ['jpeg', 'image/jpeg'], ['gif', 'image/gif'], ['webp', 'image/webp']])
export const attachmentPictureType = (name: string): string | undefined => pictureTypes.get(name.split('.').at(-1)?.toLowerCase() ?? '')
export const isReceivedPicture = (file: string): boolean => /[\\/]received-attachments[\\/]/.test(file) && !!attachmentPictureType(file)
export const previewType = (type: unknown): type is string => typeof type === 'string' && [...pictureTypes.values()].includes(type)

export function chatAttachments(value: unknown): value is ChatAttachment[] {
  return Array.isArray(value) && value.length <= ATTACHMENT_COUNT && value.every(item => item &&
    typeof item.name === 'string' && item.name.length > 0 && item.name.length <= 100 && item.name === attachmentName(item.name) &&
    (item.picture === undefined || pictureId(item.picture)))
}
