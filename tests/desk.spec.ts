import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { createApp, type App as VueApp } from 'vue'
import App from '../src/App.vue'
import DesktopDesk from '../src/chat/DesktopDesk.vue'
import type { Session } from '../src/api'
import type { CableEvent, Msg, Row } from '../src/chat/model'
import fixture from './fixtures/conversations.json'

const native = vi.hoisted(() => ({ isTauri: () => true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ ...native, Channel: class<T> {
  constructor(public onmessage: (event: T) => void) {}
} }))

const session: Session = { generation: 1, userId: 7, name: 'Operador', accountId: 11, accounts: [{ id: 11, name: 'Conta A' }, { id: 22, name: 'Conta B' }], persistent: false }
const row = (id: number, account = 'A'): Row => ({ id, name: `Contato ${account} ${id}`, inboxId: 3, preview: 'Resumo sintético', createdAt: 1_700_000_000, status: 'open', unread: 2, canReply: true, labels: [] })
const first = fixture.initialMessages.payload[0]
const initial: Msg = { id: first.id, conversationId: first.conversation_id, createdAt: first.created_at, author: 'Contato A', text: first.content, kind: 'incoming' }

type Args = { generation: number; page: number; requestId: number; filter: string; search: string; conversationId: number; contactId: number; before: number | null; after: number | null; text: string; private: boolean; echoId: string; onEvent: { onmessage: (event: CableEvent) => void } }
let app: VueApp | undefined
let channels: Map<number, Args['onEvent']>
let respond: (command: string, args: Args) => unknown
const calls = (command: string): Args[] => native.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args)
const pick = <T extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<T>(selector)!
const button = (text: string) => [...document.querySelectorAll('button')].find(node => node.textContent?.trim() === text || node.getAttribute('aria-label') === text)!
const queueRows = () => [...document.querySelectorAll<HTMLButtonElement>('.sac-row')]
const draft = () => pick<HTMLTextAreaElement>('#sac-draft')
const settle = () => vi.advanceTimersByTimeAsync(0)
const ends: Array<(entries: { isIntersecting: boolean }[]) => void> = []
class FakeObserver {
  constructor(private callback: (entries: { isIntersecting: boolean; target?: Element }[]) => void) {}
  observe(node: Element) {
    if (node.classList.contains('sac-more')) ends.push(this.callback)
    else this.callback([{ isIntersecting: true, target: node }])
  }
  unobserve() {}
  disconnect() {}
}
// Scrolls the queue to its end once, like an operator reaching the last row.
async function reachEnd() {
  const callback = ends.at(-1)
  callback?.([{ isIntersecting: true }])
  callback?.([{ isIntersecting: false }])
  await settle()
}
function type(text: string) { draft().value = text; draft().dispatchEvent(new Event('input', { bubbles: true })) }
function cable(event: Omit<CableEvent, 'generation'>, generation = 1) { channels.get(generation)!.onmessage({ ...event, generation }) }

async function mount(realApp = false) {
  channels = new Map()
  native.invoke.mockImplementation(async (command: string, args: Args) => {
    if (command === 'start_cable') { channels.set(args.generation, args.onEvent); return }
    if (command === 'stop_cable') return
    const result = respond(command, args)
    if (result !== undefined) return result
    switch (command) {
      case 'configure_alerts': return
      case 'update_status': return { state: 'disabled', version: null }
      case 'desktop_settings': return { tray: false, autostart: null }
      case 'edition': return { name: 'Chatwoot Desktop', origin: 'https://a.test', fixed: false }
      case 'restore_session': return { kind: 'signedIn', session }
      case 'checkpoint': return null
      case 'unread_notifications': return 3
      case 'list_conversations': return args.page === 1 ? [row(41, args.generation === 1 ? 'A' : 'B'), row(42)] : []
      case 'list_inboxes': return [{ id: 3, name: 'Caixa de teste' }]
      case 'conversation_detail': return { ...row(args.conversationId), contactId: 17 }
      case 'conversation_messages': return args.after === null && args.before === null ? [{ ...initial, conversationId: args.conversationId }] : []
      case 'contact_history': return { email: 'sintetico@example.invalid', history: [] }
      case 'mark_seen': return { id: args.conversationId, unread: 1 }
      default: throw new Error(`Comando inesperado: ${command}`)
    }
  })
  const host = document.createElement('div')
  document.body.append(host)
  app = realApp ? createApp(App) : createApp(DesktopDesk, { session, visible: true, revalidate: vi.fn() })
  app.mount(host)
  await settle()
  expect(channels.has(1)).toBe(true)
  cable({ kind: 'online' })
  await settle()
}

