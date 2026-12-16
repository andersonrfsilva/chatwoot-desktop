import { afterEach, expect, test, vi } from 'vitest'
import { effectScope, nextTick } from 'vue'
import { useDesk } from '../src/chat/queue'
import type { CableEvent, Row } from '../src/chat/model'
import fixture from './fixtures/conversations.json'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ ...native, Channel: class { constructor(public onmessage: unknown) {} } }))
const scopes: ReturnType<typeof effectScope>[] = []
afterEach(() => { scopes.splice(0).forEach(scope => scope.stop()); vi.restoreAllMocks(); native.invoke.mockReset(); vi.useRealTimers() })

function row(id: number, inboxId = 3): Row {
  return { id, inboxId, name: `Contato sintético ${id}`, preview: '', unread: 2, createdAt: 10, status: 'open', canReply: true, contactId: id + 100, labels: [] }
}
function mount(generation = 1, revalidate = vi.fn()) {
  const scope = effectScope()
  scopes.push(scope)
  const desk = scope.run(() => useDesk({ generation, accountId: generation, userId: 7, name: 'Sintético', accounts: [], persistent: false }, revalidate))!
  const channel = native.invoke.mock.calls.find(([cmd, args]) => cmd === 'start_cable' && args.generation === generation)![1].onEvent
  return { desk, scope, event: (event: Partial<CableEvent> = {}) => channel.onmessage({ generation, kind: 'online', ...event }) }
}
function deferred<T>() {
  let resolve!: (data: T) => void
  const promise = new Promise<T>(yes => { resolve = yes })
  return { promise, resolve }
}

test('exclusão confirmada após trocar de conversa corrige só a prévia original, inclusive após releitura antiga', async () => {
  const saving = deferred<void>()
  const original = { ...row(41), preview: 'Texto', previewMessageId: 9 }
  const other = { ...row(42), preview: 'Texto', previewMessageId: 10 }
  native.invoke.mockImplementation(async (cmd, { conversationId }) => {
    if (cmd === 'list_conversations') return [original, other]
    if (cmd === 'conversation_detail') return conversationId === 41 ? original : other
    if (cmd === 'conversation_messages' && conversationId === 41) {
      return [{ id: 9, conversationId, createdAt: 1, text: 'Texto', author: 'Eu', kind: 'note', senderId: 7 }]
    }
    if (cmd === 'delete_message') return saving.promise
    return []
  })
  const { desk, event } = mount()
  event()
  desk.select(41)
  await vi.waitFor(() => expect(desk.messages.value[0]?.id).toBe(9))
  const deletion = desk.deleteMessage(41, 9)
  await expect(desk.deleteMessage(41, 9)).rejects.toBe('stale')
  expect(desk.rows.value[0].preview).toBe('Texto')
  desk.select(42)
  saving.resolve()
  await deletion
  expect(desk.rows.value.map(item => item.preview)).toEqual(['Mensagem apagada', 'Texto'])
  expect(desk.messages.value).toEqual([])
  expect(native.invoke.mock.calls.filter(([cmd]) => cmd === 'delete_message'))
    .toEqual([['delete_message', { generation: 1, conversationId: 41, messageId: 9 }]])
  desk.select(41)
  await vi.waitFor(() => expect(desk.messages.value[0]?.deleted).toBe(true))
  expect(desk.detail.value?.preview).toBe('Mensagem apagada')
})

test('leituras iniciadas na reconexão não desfazem o nome confirmado depois', async () => {
  const old = deferred<Row>()
  const saving = deferred<string>()
  let reconnecting = false
  native.invoke.mockImplementation(async cmd => {
    if (cmd === 'list_conversations') return [reconnecting ? await old.promise : row(41)]
    if (cmd === 'conversation_detail') return reconnecting ? old.promise : row(41)
    if (cmd === 'contact_history') return { history: [] }
    if (cmd === 'rename_contact') return saving.promise
    return []
  })
  const { desk, event } = mount()
  event()
  desk.select(41)
  await vi.waitFor(() => expect(desk.detail.value?.id).toBe(41))
  await desk.loadHistory()
  const save = desk.renameContact('Ana')
  reconnecting = true
  event({ kind: 'offline' })
  event()
  saving.resolve('Ana')
  await save
  old.resolve({ ...row(41), status: 'pending' })
  await vi.waitFor(() => expect(desk.detail.value?.status).toBe('pending'))
  expect(desk.detail.value?.name).toBe('Ana')
  expect(desk.rows.value[0]).toMatchObject({ name: 'Ana', status: 'pending' })
})

