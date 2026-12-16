import { afterEach, expect, test, vi } from 'vitest'
import { createApp, effectScope, h, nextTick, reactive } from 'vue'
import Thread from '../src/chat/Thread.vue'
import { useDesk } from '../src/chat/queue'
import type { CableEvent, Msg, Row } from '../src/chat/model'
import fixture from './fixtures/messages.json'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ ...native, Channel: class { constructor(public onmessage: unknown) {} } }))
let scope: ReturnType<typeof effectScope> | undefined
afterEach(() => { scope?.stop(); vi.restoreAllMocks(); native.invoke.mockReset() })
const row: Row = { id: 41, inboxId: 3, name: 'Teste', createdAt: 1, preview: '', unread: 0, status: 'open', canReply: true, labels: [] }
function msg(id: number, fields: Partial<Msg> = {}): Msg {
  return { id, conversationId: 41, createdAt: id, text: fixture.textRequest.content, author: 'Teste', kind: 'outgoing', status: 'sent', ...fields }
}
function mount(handle: (cmd: string, args: { before: number | null; after: number | null; echoId: string; private: boolean; page: number }) => unknown, canReply = true) {
  native.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'conversation_detail') return { ...row, canReply }
    if (cmd === 'list_conversations') return handle(cmd, args) ?? [row]
    return handle(cmd, args) ?? []
  })
  scope = effectScope()
  const desk = scope.run(() => useDesk({ generation: 11, accountId: 11, userId: 7, name: 'Teste', accounts: [], persistent: false }, vi.fn()))!
  const emit = (event: Partial<CableEvent> = {}) => {
    const starts = native.invoke.mock.calls.filter(([cmd]) => cmd === 'start_cable')
    starts.at(-1)![1].onEvent.onmessage({ generation: 11, kind: 'online', ...event })
  }
  desk.select(41)
  return { desk, emit }
}
function deferred<T>() {
  let resolve!: (data: T) => void
  let reject!: (reason: string) => void
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}
const posts = () => native.invoke.mock.calls.filter(([cmd]) => cmd === 'send_message')

test('só exclui mensagem própria online; falha preserva conteúdo e confirmação vence REST e cable antigos', async () => {
  const own = msg(1, { senderId: 7, hasText: true, attachments: [{ id: 5, kind: 'file', name: 'Arquivo' }] })
  const batch = [own, msg(2, { senderId: 8 }), msg(3), msg(4, { senderId: 7, kind: 'incoming' })]
  let attempts = 0
  const { desk, emit } = mount((cmd, args) => {
    if (cmd === 'conversation_messages') return args.after === null ? batch : []
    if (cmd === 'delete_message' && ++attempts === 1) throw 'failed'
  })
  emit()
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  for (const id of [2, 3, 4]) await expect(desk.deleteMessage(41, id)).rejects.toBe('stale')
  await expect(desk.deleteMessage(41, 1)).rejects.toBe('failed')
  expect(desk.messages.value[0]).toEqual(own)
  await desk.deleteMessage(41, 1)
  expect(desk.messages.value[0]).toMatchObject({ deleted: true, text: 'Mensagem apagada', attachments: [], hasText: false })
  await expect(desk.deleteMessage(41, 1)).rejects.toBe('stale')
  emit({ kind: 'message', message: own })
  await desk.refresh()
  expect(desk.messages.value[0]).toMatchObject({ deleted: true, text: 'Mensagem apagada', attachments: [] })
  expect(desk.send('Resposta', false, 1)).toBe(false)
  emit({ kind: 'message', message: msg(5, { senderId: 7 }) })
  emit({ kind: 'offline' })
  await expect(desk.deleteMessage(41, 5)).rejects.toBe('stale')
  expect(attempts).toBe(2)
})