beforeEach(() => {
  vi.useFakeTimers()
  ends.length = 0
  vi.stubGlobal('IntersectionObserver', FakeObserver)
})
afterEach(() => {
  app?.unmount()
  app = undefined
  document.body.replaceChildren()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  native.invoke.mockReset()
  vi.useRealTimers()
})

test('fonte muda na hora, respeita limites, persiste e volta ao padrão', async () => {
  const storage = new Map<string, string>()
  vi.stubGlobal('localStorage', { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) })
  respond = () => undefined
  await mount(true)
  const key = (key: string, mac = false) => window.dispatchEvent(new KeyboardEvent('keydown', {
    key, metaKey: mac, ctrlKey: !mac, cancelable: true,
  }))
  const root = document.documentElement.style
  expect(key('+')).toBe(false)
  await settle()
  expect(root.fontSize).toBe('105%')
  expect(key('Enter')).toBe(true)
  expect(key('Escape')).toBe(true)
  const slider = pick<HTMLInputElement>('#font-size')
  slider.value = '150'
  slider.dispatchEvent(new Event('input', { bubbles: true }))
  key('=', true)
  await settle()
  expect(root.fontSize).toBe('150%')
  key('-', true)
  await settle()
  expect(slider.value).toBe('145')
  app?.unmount()
  root.fontSize = ''
  expect(storage.get('chatwoot.fontSize')).toBe('145')
  await mount(true)
  expect(root.fontSize).toBe('145%')
  for (let i = 0; i < 15; i++) key('-')
  await settle()
  expect(root.fontSize).toBe('80%')
  key('0', true)
  await settle()
  expect(root.fontSize).toBe('100%')
})

test('não lidas ficam antes das lidas sem alterar a ordem dentro de cada grupo', async () => {
  respond = cmd => cmd === 'list_conversations'
    ? [{ ...row(41), unread: 0 }, row(42), { ...row(43), unread: 0 }, { ...row(44), unread: 7 }]
    : undefined
  await mount()
  const names = () => queueRows().map(node => node.querySelector('strong')?.textContent)
  const original = ['Contato A 41', 'Contato A 42', 'Contato A 43', 'Contato A 44']
  expect(names()).toEqual(original)
  pick('.sac-pill').click()
  await settle()
  expect(names()).toEqual(['Contato A 42', 'Contato A 44', 'Contato A 41', 'Contato A 43'])
  expect(pick('.sac-pill').textContent).toContain('9 não lidas')
  pick('.sac-pill').click()
  await settle()
  expect(names()).toEqual(original)
})

test('prioridade de não lidas persiste por servidor e mantém a lista com zero não lidas', async () => {
  const storage = new Map<string, string>()
  vi.stubGlobal('localStorage', { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) })
  respond = (cmd, args) => cmd === 'list_conversations'
    ? args.page === 1 ? [row(41), { ...row(42), unread: 0 }] : [{ ...row(43), unread: 0 }]
    : undefined
  await mount(true)
  pick('.sac-pill').click()
  await settle()
  expect(queueRows().map(node => node.querySelector('strong')?.textContent)).toEqual(['Contato A 41', 'Contato A 42'])
  expect(calls('list_conversations')).toHaveLength(1)
  app?.unmount()
  const original = respond
  respond = (cmd, args) => cmd === 'edition' ? { name: 'Chatwoot Desktop', origin: 'https://b.test', fixed: false } : original(cmd, args)
  await mount(true)
  expect(pick('.sac-pill').getAttribute('aria-pressed')).toBe('false')
  app?.unmount()
  respond = original
  await mount(true)
  expect(pick('.sac-pill').getAttribute('aria-pressed')).toBe('true')
  await reachEnd()
  const names = () => queueRows().map(node => node.querySelector('strong')?.textContent)
  expect(names()).toEqual(['Contato A 41', 'Contato A 42', 'Contato A 43'])
  expect(pick('.sac-pill').textContent).toContain('2 não lidas')
  pick('.sac-pill').click()
  await settle()
  expect(names()).toEqual(['Contato A 41', 'Contato A 42', 'Contato A 43'])
  expect(calls('mark_seen')).toHaveLength(0)
})

