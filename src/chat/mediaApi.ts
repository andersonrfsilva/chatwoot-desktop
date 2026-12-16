import { invoke } from '@tauri-apps/api/core'

export const transferMiB = 40
export const maxUploadBytes = transferMiB * 1024 * 1024
export const maxBufferedBytes = 5 * 1024 * 1024
export const audioFormats = ['audio/webm;codecs=opus', 'audio/ogg;codecs=opus', 'audio/mp4'] as const
export type Canned = { id: number; shortCode: string; content: string }
export function cannedResponses(generation: number, search: string) {
  return invoke<Canned[]>('canned_responses', { generation, search })
}

function format(buffer: ArrayBuffer, kind?: string) {
  const bytes = new Uint8Array(buffer)
  const video = kind === 'video'
  const starts = (...signature: number[]) => signature.every((byte, index) => bytes[index] === byte)
  if (starts(255, 216, 255)) return 'image/jpeg'
  if (starts(137, 80, 78, 71, 13, 10, 26, 10)) return 'image/png'
  if (kind === 'image' && starts(82, 73, 70, 70) && String.fromCharCode(...bytes.subarray(8, 12)) === 'WEBP') return 'image/webp'
  if (starts(37, 80, 68, 70, 45)) return 'application/pdf'
  if (starts(26, 69, 223, 163)) return video ? 'video/webm' : audioFormats[0]
  if (starts(79, 103, 103, 83)) return audioFormats[1]
  if (String.fromCharCode(...bytes.subarray(4, 8)) === 'ftyp') return video ? 'video/mp4' : audioFormats[2]
}

export async function checkFile(file: File, recorded: boolean) {
  if (!file.size || file.size > maxUploadBytes) return `Selecione um arquivo não vazio de até ${transferMiB} MiB.`
  const header = await file.slice(0, recorded ? 65536 : 12).arrayBuffer()
  const mime = format(header)
  const type = file.type.replaceAll(' ', '')
  if (!mime || (mime !== type && !(recorded && mime.split(';')[0] === type)) || recorded !== mime.startsWith('audio/')) {
    return recorded ? 'Formato da gravação incompatível.' : 'Confira o formato e o conteúdo. Use JPEG, PNG ou PDF.'
  }
  if (recorded) {
    const marker = mime === audioFormats[0] ? 'A_OPUS' : mime === audioFormats[1] ? 'OpusHead' : 'mp4a'
    if (!new TextDecoder().decode(header).includes(marker)) return 'Cabeçalho de áudio incompatível.'
  }
}

export function saveAttachment(generation: number, conversationId: number, messageId: number, attachmentId: number) {
  return invoke<string>('save_attachment', { generation, conversationId, messageId, attachmentId })
}

export function openVideo(generation: number, conversationId: number, messageId: number, attachmentId: number) {
  return invoke<[number, string]>('open_video', { generation, conversationId, messageId, attachmentId })
}

export function closeVideo(rid: number) {
  return invoke<void>('close_video', { rid })
}

export async function download(generation: number, conversationId: number, messageId: number, attachmentId: number, kind: string) {
  const data = await invoke<ArrayBuffer>('download_attachment', { generation, conversationId, messageId, attachmentId })
  const mime = format(data, kind)
  if (!mime?.startsWith(`${kind}/`) || data.byteLength > maxBufferedBytes) throw new Error('Formato ou tamanho incompatível.')
  return new Blob([data], { type: mime })
}

export async function upload(file: File, generation: number, conversationId: number, isPrivate: boolean,
  signal: AbortSignal, submit: (uploadId: string) => boolean) {
  const uploadId = await invoke<string>('begin_upload', { generation, conversationId, private: isPrivate, mime: file.type, size: file.size })
  let submitted = false
  let failed = false
  try {
    for (let offset = 0; offset < file.size; offset += 65536) {
      signal.throwIfAborted()
      const bytes = new Uint8Array(await file.slice(offset, offset + 65536).arrayBuffer())
      signal.throwIfAborted()
      await invoke('upload_chunk', bytes, { headers: { 'x-upload-id': uploadId, 'x-offset': String(offset) } })
    }
    signal.throwIfAborted()
    submitted = submit(uploadId)
    return submitted
  } catch (reason) {
    failed = true
    throw reason
  } finally {
    if (!submitted) {
      try {
        await invoke('cancel_upload', { uploadId })
      } catch (reason) {
        // eslint-disable-next-line no-unsafe-finally -- No primary exception is pending in this branch.
        if (!failed) throw reason
      }
    }
  }
}
