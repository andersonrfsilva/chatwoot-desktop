import { invoke } from '@tauri-apps/api/core'
import { createApp, h, nextTick, reactive, type App } from 'vue'
import { afterEach, expect, it, vi } from 'vitest'
import Composer from '../src/chat/Composer.vue'
import Attachments from '../src/chat/Attachments.vue'
import { checkFile, maxBufferedBytes, maxUploadBytes, upload } from '../src/chat/mediaApi'
import type { DraftMode, Message } from '../src/chat/model'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const ipc = vi.mocked(invoke)
function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(done => { resolve = done })
  return { promise, resolve }
}
const quote: Message = { id: 13, day: '', time: '', kind: 'incoming', author: 'A', text: 'Original' }
let app: App | undefined
const pdf = (size = 9) => new File(['%PDF-', new Uint8Array(size - 5)], 'manual.pdf', { type: 'application/pdf' })
const button = (name: string) => Array.from(document.querySelectorAll('button')).find(item => item.textContent?.trim() === name)!
const send = () => document.querySelector<HTMLButtonElement>('[type=submit]')!.click()
function mount() {
  const props = reactive({ generation: 7, conversationId: 11, mode: 'reply' as DraftMode, canReply: true,
    busy: false, blocked: '', error: '', text: '', quote, submit: vi.fn(() => true),
    onDraft: (text: string) => { props.text = text } })
  app = createApp({ render: () => h(Composer, props) })
  app.mount(document.body)
  return props
}
function pick(...files: File[]) {
  const input = document.querySelector('input[type=file]')!
  Object.defineProperty(input, 'files', { value: files, configurable: true })
  input.dispatchEvent(new Event('change'))
}
afterEach(() => {
  vi.useRealTimers()
  app?.unmount()
  document.body.replaceChildren()
  ipc.mockReset()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('aceita o limite exato e rejeita excesso, arquivo vazio e conteúdo incompatível', async () => {
  expect(await checkFile(pdf(maxUploadBytes), false)).toBeUndefined()
  expect(await checkFile(pdf(maxUploadBytes + 1), false)).toContain('40 MiB')
  expect(await checkFile(new File([], 'x.pdf'), false)).toBeTruthy()
  expect(await checkFile(new File(['%PDF-'], 'x.png', { type: 'image/png' }), false)).toContain('formato')
})

it('recusa seleção múltipla e invalida leitura e seletor ao mudar de conversa', async () => {
  const props = mount()
  pick(pdf(), pdf())
  await nextTick()
  expect(document.body.textContent).toContain('um anexo por vez')
  const old = document.querySelector('input[type=file]')!
  const pending = deferred<ArrayBuffer>()
  const file = pdf()
  const read = vi.spyOn(file, 'slice').mockReturnValue(Object.assign(new Blob(), { arrayBuffer: () => pending.promise }))
  pick(file)
  props.conversationId++
  await nextTick()
  old.dispatchEvent(new Event('change'))
  expect(read).toHaveBeenCalledOnce()
  pending.resolve(await pdf().arrayBuffer())
  await nextTick()
  send()
  expect(document.body.textContent).not.toContain('manual.pdf')
  expect(ipc).not.toHaveBeenCalled()
})

const syncBlock = 'Aguarde a sincronização do histórico.'

it('mantém o anexo durante a sincronização e limpa a prévia ao trocar de conversa', async () => {
  const props = mount()
  const submit = document.querySelector<HTMLButtonElement>('[type=submit]')!
  pick(pdf())
  await vi.waitFor(() => expect(document.body.textContent).toContain('manual.pdf'))
  props.blocked = syncBlock
  await nextTick()
  expect(document.body.textContent).toContain('manual.pdf')
  expect(submit.disabled).toBe(true)
  props.blocked = ''
  await nextTick()
  expect(document.body.textContent).toContain('manual.pdf')
  expect(submit.disabled).toBe(false)
  props.conversationId++
  await nextTick()
  expect(document.body.textContent).not.toContain('manual.pdf')
  expect(submit.disabled).toBe(true)
})

it.each([true, false])('preserva a preparação durante a sincronização (desbloqueia antes de terminar: %s)', async unlockEarly => {
  const props = mount()
  const chunk = deferred<null>()
  ipc.mockResolvedValueOnce('sync').mockReturnValueOnce(chunk.promise).mockResolvedValueOnce(null)
  pick(pdf())
  await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
  send()
  await vi.waitFor(() => expect(ipc.mock.calls[1]?.[0]).toBe('upload_chunk'))
  props.blocked = syncBlock
  await nextTick()
  if (unlockEarly) {
    props.blocked = ''
    await nextTick()
  }
  chunk.resolve(null)
  if (unlockEarly) {
    await vi.waitFor(() => expect(props.submit).toHaveBeenCalledExactlyOnceWith(11, 'reply', 'sync', quote.id))
    expect(ipc).toHaveBeenCalledTimes(2)
  } else {
    await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
    expect(ipc).toHaveBeenNthCalledWith(3, 'cancel_upload', { uploadId: 'sync' })
    expect(document.body.textContent).toContain('manual.pdf')
    props.blocked = ''
    await nextTick()
    expect(document.body.textContent).toContain('manual.pdf')
    expect(props.submit).not.toHaveBeenCalled()
    expect(ipc).toHaveBeenCalledTimes(3)
  }
})

it('descarta envio parcial e exige ação para tentar novamente, sempre como nota sem citação', async () => {
  const props = mount()
  props.mode = 'note'
  await nextTick()
  ipc.mockResolvedValueOnce('a').mockResolvedValueOnce(null).mockRejectedValueOnce('network').mockResolvedValueOnce(null)
  pick(pdf(65537))
  await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
  send()
  await vi.waitFor(() => expect(ipc).toHaveBeenCalledWith('cancel_upload', { uploadId: 'a' }))
  expect(ipc).toHaveBeenCalledWith('begin_upload', { generation: 7, conversationId: 11, private: true, mime: 'application/pdf', size: 65537 })
  expect(ipc.mock.calls.slice(1, 3).map(([, bytes, options]) => [(bytes as Uint8Array).length, options?.headers])).toEqual([
    [65536, { 'x-upload-id': 'a', 'x-offset': '0' }], [1, { 'x-upload-id': 'a', 'x-offset': '65536' }],
  ])
  expect(props.submit).not.toHaveBeenCalled()
  expect(document.body.textContent).toContain('Falha ao preparar')
  ipc.mockResolvedValueOnce('b')
  send()
  await vi.waitFor(() => expect(props.submit).toHaveBeenCalledWith(11, 'note', 'b', undefined))
  props.mode = 'reply'
  await nextTick()
  expect(document.body.textContent).not.toContain('manual.pdf')
})

it.each(['session', 'forbidden', undefined])('preserva a rejeição do bloco (%s) se a limpeza falhar', async primary => {
  ipc.mockResolvedValueOnce('partial').mockRejectedValueOnce(primary).mockRejectedValueOnce('cleanup')
  const submit = vi.fn()
  await expect(upload(pdf(), 7, 11, false, new AbortController().signal, submit)).rejects.toBe(primary)
  expect(ipc).toHaveBeenNthCalledWith(3, 'cancel_upload', { uploadId: 'partial' })
  expect(ipc).toHaveBeenCalledTimes(3)
  expect(submit).not.toHaveBeenCalled()
})

it('propaga o erro da limpeza quando a publicação é recusada sem lançar', async () => {
  const cleanup = new Error('cleanup')
  ipc.mockResolvedValueOnce('partial').mockResolvedValueOnce(null).mockRejectedValueOnce(cleanup)
  const submit = vi.fn(() => false)
  await expect(upload(pdf(), 7, 11, false, new AbortController().signal, submit)).rejects.toBe(cleanup)
  expect(submit).toHaveBeenCalledExactlyOnceWith('partial')
  expect(ipc).toHaveBeenNthCalledWith(3, 'cancel_upload', { uploadId: 'partial' })
  expect(ipc).toHaveBeenCalledTimes(3)
})

it.each([true, false])('limpa o upload temporário somente se a publicação for recusada (aceite: %s)', async accepted => {
  ipc.mockResolvedValueOnce('partial').mockResolvedValueOnce(null).mockResolvedValueOnce(null)
  const submit = vi.fn(() => accepted)
  await expect(upload(pdf(), 7, 11, false, new AbortController().signal, submit)).resolves.toBe(accepted)
  expect(submit).toHaveBeenCalledExactlyOnceWith('partial')
  expect(ipc).toHaveBeenCalledTimes(accepted ? 2 : 3)
  if (!accepted) expect(ipc).toHaveBeenNthCalledWith(3, 'cancel_upload', { uploadId: 'partial' })
})

it('troca de modo durante upload não publica anexo privado', async () => {
  const props = mount()
  props.mode = 'note'
  await nextTick()
  const pending = deferred<string>()
  ipc.mockReturnValueOnce(pending.promise)
  pick(pdf())
  await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
  send()
  props.mode = 'reply'
  await nextTick()
  pending.resolve('c')
  await vi.waitFor(() => expect(ipc).toHaveBeenCalledWith('cancel_upload', { uploadId: 'c' }))
  expect(props.submit).not.toHaveBeenCalled()
  expect(document.body.textContent).not.toContain('manual.pdf')
})

it('prefere AAC a WebM e prepara o MP4 do WebKitGTK para revisão antes de enviar', async () => {
  const stream = { getTracks: () => [] }
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia: async () => stream } })
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL: () => 'blob:audio', revokeObjectURL: vi.fn() }))
  vi.stubGlobal('MediaRecorder', class {
    static isTypeSupported() { return true }
    state = 'recording'
    stream = stream
    ondataavailable!: (event: { data: Blob }) => void
    onstop!: () => void
    constructor(_: MediaStream, options: MediaRecorderOptions) {
      expect(options.mimeType).toBe('audio/mp4')
    }
    start() { this.ondataavailable({ data: new Blob(['0000ftypisommp4amdat'], { type: 'audio/mp4; codecs=mp4a' }) }) }
    stop() { this.state = 'inactive'; this.onstop() }
  })
  vi.useFakeTimers()
  mount()
  button('Gravar áudio').click()
  await vi.advanceTimersByTimeAsync(100)
  expect(button('Parar e revisar').disabled).toBe(true)
  expect(button('Cancelar gravação').disabled).toBe(false)
  await vi.advanceTimersByTimeAsync(4900)
  expect(document.querySelector('[role=timer]')?.textContent).toBe('00:05 / 02:00')
  await vi.advanceTimersByTimeAsync(56000)
  expect(document.querySelector('[role=timer]')?.textContent).toBe('01:01 / 02:00')
  vi.useRealTimers()
  button('Parar e revisar').click()
  await vi.waitFor(() => expect(document.body.textContent).toContain('gravacao.m4a'))
  expect(document.querySelector('audio')?.src).toBe('blob:audio')
  expect(ipc).not.toHaveBeenCalled()
  ipc.mockResolvedValueOnce('aac')
  send()
  await vi.waitFor(() => expect(ipc).toHaveBeenCalledWith('begin_upload', expect.objectContaining({ mime: 'audio/mp4' })))
})