test.each([['Todas', 'all'], ['Pendentes', 'pending'], ['Minhas', 'mine']])('restaura caixa e %s sem restaurar busca ou conversa', async (label, filter) => {
  const storage = new Map<string, string>()
  vi.stubGlobal('localStorage', { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) })
  respond = () => undefined
  await mount()
  button('Todas').click()
  await settle()
  button(label).click()
  await settle()
  const inbox = pick<HTMLSelectElement>('.sac-inbox select')
  inbox.value = '3'
  inbox.dispatchEvent(new Event('change'))
  await settle()
  queueRows()[0].click()
  await settle()
  button('Mostrar detalhes').click()
  const search = pick<HTMLInputElement>('.sac-search input')
  search.value = 'busca privada'
  search.dispatchEvent(new Event('input'))
  await settle()
  app?.unmount()
  native.invoke.mockClear()
  await mount()
  expect(calls('list_conversations')[0]).toMatchObject({ filter, inboxId: 3, search: '' })
  expect(button(label).getAttribute('aria-pressed')).toBe('true')
  expect(pick<HTMLSelectElement>('.sac-inbox select').value).toBe('3')
  expect(calls('conversation_detail')).toEqual([])
  queueRows()[0].click()
  await settle()
  expect(calls('contact_history')).toHaveLength(1)
  app?.unmount()
  respond = command => command === 'list_inboxes' ? [] : undefined
  await mount()
  expect(calls('list_conversations').at(-1)).toMatchObject({ filter, inboxId: null })
})

test('cursor sem progresso oferece retomada sem inventar um envio pendente', async () => {
  respond = (command, args) => command === 'conversation_messages' && args.after === initial.id ? [initial] : undefined
  await mount()
  queueRows()[0].click()
  await settle()
  cable({ kind: 'offline' })
  cable({ kind: 'online' })
  await settle()
  expect(document.body.textContent).toContain('Retome a sincronização antes de enviar.')
  expect(document.body.textContent).not.toContain('envio anterior')
  expect(calls('conversation_messages')).toHaveLength(2)
  respond = () => undefined
  button('Retomar sincronização').click()
  await settle()
  expect(document.body.textContent).not.toContain('Sincronização incompleta')
  expect(calls('send_message')).toHaveLength(0)
})

test('limita a fila a 300 linhas no DOM e para de pedir páginas', async () => {
  const source = Array.from({ length: 1000 }, (_, i) => row(i + 1))
  const batch = 23
  respond = (command, args) => command === 'list_conversations' ? source.slice((args.page - 1) * batch, args.page * batch) : undefined
  await mount()
  expect(queueRows()).toHaveLength(23)
  // Measured with jsdom: 328 elements at 23 rows and 627 at 46, so 13 per row and 29 fixed.
  const perRow = 13, fixed = 29
  await reachEnd()
  expect(queueRows()).toHaveLength(46)
  for (let tries = 0; document.querySelector('.sac-more') && tries < 80; tries++) await reachEnd()
  expect(queueRows()).toHaveLength(300)
  expect(document.querySelector('.sac-more')).toBeNull()
  expect(pick('.sac-queue').querySelector('[role="status"].sac-work-hint')?.textContent).toContain('300 conversas')
  const pages = calls('list_conversations').map(args => args.page)
  expect(pages).toEqual(Array.from({ length: 14 }, (_, i) => i + 1))
  expect(calls('conversation_detail')).toEqual([])
  expect(calls('conversation_messages')).toEqual([])
  expect(pick('.sac-queue').querySelectorAll('*').length).toBeLessThanOrEqual(300 * perRow + fixed)
})