test.each(['transitória', 'ausência confirmada', 'tentativa substituída'] as const)('busca de citação após revisão: %s', async scenario => {
  const pending = deferred<Msg[]>()
  const original = msg(12, { text: 'Texto citado' })
  if (scenario === 'transitória') native.invoke.mockRejectedValueOnce('network')
  else if (scenario === 'ausência confirmada') native.invoke.mockResolvedValueOnce([])
  else native.invoke.mockReturnValueOnce(pending.promise)
  native.invoke.mockResolvedValueOnce([original])
  const host = document.createElement('div')
  const onAccessError = vi.fn()
  const reply = { ...msg(20), day: 'Hoje', time: '10:00', replyTo: original.id }
  const data = reactive({ state: 'ready' as const, messages: [reply] })
  const app = createApp(Thread, { generation: 11, conversationId: 41, live: true, active: true, onAccessError, data })
  const args = { generation: 11, conversationId: 41, before: 13, after: null }
  const quote = () => host.querySelector('blockquote[aria-label="Mensagem citada"]')?.textContent
  app.mount(host)
  try {
    if (scenario === 'transitória') {
      await vi.waitFor(() => expect(onAccessError).toHaveBeenCalledExactlyOnceWith(41, 'network'))
    }
    await nextTick()
    expect(quote()).toBe('Mensagem original indisponível')
    expect(native.invoke).toHaveBeenCalledExactlyOnceWith('conversation_messages', args)
    data.messages = [reply]
    if (scenario === 'ausência confirmada') {
      await nextTick()
      expect(native.invoke).toHaveBeenCalledTimes(1)
      expect(quote()).toBe('Mensagem original indisponível')
      expect(onAccessError).not.toHaveBeenCalled()
    } else {
      await vi.waitFor(() => expect(quote()).toBe('Teste: Texto citado'))
      expect(native.invoke).toHaveBeenNthCalledWith(2, 'conversation_messages', args)
      expect(native.invoke).toHaveBeenCalledTimes(2)
      expect(host.querySelector('[data-message-id="12"]')).toBeNull()
      if (scenario === 'tentativa substituída') {
        pending.reject('stale')
        await nextTick()
        expect(onAccessError).not.toHaveBeenCalled()
        expect(quote()).toBe('Teste: Texto citado')
      }
    }
  } finally {
    app.unmount()
  }
})

test('clique na citação carrega o histórico anterior e rola até a mensagem original', async () => {
  const original = { ...msg(12, { text: 'Texto citado' }), day: 'Hoje', time: '09:00' }
  const reply: Msg & { day: string; time: string } = { ...msg(20), day: 'Hoje', time: '10:00', replyTo: original.id }
  native.invoke.mockResolvedValue([original])
  const scrolled: Element[] = []
  // jsdom has no layout, so it does not define scrollIntoView.
  Element.prototype.scrollIntoView = function (this: Element) { scrolled.push(this) }
  const data = reactive({ state: 'ready' as const, messages: [reply] })
  const props = reactive({ hasOlder: true })
  const loadOlder = vi.fn(async () => { data.messages = [original, reply]; props.hasOlder = false })
  const host = document.createElement('div')
  const app = createApp(() => h(Thread, { generation: 11, conversationId: 41, live: true, active: true, data, loadOlder, hasOlder: props.hasOlder }))
  app.mount(host)
  try {
    const link = () => host.querySelector<HTMLButtonElement>('.quote-link')!
    await vi.waitFor(() => expect(link().textContent).toBe('Teste: Texto citado'))
    link().click()
    await vi.waitFor(() => expect(scrolled.map(node => (node as HTMLElement).dataset.messageId)).toEqual(['12']))
    expect(loadOlder).toHaveBeenCalledOnce()
    expect(host.querySelector('[data-message-id="12"] .sac-quoted-target')).not.toBeNull()
    link().click()
    await vi.waitFor(() => expect(scrolled).toHaveLength(2))
    expect(loadOlder).toHaveBeenCalledOnce()
  } finally {
    app.unmount()
    delete (Element.prototype as Partial<Element>).scrollIntoView
  }
})

test('retoma a mensagem visível uma vez e só acompanha novas mensagens após voltar ao fim', async () => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false)
  const positions = new Map<number, { id: number; offset: number }>()
  const onAtTail = vi.fn()
  const message = (id: number) => ({ ...msg(id), day: 'Hoje', time: '10:00' })
  const data = reactive({ state: 'ready' as const, messages: [message(1), message(2), message(3)] })
  function open() {
    const host = document.createElement('div')
    const app = createApp(Thread, { conversationId: 41, positions, data, active: true, live: true, onAtTail })
    app.mount(host)
    const box = host.querySelector<HTMLElement>('.sac-thread')!
    Object.defineProperties(box, { scrollHeight: { get: () => box.querySelectorAll('[data-message-id]').length * 100 }, clientHeight: { value: 100 } })
    vi.spyOn(box, 'getClientRects').mockReturnValue({ length: 1 } as DOMRectList)
    box.querySelectorAll<HTMLElement>('[data-message-id]').forEach((item, index) => {
      vi.spyOn(item, 'getBoundingClientRect').mockImplementation(() => new DOMRect(0, index * 100 - box.scrollTop, 100, 100))
    })
    return { app, box }
  }
  const first = open()
  await nextTick()
  first.box.scrollTop = 115
  first.app.unmount()
  data.messages.unshift(message(0))
  onAtTail.mockClear()
  const { app, box } = open()
  try {
    await nextTick()
    expect(box.scrollTop).toBe(215)
    expect(onAtTail).not.toHaveBeenCalledWith(true)
    box.scrollTop = 180
    data.messages.push(message(4))
    await nextTick()
    await nextTick()
    expect(box.scrollTop).toBe(180)
    expect(onAtTail).not.toHaveBeenCalledWith(true)
    box.scrollTop = 400
    box.dispatchEvent(new Event('scroll'))
    expect(onAtTail).toHaveBeenLastCalledWith(true)
    data.messages.push(message(5))
    await nextTick()
    await nextTick()
    expect(box.scrollTop).toBeGreaterThanOrEqual(500)
  } finally {
    app.unmount()
  }
  expect(positions.has(41)).toBe(false)
})