it('cancela a preparação do áudio Linux sem manter o microfone ligado', async () => {
  const stop = vi.fn()
  const close = vi.fn()
  const resume = deferred<void>()
  const stream = { getTracks: () => [{ stop }] }
  vi.stubGlobal('navigator', { platform: 'Linux x86_64', mediaDevices: { getUserMedia: async () => stream } })
  vi.stubGlobal('MediaRecorder', class { static isTypeSupported() { return true } })
  vi.stubGlobal('AudioContext', class {
    createMediaStreamSource() { return { connect: vi.fn() } }
    createMediaStreamDestination() { return { stream } }
    resume() { return resume.promise }
    close = close
  })
  mount()
  button('Gravar áudio').click()
  await nextTick()
  button('Cancelar gravação').click()
  resume.resolve()
  await nextTick()
  expect(stop).toHaveBeenCalledOnce()
  expect(close).toHaveBeenCalledOnce()
  expect(document.querySelector('[role=timer]')).toBeNull()
  expect(button('Gravar áudio').disabled).toBe(false)
})

it('libera o microfone e não anexa uma gravação vazia', async () => {
  vi.useFakeTimers()
  const stop = vi.fn()
  const stream = { getTracks: () => [{ stop }] }
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia: async () => stream } })
  vi.stubGlobal('MediaRecorder', class {
    static isTypeSupported() { return true }
    state = 'recording'
    stream = stream
    onstop!: () => void
    start = vi.fn()
    stop() { this.state = 'inactive'; this.onstop() }
  })
  mount()
  button('Gravar áudio').click()
  await vi.advanceTimersByTimeAsync(1000)
  button('Parar e revisar').click()
  await nextTick()
  expect(stop).toHaveBeenCalledOnce()
  expect(document.body.textContent).toContain('não capturou áudio')
  expect(button('Gravar áudio').disabled).toBe(false)
  expect(document.querySelector('audio')).toBeNull()
  expect(ipc).not.toHaveBeenCalled()
})