test('preserva âncora, carrega contato sob demanda e só marca com foco, visibilidade e ponta lida', async () => {
  let focused = false, hidden = true
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused)
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden)
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => hidden ? 'hidden' : 'visible')
  vi.spyOn(HTMLElement.prototype, 'getClientRects').mockReturnValue({ length: 1 } as DOMRectList)
  respond = (command, args) => command === 'conversation_messages' && args.before === 5 ? [{ ...initial, id: 4, text: 'Anterior' }, initial] : undefined
  await mount()
  expect(pick('.sac-pill').textContent).toContain('4 não lidas')
  queueRows()[0].click()
  await settle()
  expect(calls('conversation_detail').map(args => args.conversationId)).toEqual([41])
  expect(calls('conversation_messages').map(args => [args.before, args.after])).toEqual([[null, null]])
  expect(calls('contact_history')).toEqual([])
  expect(calls('mark_seen')).toEqual([])
  const box = pick('.sac-thread')
  Object.defineProperties(box, { scrollHeight: { value: 300 }, clientHeight: { value: 100 } })
  box.scrollTop = 175
  focused = true
  window.dispatchEvent(new Event('focus'))
  await settle()
  expect(calls('mark_seen')).toEqual([])
  hidden = false
  document.dispatchEvent(new Event('visibilitychange'))
  await settle()
  expect(calls('mark_seen')).toEqual([])
  box.scrollTop = 200
  focused = false
  window.dispatchEvent(new Event('blur'))
  box.dispatchEvent(new Event('scroll'))
  await settle()
  expect(calls('mark_seen')).toEqual([])
  focused = true
  window.dispatchEvent(new Event('focus'))
  await settle()
  expect(calls('mark_seen').map(args => args.conversationId)).toEqual([41])
  expect(pick('.sac-unread').textContent).toContain('1')
  expect(pick('.sac-pill').textContent).toContain('3 não lidas')

  box.scrollTop = 70
  const anchor = pick('[data-message-id="5"] .sac-message')
  const bounds = (top: number) => ({ top, bottom: top + 40 }) as DOMRect
  vi.spyOn(anchor, 'getBoundingClientRect').mockImplementation(() => bounds(pick('[data-message-id="4"]') ? 55 : 15))
  button('Carregar mensagens anteriores').click()
  await settle()
  expect(box.scrollTop).toBe(110)
  expect([...box.querySelectorAll('[data-message-id]')].map(element => element.getAttribute('data-message-id'))).toEqual(['4', '5'])
  expect(calls('mark_seen')).toHaveLength(1)
  button('Mostrar detalhes').click()
  await settle()
  expect(calls('contact_history').map(args => args.contactId)).toEqual([17])
  expect(pick('.sac-contact').textContent).toContain('sintetico@example.invalid')
  const search = pick<HTMLInputElement>('input[type="search"]')
  search.value = 'sintético'
  search.dispatchEvent(new Event('input', { bubbles: true }))
  await settle()
  expect(button('Pendentes').disabled).toBe(true)
  expect(calls('list_conversations').at(-1)).toMatchObject({ search: 'sintético', filter: 'all', inboxId: null })
  expect(pick('[data-message-id="4"]').textContent).toContain('Anterior')
})