test('aguarda assinatura; busca global cancela a consulta anterior e descarta respostas invertidas', async () => {
  const slow = deferred<Row[]>(), fast = deferred<Row[]>()
  native.invoke.mockImplementation(async (cmd, { filter, search }) => cmd === 'list_conversations' ? search ? fast.promise : filter === 'pending' ? slow.promise : [] : [])
  const { desk, event } = mount()
  desk.filter.value = 'pending'
  expect(native.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(['start_cable'])
  event()
  desk.search.value = ' sintética '
  fast.resolve([row(42)])
  await vi.waitFor(() => expect(desk.rows.value.map(item => item.id)).toEqual([42]))
  slow.resolve([row(41)])
  await nextTick()
  const calls = native.invoke.mock.calls.filter(([cmd]) => cmd === 'list_conversations')
  expect(calls[1][1]).toMatchObject({ page: 1, filter: 'all', inboxId: null, search: 'sintética' })
  expect(calls[1][1].requestId).toBeGreaterThan(calls[0][1].requestId)
  expect(desk.rows.value.map(item => item.id)).toEqual([42])
})

test('1.000 conversas em páginas variáveis, sobreposição e página final vazia sem N+1', async () => {
  const data = Array.from({ length: 1000 }, (_, i) => row(i + 1))
  native.invoke.mockImplementation(async (cmd, { page }) => {
    if (cmd !== 'list_conversations') return []
    const start = (page - 1) * 73
    return start >= data.length ? [] : data.slice(Math.max(0, start - 1), start + 73)
  })
  const { desk, event } = mount()
  event()
  await vi.waitFor(() => expect(desk.rows.value).toHaveLength(73))
  for (let page = 2; page <= 15; page++) await desk.loadMore()
  expect(new Set(desk.rows.value.map(item => item.id)).size).toBe(1000)
  expect(desk.rows.value).toHaveLength(1000)
  expect(desk.hasMore.value).toBe(false)
  await desk.loadMore()
  expect(native.invoke.mock.calls.filter(([cmd]) => cmd === 'list_conversations').map(([, args]) => args.page))
    .toEqual(Array.from({ length: 15 }, (_, i) => i + 1))
  expect(native.invoke.mock.calls.filter(([cmd]) => ['conversation_detail', 'contact_history', 'conversation_messages'].includes(cmd))).toHaveLength(0)
})

test('troca conta com mesmo ID, descarta histórico e resposta atrasada e revalida apenas sessão atual', async () => {
  const previousPage = deferred<Row[]>(), oldHistory = deferred<{ history: [] }>()
  const revalidate = vi.fn()
  native.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'list_conversations') {
      if (args.generation === 1 && args.page === 2) return previousPage.promise
      if (args.search === 'revogada') throw 'session'
      return [row(41, args.generation === 1 ? 3 : fixture.otherAccountSameId.data.payload[0].inbox_id)]
    }
    if (cmd === 'conversation_detail') return row(args.conversationId)
    if (cmd === 'contact_history') return oldHistory.promise
    return []
  })
  const a = mount(1, revalidate)
  a.event()
  a.desk.select(41)
  await vi.waitFor(() => expect(a.desk.detail.value?.id).toBe(41))
  const more = a.desk.loadMore(), history = a.desk.loadHistory()
  a.scope.stop()
  const b = mount(2, revalidate)
  b.event()
  previousPage.resolve([row(42)])
  oldHistory.resolve({ history: [] })
  await Promise.all([more, history])
  await vi.waitFor(() => expect(b.desk.rows.value[0]?.inboxId).toBe(8))
  expect(a.desk.rows.value).toEqual([])
  expect(a.desk.history.value).toBeNull()
  expect(native.invoke).toHaveBeenCalledWith('stop_cable', { generation: 1 })
  b.desk.search.value = 'revogada'
  await vi.waitFor(() => expect(revalidate).toHaveBeenCalledOnce())
  expect(b.desk.rows.value).toEqual([])
})