it('pede microfone só por gesto, informa negação e libera captura tardia após cancelar', async () => {
  const getUserMedia = vi.fn().mockRejectedValueOnce(new DOMException('', 'NotAllowedError'))
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
  vi.stubGlobal('MediaRecorder', class { static isTypeSupported() { return true } })
  mount()
  expect(getUserMedia).not.toHaveBeenCalled()
  button('Gravar áudio').click()
  await vi.waitFor(() => expect(document.body.textContent).toContain('microfone negado'))
  const pending = deferred<MediaStream>()
  getUserMedia.mockReturnValueOnce(pending.promise)
  button('Gravar áudio').click()
  await nextTick()
  button('Cancelar gravação').click()
  const stop = vi.fn()
  pending.resolve({ getTracks: () => [{ stop }] } as unknown as MediaStream)
  await nextTick()
  expect(stop).toHaveBeenCalledOnce()
})

it('resposta rápida exige revisão e citação segue apenas no envio explícito', async () => {
  const props = mount()
  ipc.mockResolvedValueOnce([{ id: 1, shortCode: 'oi', content: 'Olá' }])
  button('Respostas rápidas').click()
  await nextTick()
  button('Buscar').click()
  await vi.waitFor(() => expect(button('oi · Olá')).toBeTruthy())
  button('oi · Olá').click()
  await nextTick()
  expect(props.text).toBe('Olá')
  expect(props.submit).not.toHaveBeenCalled()
  send()
  expect(props.submit).toHaveBeenCalledWith(11, 'reply', undefined, 13)
})