test('edição de nome cancela, mantém o texto em erro e aplica só a confirmação do contato', async () => {
  respond = cmd => {
    if (cmd === 'list_conversations') return [{ ...row(41), contactId: 17 }, { ...row(42), contactId: 18 }, { ...row(43), contactId: 17 }]
    if (cmd === 'rename_contact') return calls(cmd).length === 1 ? Promise.reject('forbidden') : 'Ana Lima'
  }
  await mount()
  queueRows()[0].click()
  await settle()
  button('Mostrar detalhes')?.click()
  await settle()
  const edit = () => button('Editar nome do contato').click()
  const fill = (name: string) => {
    const input = pick<HTMLInputElement>('.sac-contact input')
    input.value = name
    input.dispatchEvent(new Event('input'))
  }
  edit()
  await settle()
  fill('Descartar')
  pick('.sac-contact input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await settle()
  expect(document.activeElement).toBe(button('Editar nome do contato'))
  edit()
  await settle()
  fill('   ')
  pick('.sac-contact form button').click()
  await settle()
  expect(calls('rename_contact')).toEqual([])
  fill('  ana lima  ')
  pick('.sac-contact form button').click()
  await settle()
  expect(pick('.sac-contact [role=alert]').textContent).toContain('Sem permissão')
  expect(pick<HTMLInputElement>('.sac-contact input').value).toBe('  ana lima  ')
  expect(queueRows()[0].textContent).toContain('Contato A 41')
  pick('.sac-contact form button').click()
  await settle()
  expect(calls('rename_contact').at(-1)).toEqual({ generation: 1, conversationId: 41, contactId: 17, name: 'ana lima' })
  expect(pick('.sac-contact-card h3').textContent).toBe('Ana Lima')
  expect(queueRows().map(node => node.querySelector('strong')?.textContent)).toEqual(['Ana Lima', 'Contato A 42', 'Ana Lima'])
})

test('editar preserva a original até enviar e separa os rascunhos de notas e respostas', async () => {
  const mine: Msg = { ...initial, id: 21, kind: 'outgoing', senderId: session.userId, hasText: true, text: 'Original' }
  respond = (cmd, args) => cmd === 'conversation_messages' && args.after === null
    ? [initial, mine, { ...mine, id: 22, kind: 'note', text: 'Interna' }, { ...mine, id: 23, senderId: 99 }]
    : undefined
  await mount()
  queueRows()[0].click()
  await settle()
  const edits = document.querySelectorAll<HTMLButtonElement>('[aria-label="Editar mensagem"]')
  expect(edits).toHaveLength(2)
  expect(document.querySelectorAll('[aria-label="Apagar"]')).toHaveLength(2)
  edits[0].click()
  await settle()
  expect(document.activeElement).toBe(draft())
  expect(draft().value).toBe('Original')
  type('Correção')
  await settle()
  expect(edits[0].disabled).toBe(true)
  edits[1].click()
  await settle()
  expect(draft().value).toBe('Interna')
  expect(button('Nota privada').getAttribute('aria-pressed')).toBe('true')
  button('Resposta').click()
  await settle()
  expect(draft().value).toBe('Correção')
  expect(pick('[data-message-id="21"] p:last-child, [data-message-id="21"] article p').textContent).toBe('Original')
  button('Cancelar edição').click()
  await settle()
  expect(draft().value).toBe('')
  button('Nota privada').click()
  await settle()
  expect(draft().value).toBe('Interna')
  expect(calls('send_message')).toHaveLength(0)
  expect(calls('delete_message')).toHaveLength(0)
})

test.each(['aceita', 'eco', 'recusa', 'falha ao apagar'] as const)('edição com %s: só apaga após confirmação, uma única vez', async scenario => {
  const mine: Msg = { ...initial, id: 21, kind: 'outgoing', senderId: session.userId, hasText: true, text: 'Original' }
  let finish!: (value: Msg) => void
  const post = new Promise<Msg>(resolve => { finish = resolve })
  respond = (cmd, args) => {
    if (cmd === 'conversation_messages' && args.after === null) return [mine]
    if (cmd === 'send_message') return post
    if (cmd === 'delete_message') {
      if (scenario === 'falha ao apagar') throw 'failed'
      return null
    }
  }
  await mount()
  queueRows()[0].click()
  await settle()
  button('Editar mensagem').click()
  await settle()
  type('Corrigida')
  await settle()
  button('Enviar').click()
  await settle()
  expect(calls('delete_message')).toHaveLength(0)
  const sent = { ...mine, id: 22, text: 'Corrigida', echoId: calls('send_message')[0].echoId, status: scenario === 'recusa' ? 'failed' : 'sent' }
  if (scenario === 'eco') cable({ kind: 'message', message: sent })
  finish(sent)
  await settle()
  cable({ kind: 'message', message: sent })
  await settle()
  expect(calls('delete_message')).toEqual(scenario === 'recusa' ? [] : [{ generation: 1, conversationId: 41, messageId: 21 }])
  expect(pick('[data-message-id="21"]').textContent).toContain(scenario === 'recusa' || scenario === 'falha ao apagar' ? 'Original' : 'Mensagem apagada')
  if (scenario === 'falha ao apagar') expect(document.body.textContent).toContain('Exclusão da original não confirmada')
  expect(calls('send_message')).toHaveLength(1)
})
test('apagar só envia após confirmação e preserva a mensagem se o servidor recusar', async () => {
  respond = (cmd, args) => {
    if (cmd === 'delete_message') throw new Error('failed')
    if (cmd === 'conversation_messages' && args.after === null) return [
      { ...initial, id: 21, senderId: session.userId, kind: 'outgoing', text: 'Original', hasText: true },
    ]
  }
  await mount()
  queueRows()[0].click()
  await settle()
  const dialog = pick<HTMLDialogElement>('.sac-dialog')
  Object.assign(dialog, { showModal() { dialog.open = true }, close() { dialog.open = false; dialog.dispatchEvent(new Event('close')) } })
  button('Apagar').click()
  await settle()
  expect(dialog.open).toBe(true)
  button('Cancelar').click()
  await settle()
  expect(calls('delete_message')).toHaveLength(0)
  button('Apagar').click()
  await settle()
  button('Confirmar exclusão').click()
  await settle()
  expect(calls('delete_message')).toEqual([{ generation: 1, conversationId: 41, messageId: 21 }])
  expect(pick('.sac-message').textContent).toContain('Original')
  expect(pick('.sac-compose [role="alert"]').textContent).toContain('Exclusão não confirmada')
})

test('o envio e a atualização do histórico mantêm a mesma prévia sem baixar de novo', async () => {
  const revokeObjectURL = vi.fn()
  vi.stubGlobal('URL', class extends URL {
    static createObjectURL = () => 'blob:foto'
    static revokeObjectURL = revokeObjectURL
  })
  const sent: Msg = { ...initial, id: initial.id + 1, kind: 'outgoing', text: 'Resposta' }
  let posted = false
  respond = (cmd, args) => {
    if (cmd === 'download_attachment') return new Uint8Array([255, 216, 255]).buffer
    if (cmd === 'send_message') {
      posted = true
      return { ...sent, echoId: args.echoId }
    }
    if (cmd === 'conversation_messages') {
      if (args.after !== null) return posted && args.after < sent.id ? [sent] : []
      const original = { ...initial, attachments: [{ id: 12, name: 'foto.jpg', kind: 'image' }] }
      return posted ? [original, sent] : [original]
    }
  }
  await mount()
  queueRows()[0].click()
  await settle()
  const photo = pick<HTMLImageElement>('.sac-thread img')
  expect(photo.src).toBe('blob:foto')
  type('Resposta')
  await settle()
  button('Enviar').click()
  await settle()
  expect(posted).toBe(true)
  const previous = calls('conversation_messages').length
  cable({ kind: 'refresh', conversationId: 41 })
  await vi.advanceTimersByTimeAsync(100)
  expect(calls('conversation_messages').length).toBeGreaterThan(previous)
  await settle()
  expect(pick('.sac-thread img')).toBe(photo)
  expect(revokeObjectURL).not.toHaveBeenCalled()
  expect(calls('download_attachment')).toHaveLength(1)
  expect(pick('.sac-thread').textContent).toContain('Resposta')
})

test('resposta encontra original anterior à página sem inserir histórico e respeita exclusão', async () => {
  respond = (command, args) => {
    if (command !== 'conversation_messages' || args.after !== null) return
    if (args.before === initial.id + 1) return [initial]
    return [{ ...initial, id: 30, text: 'Certo', replyTo: initial.id }]
  }
  await mount()
  queueRows()[0].click()
  await settle()
  expect(pick('blockquote').textContent).toBe(`Contato A: ${initial.text}`)
  expect(document.querySelectorAll('.sac-message')).toHaveLength(1)
  cable({ kind: 'message', message: { ...initial, deleted: true } })
  await settle()
  expect(pick('blockquote').textContent).toBe('Mensagem apagada')
  expect(pick('.sac-thread').textContent).not.toContain(initial.text)
})

test('Enter segue a resposta confirmada, mas receber durante a leitura não desloca o histórico', async () => {
  let accept!: (message: Msg) => void
  const post = new Promise<Msg>(resolve => { accept = resolve })
  respond = command => command === 'send_message' ? post : undefined
  await mount()
  queueRows()[0].click()
  await settle()
  const box = pick('.sac-thread')
  Object.defineProperties(box, { scrollHeight: { value: 300 }, clientHeight: { value: 100 } })
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  vi.spyOn(box, 'getClientRects').mockReturnValue([new DOMRect()] as unknown as DOMRectList)
  box.scrollTop = 180
  box.dispatchEvent(new Event('scroll'))
  const quote = button('Citar')
  expect(quote.textContent).toBe('')
  quote.click()
  await settle()
  type('Resposta')
  await settle()
  draft().focus()
  draft().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))
  await settle()
  expect(quote.isConnected).toBe(true)
  expect(quote.disabled).toBe(true)
  expect(document.querySelector('.sac-attempts')).toBeNull()
  cable({ kind: 'message', message: { ...initial, id: 6 } })
  await settle()
  expect(box.scrollTop).toBe(180)
  expect(pick('.sac-jump').textContent).toContain('Ir para novas mensagens')
  accept({ ...initial, id: 7, text: 'Resposta', kind: 'outgoing', echoId: calls('send_message')[0].echoId })
  await settle()
  expect(pick('[data-message-id="7"] blockquote').textContent).toBe(`Contato A: ${initial.text}`)
  expect(box.scrollTop).toBe(box.scrollHeight)
  expect(document.activeElement).toBe(draft())
  expect(document.querySelector('.sac-jump')).toBeNull()
  expect(quote.disabled).toBe(false)
})