test('rejeição não habilita envio nem marca leitura; confirmação precede a convergência', async () => {
  const { desk, emit } = mount(cmd => cmd === 'conversation_messages' ? [msg(5)] : undefined)
  await nextTick()
  expect(native.invoke.mock.calls.filter(([cmd]) => cmd === 'conversation_messages')).toHaveLength(0)
  emit({ kind: 'rejected' })
  await vi.waitFor(() => expect(desk.messages.value.map(item => item.id)).toEqual([5]))
  expect(desk.connection.value).toBe('rejected')
  desk.setAtTail(true)
  expect(desk.send('Mensagem', false)).toBe(false)
  expect(native.invoke.mock.calls.some(([cmd]) => cmd === 'mark_seen')).toBe(false)
  await desk.refresh()
  const starts = native.invoke.mock.calls.filter(([cmd]) => cmd === 'start_cable')
  expect(starts).toHaveLength(2)
  expect(starts[0][1].onEvent).not.toBe(starts[1][1].onEvent)
  starts[0][1].onEvent.onmessage({ generation: 11, kind: 'online' })
  expect(desk.connection.value).toBe('connecting')
  emit()
  await vi.waitFor(() => expect(desk.connection.value).toBe('online'))
})

test('reconcilia eco antes e depois de HTTP, aceites iguais distintos, entrega e repetição por ID', async () => {
  const first = deferred<Msg>(), second = deferred<Msg>()
  const { desk, emit } = mount((cmd, args) => {
    if (cmd === 'conversation_messages') return args.after === null ? [msg(5)] : []
    if (cmd === 'send_message') return posts().length === 1 ? first.promise : second.promise
  })
  emit()
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  expect(desk.send(fixture.textRequest.content, false)).toBe(true)
  expect(desk.send(fixture.textRequest.content, false)).toBe(false)
  const echo = posts()[0][1].echoId
  const id = fixture.textResponse.id
  emit({ kind: 'message', message: msg(id, { status: 'delivered' }) })
  emit({ kind: 'message', message: msg(id, { echoId: echo }) })
  first.resolve(msg(id, { echoId: echo }))
  expect(desk.pending.value).toHaveLength(0)
  await vi.waitFor(() => expect(desk.send(fixture.textRequest.content, false)).toBe(true))
  const nextEcho = posts()[1][1].echoId
  expect(nextEcho).not.toBe(echo)
  second.resolve(msg(id + 1, { echoId: nextEcho }))
  await vi.waitFor(() => expect(desk.pending.value).toHaveLength(0))
  emit({ kind: 'message', message: msg(id + 1, { echoId: nextEcho, status: 'read' }) })
  emit({ generation: 22, kind: 'message', message: msg(id + 2, { text: 'conta antiga' }) })
  expect(desk.messages.value.map(item => [item.id, item.status])).toEqual([[5, 'sent'], [id, 'delivered'], [id + 1, 'read']])
  expect(posts()).toHaveLength(2)
})

test('timeout mostra aceite do GET sem eco, não deduplica por texto nem reenvia', async () => {
  const post = deferred<Msg>()
  const id = fixture.textResponse.id
  let accepted = false, gap = true
  const { desk, emit } = mount((cmd, { after }) => {
    if (cmd === 'send_message') return post.promise
    if (cmd !== 'conversation_messages') return
    if (after === null) return accepted ? [msg(5), msg(id)] : [msg(5)]
    return accepted && !gap && after < id ? [msg(id)] : []
  })
  emit()
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  expect(desk.send(fixture.textRequest.content, false)).toBe(true)
  accepted = true
  post.reject('uncertain')
  await vi.waitFor(() => expect(desk.messages.value.map(item => item.id)).toEqual([5, id]))
  const [attempt] = desk.pending.value
  expect(attempt).toMatchObject({ state: 'uncertain', reconciled: false })
  desk.dismiss(attempt.echoId)
  expect(desk.send(fixture.textRequest.content, false)).toBe(false)
  gap = false
  await desk.reconcile()
  expect(desk.pending.value[0].reconciled).toBe(true)
  expect(desk.messages.value.map(item => item.id)).toEqual([5, id])
  const { echoId } = desk.pending.value[0]
  expect(desk.send(fixture.textRequest.content, false)).toBe(false)
  expect(posts()).toHaveLength(1)
  emit({ kind: 'message', message: msg(id, { echoId }) })
  expect(desk.pending.value).toHaveLength(0)
  expect(desk.messages.value.map(item => item.id)).toEqual([5, id])
  expect(posts()).toHaveLength(1)
})

