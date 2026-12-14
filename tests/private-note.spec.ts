import { afterEach, expect, test, vi } from 'vitest'
import { createApp, type App } from 'vue'
import DesktopDesk from '../src/chat/DesktopDesk.vue'
import type { ConversationChange, Row } from '../src/chat/model'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ ...native, Channel: class { constructor(public onmessage: unknown) {} } }))
let app: App
const settle = () => new Promise<void>(resolve => setTimeout(resolve, 0))
const draft = () => document.querySelector<HTMLTextAreaElement>('#sac-draft')!
const calls = (name: string) => native.invoke.mock.calls.filter(([cmd]) => cmd === name).map(([, args]) => args)
async function click(text: string) {
  const button = [...document.querySelectorAll('button')].find(node => node.textContent?.trim() === text || node.getAttribute('aria-label') === text)!
  button.click()
  await settle()
}
async function choose(index: number, value: string) {
  const select = document.querySelectorAll<HTMLSelectElement>('dialog select')[index]
  select.value = value
  select.dispatchEvent(new Event('change'))
  await settle()
}
async function type(text: string) {
  draft().value = text
  draft().dispatchEvent(new Event('input'))
  await settle()
}
async function mount(change?: (row: Row, intent: ConversationChange) => unknown, send?: Promise<never>) {
  const row: Row = { id: 41, name: 'Pessoa', inboxId: 1, contactId: 5, preview: '', createdAt: 1, unread: 0, status: 'open', labels: ['antiga'], canReply: true }
  native.invoke.mockImplementation(async (cmd, args) => {
    switch (cmd) {
      case 'update_status': return { state: 'disabled', version: null }
      case 'desktop_settings': return { tray: false, autostart: null }
      case 'list_conversations': return [{ ...row }]
      case 'conversation_detail': return { ...row }
      case 'contact_history': return { history: [{ id: 41, createdAt: 1, status: 'open', subject: 'Caso' }] }
      case 'conversation_messages': return args.after ? [] : [{ id: 5, conversationId: 41, author: 'Pessoa', kind: 'incoming', text: 'Olá', createdAt: 1 }]
      case 'assignment_options': return { agents: [{ id: 7, name: 'Operador' }], teams: [{ id: 9, name: 'Suporte' }], labels: ['nova', 'antiga'] }
      case 'change_conversation': return change!(row, args.change)
      case 'send_message': return send ?? { id: 6, conversationId: args.conversationId, echoId: args.echoId, replyTo: args.replyTo, text: args.text, author: 'Teste', kind: args.private ? 'note' : 'outgoing', createdAt: 2 }
      case 'list_inboxes': return []
      case 'unread_notifications': return 0
      case 'checkpoint': return null
    }
  })
  const host = document.createElement('div')
  document.body.append(host)
  app = createApp(DesktopDesk, { session: { generation: 1, userId: 1, accountId: 1, name: 'Teste', accounts: [], persistent: false }, visible: true, revalidate: vi.fn() })
  app.mount(host)
  const dialog = document.querySelector('dialog')!
  Object.assign(dialog, { showModal() { dialog.open = true }, close() { dialog.open = false; dialog.dispatchEvent(new Event('close')) } })
  calls('start_cable')[0].onEvent.onmessage({ generation: 1, kind: 'online' })
  await settle()
  document.querySelector<HTMLButtonElement>('.sac-row')!.click()
  await settle()
}
afterEach(() => { app.unmount(); document.body.replaceChildren(); native.invoke.mockReset(); vi.unstubAllGlobals() })

test('falha ao proteger a nota mantém o rascunho privado sem disparar o envio', async () => {
  await mount()
  await click('Nota privada')
  await type('Uso interno')
  vi.stubGlobal('localStorage', { getItem: () => null, setItem() { throw new Error('Sem espaço') } })
  await click('Salvar nota')
  expect(calls('send_message')).toEqual([])
  expect(draft().value).toBe('Uso interno')
  expect(document.querySelector('.sac-compose')?.getAttribute('data-mode')).toBe('note')
  expect(document.body.textContent).toContain('armazenamento local')
})