it.each([
  ['image', 'image/jpeg', [255, 216, 255]],
  ['image', 'image/webp', [82, 73, 70, 70, 20, 12, 8, 0, 87, 69, 66, 80, 86, 80, 56, 88]],
  ['video', 'video/mp4', [0, 0, 0, 20, 102, 116, 121, 112]],
  ['video', 'video/webm', [26, 69, 223, 163]],
] as const)('abre a prévia automática de %s (%s) com zoom somente na imagem', async (kind, mime, bytes) => {
  const revokeObjectURL = vi.fn()
  const createObjectURL = vi.fn<(file: Blob) => string>().mockReturnValue('blob:preview')
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL, revokeObjectURL }))
  if (kind === 'video') ipc.mockRejectedValueOnce('range')
  ipc.mockResolvedValueOnce(new Uint8Array(bytes).buffer)
  const remote = { id: 2, name: 'anexo', kind }
  app = createApp(Attachments, { generation: 7, conversationId: 11, messageId: 13, remote })
  app.mount(document.body)
  const tag = kind === 'image' ? 'img' : 'video'
  await vi.waitFor(() => expect(document.querySelector(`button ${tag}`)).toBeTruthy())
  expect(createObjectURL.mock.calls[0]![0].type).toBe(mime)
  expect(ipc).toHaveBeenCalledWith('download_attachment', { generation: 7, conversationId: 11, messageId: 13, attachmentId: 2 })
  const dialog = document.querySelector('dialog')!
  Object.assign(dialog, { showModal() { dialog.open = true }, close() { dialog.open = false; dialog.dispatchEvent(new Event('close')) } })
  document.querySelector<HTMLButtonElement>('button[aria-label^="Ampliar"]')!.click()
  await nextTick()
  expect(dialog.open).toBe(true)
  expect(dialog.querySelector(tag)?.getAttribute('src')).toBe('blob:preview')
  if (kind === 'image') {
    button('+').click()
    await nextTick()
    expect(dialog.querySelector('img')?.style.width).toBe('150%')
    button('−').click()
    await nextTick()
    expect(dialog.querySelector('img')?.style.width).toBe('100%')
  } else {
    expect(dialog.querySelector('video')?.controls).toBe(true)
    expect(dialog.querySelector('output')).toBeNull()
    expect(button('+')).toBeUndefined()
  }
  button('Fechar').click()
  await nextTick()
  expect(dialog.querySelector(tag)).toBeNull()
  expect(document.querySelector(`button ${tag}`)).toBeTruthy()
  expect(ipc).toHaveBeenCalledTimes(kind === 'video' ? 2 : 1)
  expect(revokeObjectURL).not.toHaveBeenCalled()
  app.unmount()
  expect(revokeObjectURL).toHaveBeenCalledWith('blob:preview')
  app = undefined
})