test('nota preserva privacidade, bloqueia resposta pública e mostra rejeição definitiva', async () => {
  const text = fixture.privateTextRequest.content
  const { desk, emit } = mount((cmd, { after }) => {
    if (cmd === 'send_message') return Promise.reject('failed')
    if (cmd === 'conversation_messages') return after === null ? [msg(5)] : []
  }, false)
  emit()
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  expect(desk.send(text, false)).toBe(false)
  expect(desk.send(text, true)).toBe(true)
  await vi.waitFor(() => expect(desk.pending.value[0]).toMatchObject({ text, private: true, state: 'failed' }))
  expect(posts()[0][1]).toMatchObject({ private: true, text })
})

test('reconexão percorre mais de dois lotes REST sobrepostos sem mover a fronteira pelo evento', async () => {
  const afterCalls: number[] = []
  let recovering = false, more = true
  const { desk, emit } = mount((cmd, { after, before }) => {
    if (cmd !== 'conversation_messages') return
    if (before !== null) return [msg(5)]
    if (after === null) return recovering ? [msg(900)] : [msg(5)]
    afterCalls.push(after)
    if (!recovering) return []
    if (after === 5) return [msg(5), msg(12)]
    if (after === 12) return [msg(13), msg(12)]
    if (after === 13) return more ? [msg(900), msg(13)] : [msg(13)]
    return []
  })
  emit()
  await vi.waitFor(() => expect(desk.messages.value.map(item => item.id)).toEqual([5]))
  emit({ kind: 'message', message: msg(900) })
  emit({ kind: 'offline' })
  recovering = true
  emit()
  await vi.waitFor(() => expect(afterCalls).toEqual([5, 12, 13, 900]))
  await vi.waitFor(() => expect(desk.messages.value.map(item => item.id)).toEqual([5, 12, 13, 900]))
  // A different run with a stalled cursor is tested without a second connection.
  desk.select(null)
  recovering = false
  desk.select(41)
  await vi.waitFor(() => expect(desk.messages.value.map(item => item.id)).toEqual([5]))
  recovering = true
  more = false
  await desk.refresh()
  expect(desk.threadError.value).toBe('failed')
  expect(afterCalls.slice(-3)).toEqual([5, 12, 13])
})

test('janela anterior fica limitada e permite retornar ao trecho recente', async () => {
  const all = Array.from({ length: 630 }, (_, i) => msg(i + 1))
  const { desk, emit } = mount((cmd, { before, after }) => {
    if (cmd !== 'conversation_messages') return
    if (after !== null) return []
    if (before === null) return all.slice(-90)
    return all.slice(Math.max(0, before - 103), before - 1)
  })
  emit()
  await vi.waitFor(() => expect(desk.messages.value).toHaveLength(90))
  // Unknown page size: the short batch reaching ID 1 still needs an empty confirmation.
  for (let batch = 0; batch < 7; batch++) await desk.loadOlder()
  expect(desk.messages.value).toHaveLength(400)
  expect(desk.messages.value[0].id).toBe(1)
  expect(desk.hasNewer.value).toBe(true)
  expect(desk.hasOlder.value).toBe(false)
  await desk.returnToTail()
  expect(desk.messages.value.at(-1)?.id).toBe(630)
  expect(desk.messages.value).toHaveLength(90)
  expect(desk.hasNewer.value).toBe(false)
})

test('eco pelo WS antes do HTTP atualiza só a primeira página, mesmo com fila profunda', async () => {
  const post = deferred<Msg>()
  const pages: number[] = []
  const { desk, emit } = mount((cmd, { after, page }) => {
    if (cmd === 'send_message') return post.promise
    if (cmd === 'conversation_messages') return after === null ? [msg(5)] : []
    if (cmd === 'list_conversations') {
      pages.push(page)
      return [{ ...row, id: page + 40 }]
    }
  })
  emit()
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  for (let page = 2; page <= 12; page++) await desk.loadMore()
  expect(desk.rows.value).toHaveLength(12)
  pages.length = 0
  expect(desk.send('Teste', false)).toBe(true)
  const confirmed = msg(900, { echoId: posts()[0][1].echoId })
  emit({ kind: 'message', message: confirmed })
  await vi.waitFor(() => expect(pages).toEqual([1]))
  vi.useFakeTimers()
  try {
    post.resolve(confirmed)
    await vi.advanceTimersByTimeAsync(200)
    expect(pages).toEqual([1])
  } finally {
    vi.useRealTimers()
  }
  expect(desk.rows.value).toHaveLength(12)
  expect(desk.selectedId.value).toBe(41)
  await desk.loadMore()
  expect(pages).toEqual([1, 13])
})