test('403 após transferência remove contato, histórico, rascunho e linha da fila', async () => {
  await mount(() => Promise.reject('forbidden'))
  await click('Mostrar detalhes')
  await click('Nota privada')
  await type('Somente interno')
  await click('Gerenciar')
  await choose(0, 'team')
  await choose(1, '9')
  await click('Confirmar transferência')
  expect(calls('change_conversation')).toEqual([{ generation: 1, conversationId: 41, change: { kind: 'team', id: 9 } }])
  expect(document.querySelector('.sac-row, #sac-draft, .sac-contact')).toBeNull()
  expect(document.body.textContent).not.toMatch(/Pessoa|Olá|Somente interno/)
})

test('etiqueta concorrente: envia só a intenção, relê sem repetir o POST e mantém as etiquetas alheias', async () => {
  await mount(row => { row.labels = ['antiga', 'concorrente']; return Promise.reject('conflict') })
  await click('Mostrar detalhes')
  await click('Gerenciar')
  await choose(0, 'label')
  await choose(1, 'nova')
  await click('Adicionar etiqueta')
  expect(calls('change_conversation').map(args => args.change)).toEqual([{ kind: 'label', label: 'nova', add: true }])
  expect(document.body.textContent).toContain('A conversa mudou')
  expect([...document.querySelectorAll('.sac-tags li')].map(node => node.textContent)).toEqual(['antiga', 'concorrente'])
})

test('resolução e reabertura atualizam o histórico após confirmação sem publicar a nota', async () => {
  await mount((row, intent) => {
    if (intent.kind === 'status') row.status = intent.status
    return { ...row }
  })
  await click('Mostrar detalhes')
  await click('Nota privada')
  await type('Interno')
  await click('Resolver')
  await click('Confirmar resolução')
  expect(document.querySelector('.sac-contact-history')?.textContent).toContain('Resolvida')
  await click('Reabrir')
  await click('Confirmar reabertura')
  expect(document.querySelector('.sac-contact-history')?.textContent).toContain('Aberta')
  expect(draft().value).toBe('Interno')
  await click('Resposta')
  expect(draft().value).toBe('')
  expect(calls('send_message')).toEqual([])
})

test('troca durante envio mantém a nota privada na falha e descarta a citação pública', async () => {
  let reject!: (reason: string) => void
  await mount(undefined, new Promise<never>((_, fail) => { reject = fail }))
  await type('Público')
  await click('Citar')
  await click('Nota privada')
  await type('Restrito')
  await click('Salvar nota')
  await click('Resposta')
  reject('failed')
  await settle()
  expect(calls('send_message')).toMatchObject([{ text: 'Restrito', private: true, replyTo: undefined }])
  expect(draft().value).toBe('Público')
  await click('Recuperar no rascunho')
  expect(draft().value).toBe('Restrito')
  expect(document.querySelector('.sac-compose')?.getAttribute('data-mode')).toBe('note')
})

test('não confirma resolução se outro agente já resolveu enquanto o diálogo estava aberto', async () => {
  await mount()
  await click('Resolver')
  const original = native.invoke.getMockImplementation()!
  native.invoke.mockImplementation(async (cmd, args) => {
    const result = await original(cmd, args)
    return cmd === 'conversation_detail' ? { ...result, status: 'resolved' } : result
  })
  calls('start_cable')[0].onEvent.onmessage({ generation: 1, kind: 'refresh', conversationId: 41 })
  await vi.waitFor(() => expect(document.querySelector('dialog')?.textContent).toContain('O estado mudou'))
  document.querySelector('dialog .sac-action-form')!.dispatchEvent(new Event('submit', { cancelable: true }))
  expect(calls('change_conversation')).toEqual([])
})

test('envia a referência pública uma vez e limpa a citação do compositor', async () => {
  await mount()
  await click('Citar')
  await type('Resposta citada')
  await click('Enviar')
  expect(calls('send_message')).toMatchObject([{ conversationId: 41, text: 'Resposta citada', private: false, replyTo: 5 }])
  expect(document.querySelector('.sac-compose')?.textContent).not.toContain('Citando')
})