test('histórico sob demanda descarta retorno da conversa substituída durante busca', async () => {
  const old = deferred<{ email: string; history: [] }>(), newHistory = deferred<{ email: string; history: [] }>()
  native.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'list_conversations') return [row(41), row(42)]
    if (cmd === 'conversation_detail') return row(args.conversationId)
    if (cmd === 'contact_history') return args.contactId === 141 ? old.promise : newHistory.promise
    return []
  })
  const { desk, event } = mount()
  event()
  desk.select(41)
  await vi.waitFor(() => expect(desk.detail.value?.id).toBe(41))
  const fetchingOld = desk.loadHistory()
  desk.search.value = 'outro'
  desk.select(42)
  await vi.waitFor(() => expect(desk.detail.value?.id).toBe(42))
  const fetchingNew = desk.loadHistory()
  newHistory.resolve({ email: 'novo@example.test', history: [] })
  await fetchingNew
  old.resolve({ email: 'antigo@example.test', history: [] })
  await fetchingOld
  expect(desk.history.value?.email).toBe('novo@example.test')
})

test('não marca leitura minimizada ou longe da ponta; aplica a contagem do servidor', async () => {
  vi.useFakeTimers()
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
  let marks = 0
  native.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'list_conversations') return [row(41)]
    if (cmd === 'conversation_detail') return row(41)
    if (cmd === 'conversation_messages' && args.after === null) {
      const raw = fixture.initialMessages.payload[0]
      return [{ id: raw.id, conversationId: raw.conversation_id, createdAt: raw.created_at, author: 'Teste', text: raw.content, kind: 'incoming' }]
    }
    if (cmd === 'mark_seen') {
      if (++marks <= 2) throw 'failed'
      return { id: 41, unread: 1 }
    }
    return []
  })
  const { desk, event } = mount()
  event()
  desk.select(41)
  await vi.advanceTimersByTimeAsync(0)
  expect(desk.messages.value).toHaveLength(1)
  desk.setAtTail(true)
  await nextTick()
  expect(native.invoke.mock.calls.some(([cmd]) => cmd === 'mark_seen')).toBe(false)
  desk.setAtTail(false)
  visibility.mockReturnValue('visible')
  document.dispatchEvent(new Event('visibilitychange'))
  await nextTick()
  expect(native.invoke.mock.calls.some(([cmd]) => cmd === 'mark_seen')).toBe(false)
  desk.setAtTail(true)
  await vi.advanceTimersByTimeAsync(0)
  expect(marks).toBe(1)
  await desk.refresh()
  await vi.advanceTimersByTimeAsync(0)
  expect(marks).toBe(2)
  expect(desk.threadError.value).toBeNull()
  expect(desk.canSend.value).toBe(true)
  expect(desk.rows.value[0].unread).toBe(2)
  window.dispatchEvent(new Event('blur'))
  await nextTick()
  window.dispatchEvent(new Event('focus'))
  await vi.advanceTimersByTimeAsync(0)
  expect(desk.rows.value[0].unread).toBe(1)
  await desk.refresh()
  expect(marks).toBe(3)
})

test('evento durante página em voo relê só a primeira e preserva seleção e página seguinte', async () => {
  const second = deferred<Row[]>()
  const pages: number[] = []
  native.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'conversation_detail') return row(args.conversationId)
    if (cmd !== 'list_conversations') return []
    pages.push(args.page)
    if (args.page === 1) return pages.length === 1 ? [row(41)] : [row(43), row(41)]
    if (pages.length === 2) return second.promise
    return [row(42), row(43)]
  })
  const { desk, event } = mount()
  event()
  await vi.waitFor(() => expect(desk.rows.value).toHaveLength(1))
  desk.select(41)
  const more = desk.loadMore()
  event({ kind: 'message', message: { id: 1, conversationId: 42, kind: 'incoming', text: 'Teste', author: 'Teste', createdAt: 1 } })
  second.resolve([row(42)])
  await more
  await vi.waitFor(() => expect(desk.rows.value.map(item => item.id)).toEqual([43, 41, 42]))
  expect(pages).toEqual([1, 2, 1])
  expect(desk.selectedId.value).toBe(41)
})

test('revogação de uma requisição substituída invalida a geração inteira', async () => {
  let revoke!: (reason: string) => void
  const old = new Promise<Row[]>((_, reject) => { revoke = reject })
  const revalidate = vi.fn()
  native.invoke.mockImplementation(async (cmd, args) =>
    cmd === 'list_conversations' ? args.search ? [row(41)] : old : [])
  const { desk, event } = mount(1, revalidate)
  event()
  desk.search.value = 'nova consulta'
  await vi.waitFor(() => expect(desk.rows.value).toHaveLength(1))
  revoke('session')
  await vi.waitFor(() => expect(revalidate).toHaveBeenCalledOnce())
  expect(desk.rows.value).toEqual([])
})