test('timeout trava novo POST, eco tardio confirma uma nota e preserva o rascunho público', async () => {
  let reject!: (reason: string) => void
  const post = new Promise<never>((_, fail) => { reject = fail })
  respond = (command) => command === 'send_message' ? post : undefined
  await mount()
  queueRows()[0].click()
  await settle()
  type('Rascunho público')
  await settle()
  button('Nota privada').click()
  await settle()
  type('Nota sintética')
  await settle()
  button('Salvar nota').click()
  button('Salvar nota').click()
  await settle()
  expect(button('Enviando…').disabled).toBe(true)
  expect(calls('send_message')).toHaveLength(1)
  const [attempt] = calls('send_message')
  expect(attempt).toMatchObject({ conversationId: 41, text: 'Nota sintética', private: true })
  reject('uncertain')
  await settle()
  expect(pick('.sac-attempts').textContent).toContain('Confirmação de envio incerta')
  button('Resposta').click()
  await settle()
  expect(draft().value).toBe('Rascunho público')
  expect(button('Enviar').disabled).toBe(true)
  expect(calls('send_message')).toHaveLength(1)

  const message: Msg = { ...initial, id: 900, createdAt: initial.createdAt + 1, kind: 'note', text: attempt.text, echoId: attempt.echoId, status: 'sent' }
  cable({ kind: 'message', message }, 1)
  cable({ kind: 'message', message }, 1)
  await settle()
  expect(document.querySelectorAll('[data-message-id="900"]')).toHaveLength(1)
  const note = pick('[data-message-id="900"]')
  expect(note.textContent).toContain('Nota privada')
  expect(note.textContent).not.toContain('Aceita pelo servidor')
  expect(note.querySelector('[aria-label="Citar"]')).toBeNull()
  expect(document.querySelector('.sac-attempts')).toBeNull()
  expect(draft().value).toBe('Rascunho público')
  expect(calls('send_message')).toHaveLength(1)
})