it('reproduz vídeo grande sem download integral e encerra o fluxo ao sair', async () => {
  const url = 'http://127.0.0.1:34567/test'
  ipc.mockResolvedValueOnce([8, url])
  app = createApp(Attachments, { generation: 7, conversationId: 11, messageId: 13, remote: { id: 2, name: 'vídeo', kind: 'video', size: maxBufferedBytes + 1 } })
  app.mount(document.body)
  await vi.waitFor(() => expect(document.querySelector('video')?.src).toBe(`${url}?preview`))
  expect(ipc).toHaveBeenCalledWith('open_video', { generation: 7, conversationId: 11, messageId: 13, attachmentId: 2 })
  expect(button('Baixar')).toBeTruthy()
  app.unmount()
  app = undefined
  expect(ipc).toHaveBeenLastCalledWith('close_video', { rid: 8 })
  expect(ipc).toHaveBeenCalledTimes(2)
})

it.each(['audio', 'image'] as const)('oferece download de %s acima do limite de prévia, mas não acima de 40 MiB', async kind => {
  const remote = reactive({ id: 2, name: 'mídia', kind, size: maxUploadBytes })
  app = createApp(Attachments, { generation: 7, conversationId: 11, messageId: 13, remote })
  app.mount(document.body)
  await nextTick()
  expect(button('Baixar')).toBeTruthy()
  expect(button('Carregar áudio')).toBeUndefined()
  expect(ipc).not.toHaveBeenCalled()
  remote.size++
  await nextTick()
  expect(button('Baixar')).toBeUndefined()
  expect(document.body.textContent).toContain('Download limitado a 40 MiB')
})

it('não baixa o vídeo grande inteiro quando o servidor ignora Range', async () => {
  ipc.mockRejectedValueOnce('range')
  app = createApp(Attachments, { generation: 7, conversationId: 11, messageId: 13, remote: { id: 2, name: 'vídeo', kind: 'video', size: maxBufferedBytes + 1 } })
  app.mount(document.body)
  await vi.waitFor(() => expect(document.body.textContent).toContain('sem suporte'))
  expect(ipc).toHaveBeenCalledTimes(1)
})

it('aceita o MIME medido no WebKit e rejeita gravação vazia ou sem faixa de áudio', async () => {
  const signature = new Uint8Array([26, 69, 223, 163])
  const clip = (...parts: BlobPart[]) => new File(parts, 'audio.webm', { type: 'audio/webm; codecs=opus' })
  expect(await checkFile(clip(), true)).toBeTruthy()
  expect(await checkFile(clip(signature, 'webm'), true)).toContain('Cabeçalho')
  expect(await checkFile(clip(signature, 'webm', 'A_OPUS'), true)).toBeUndefined()
})

it.each(['drop', 'paste'])('imagem por %s é removida sem upload e sem manter URL temporária', async source => {
  const revokeObjectURL = vi.fn()
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL: () => 'blob:rascunho', revokeObjectURL }))
  mount()
  const image = new File([new Uint8Array([255, 216, 255, 255, 217])], 'foto.jpg', { type: 'image/jpeg' })
  const event = new Event(source, { bubbles: true, cancelable: true })
  Object.defineProperty(event, source === 'drop' ? 'dataTransfer' : 'clipboardData', { value: { files: [image] } })
  document.querySelector('textarea')!.dispatchEvent(event)
  expect(event.defaultPrevented).toBe(true)
  await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
  button('Remover anexo').click()
  await nextTick()
  expect(revokeObjectURL).toHaveBeenCalledWith('blob:rascunho')
  expect(ipc).not.toHaveBeenCalled()
})

it('salva pelo comando nativo, sem cancelamento, e só confirma o nome retornado', async () => {
  const pending = deferred<string>()
  ipc.mockReturnValueOnce(pending.promise).mockRejectedValueOnce('failed')
  app = createApp(Attachments, { generation: 7, conversationId: 11, messageId: 13, remote: { id: 2, name: 'manual', kind: 'file' } })
  app.mount(document.body)
  button('Baixar').click()
  await nextTick()
  expect(ipc).toHaveBeenCalledWith('save_attachment', { generation: 7, conversationId: 11, messageId: 13, attachmentId: 2 })
  expect(document.querySelector('button')).toBeNull()
  expect(document.querySelector('[role=status]')?.textContent).toBe('Salvando em Downloads…')
  pending.resolve('anexo-2-1.pdf')
  await vi.waitFor(() => expect(document.body.textContent).toContain('Salvo em Downloads: anexo-2-1.pdf'))
  button('Baixar').click()
  await vi.waitFor(() => expect(document.querySelector('[role=alert]')?.textContent).toContain('Não foi possível salvar'))
  expect(document.body.textContent).not.toContain('Salvo em Downloads')
})