async function switchTo(accountId: number, generation: number) {
  const chooser = pick<HTMLSelectElement>('[aria-label="Trocar conta"]')
  chooser.value = String(accountId)
  chooser.dispatchEvent(new Event('change', { bubbles: true }))
  await settle()
  cable({ kind: 'online' }, generation)
  await settle()
}

test('A/B/A isola eventos, busca, página, notas, respostas e citação sem gravar texto em disco', async () => {
  respond = (command, args) => {
    if (command === 'switch_account') return { kind: 'signedIn', session: { ...session, generation: args.generation + 1, accountId: args.generation === 1 ? 22 : 11 } }
    if (command === 'list_conversations' && args.generation !== 2) return args.page === 1 ? [row(42)] : [row(41)]
  }
  await mount(true)
  const search = () => pick<HTMLInputElement>('.sac-search input')
  search().value = 'busca restrita'
  search().dispatchEvent(new Event('input'))
  await settle()
  await reachEnd()
  queueRows()[0].click()
  await settle()
  button('Nota privada').click()
  await settle()
  type('Nota interna A')
  await settle()
  button('Resposta').click()
  await settle()
  button('Citar').click()
  type('Somente conta A')
  await settle()
  const oldReceive = channels.get(1)!.onmessage
  await switchTo(22, 2)
  expect(search().value).toBe('')
  expect(draft()).toBeNull()
  expect(calls('stop_cable').map(args => args.generation)).toEqual([1])
  expect(queueRows()[0].textContent).toContain('Contato B 41')
  queueRows()[0].click()
  await settle()
  oldReceive({ generation: 1, kind: 'message', message: { ...initial, id: 900, text: 'Evento da conta X' } })
  await settle()
  expect(draft().value).toBe('')
  expect(document.querySelector('[data-message-id="900"]')).toBeNull()
  expect(document.querySelector('.sac-compose')?.textContent).not.toContain('Citando')
  type('Somente conta B')
  await settle()
  await switchTo(11, 3)
  expect(search().value).toBe('busca restrita')
  expect(queueRows().map(node => node.querySelector('strong')?.textContent)).toEqual(['Contato A 42', 'Contato A 41'])
  expect(draft().value).toBe('Somente conta A')
  expect(pick('.sac-compose').textContent).toContain('Citando')
  button('Nota privada').click()
  await settle()
  expect(draft().value).toBe('Nota interna A')
  expect(JSON.stringify(localStorage)).not.toMatch(/Somente conta|Nota interna|busca restrita/)
  expect(calls('send_message')).toEqual([])
})

test('restaura 240 linhas ao voltar para a conta', async () => {
  const source = Array.from({ length: 1000 }, (_, i) => row(i + 1))
  // One REST page per visual page, so 240 rows is exactly visual page 7.
  const batch = 30
  respond = (command, args) => {
    if (command === 'switch_account') return { kind: 'signedIn', session: { ...session, generation: args.generation + 1, accountId: args.generation === 1 ? 22 : 11 } }
    if (command === 'list_conversations') return args.generation === 2
      ? (args.page === 1 ? [row(41, 'B')] : [])
      : source.slice((args.page - 1) * batch, args.page * batch)
  }
  await mount(true)
  for (let tries = 0; queueRows().length < 240 && tries < 80; tries++) await reachEnd()
  expect(queueRows()).toHaveLength(240)
  await switchTo(22, 2)
  expect(queueRows()).toHaveLength(1)
  await switchTo(11, 3)
  expect(queueRows()).toHaveLength(240)
})

test.each(['recuperar', 'remover'])('citação fora da janela após A/B/A: %s antes de enviar', async action => {
  respond = (command, args) => {
    if (command === 'switch_account') return { kind: 'signedIn', session: { ...session, generation: args.generation + 1, accountId: args.generation === 1 ? 22 : 11 } }
    if (command === 'conversation_messages' && args.generation === 3) {
      if (args.before) return action === 'recuperar' ? [initial] : []
      return args.after ? [] : [{ ...initial, id: initial.id + 1, text: 'Mais recente' }]
    }
    if (command === 'send_message') return { ...initial, id: 42, kind: 'outgoing', text: args.text }
  }
  await mount(true)
  queueRows()[0].click()
  await settle()
  button('Citar').click()
  type('Com referência')
  await settle()
  await switchTo(22, 2)
  await switchTo(11, 3)
  expect(button('Enviar').disabled).toBe(true)
  draft().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))
  expect(calls('send_message')).toEqual([])
  button('Carregar mensagens anteriores').click()
  await settle()
  if (action === 'remover') {
    expect(button('Enviar').disabled).toBe(true)
    button('Remover citação').click()
    await settle()
  } else expect(pick('.sac-compose').textContent).toContain('Citando')
  button('Enviar').click()
  await settle()
  expect(calls('send_message')).toMatchObject([{ text: 'Com referência', replyTo: action === 'recuperar' ? initial.id : undefined }])
})

test('sair e entrar como o mesmo agente descarta a conversa e o rascunho', async () => {
  respond = command => command === 'logout' ? { kind: 'signedOut' } : command === 'login'
    ? { kind: 'signedIn', session: { ...session, generation: 2 } } : undefined
  await mount(true)
  queueRows()[0].click()
  await settle()
  type('Não restaurar')
  await settle()
  button('Sair da conta').click()
  await settle()
  for (const [id, value] of [['login-email', 'teste@example.test'], ['login-password', 'senha-de-teste']]) {
    const input = pick<HTMLInputElement>(`#${id}`)
    input.value = value
    input.dispatchEvent(new Event('input'))
  }
  pick('#login-password').closest('form')!.requestSubmit()
  await settle()
  cable({ kind: 'online' }, 2)
  await settle()
  expect(draft()).toBeNull()
  queueRows()[0].click()
  await settle()
  expect(draft().value).toBe('')
})

test('rejeição definitiva recupera apenas o rascunho privado na conversa certa', async () => {
  respond = (command, args) => {
    if (command === 'conversation_detail') return { ...row(args.conversationId), canReply: args.conversationId !== 41 }
    if (command === 'send_message') return Promise.reject('failed')
  }
  await mount()
  queueRows()[0].click()
  await settle()
  expect(draft().readOnly).toBe(true)
  button('Nota privada').click()
  await settle()
  type('Nota recusada')
  await settle()
  button('Salvar nota').click()
  await settle()
  expect(pick('.sac-attempts').textContent).toContain('O servidor recusou o envio')
  queueRows()[1].click()
  await settle()
  type('Rascunho de outra conversa')
  await settle()
  expect(document.querySelector('.sac-attempts')).toBeNull()
  queueRows()[0].click()
  await settle()
  button('Recuperar no rascunho').click()
  await settle()
  expect(draft().value).toBe('Nota recusada')
  expect(button('Nota privada').getAttribute('aria-pressed')).toBe('true')
  queueRows()[1].click()
  await settle()
  expect(draft().value).toBe('Rascunho de outra conversa')
  expect(calls('send_message')).toHaveLength(1)
})

test('erro session fecha a estação antes de restaurar o perfil em Rust', async () => {
  respond = (command) => {
    if (command === 'conversation_detail') return Promise.reject('session')
    if (command === 'restore_session' && calls('restore_session').length > 1) return { kind: 'signedOut' }
  }
  await mount(true)
  queueRows()[0].click()
  await settle()
  expect(calls('restore_session')).toHaveLength(2)
  expect(calls('stop_cable').map(args => args.generation)).toEqual([1])
  expect(queueRows()).toEqual([])
  expect(calls('conversation_messages')).toEqual([])
  expect(document.querySelector('input[type="password"]')).not.toBeNull()
})
