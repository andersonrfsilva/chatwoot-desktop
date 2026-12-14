import userEvent from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import { createApp, h, nextTick, reactive, type App } from 'vue'
import Workspace from '../src/chat/Workspace.vue'
import type { Conversation, QueueQuery, ThreadData, WorkspaceActions } from '../src/chat/model'

const session = { userId: 4, name: 'Agente Teste', accountId: 1, accounts: [{ id: 1, name: 'Conta de teste' }], generation: 1, persistent: false }
const row = { inbox: 'Suporte', preview: 'Mensagem de teste', time: '09:02', unread: 1, status: 'open', canReply: true } as const
const rows: Conversation[] = [{ ...row, id: 1, name: 'Contato Um' }, { ...row, id: 2, name: 'Contato Dois' }]
const contact = { team: 'Suporte', labels: ['acesso'], history: [] }
const message = { id: 10, author: 'Contato Um', text: 'Primeira mensagem', time: '09:01', day: 'Hoje', kind: 'incoming' } as const
const ready: ThreadData = { state: 'ready', messages: [message], contact }
let app: App | undefined
const pick = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!
function button(text: string) {
  return [...document.querySelectorAll('button')].find(item => item.getAttribute('aria-label') === text || item.textContent?.trim() === text)!
}
const textarea = () => pick<HTMLTextAreaElement>('#sac-draft')
type WorkspaceProps = InstanceType<typeof Workspace>['$props']
type MutableProps = { -readonly [Key in keyof WorkspaceProps]: WorkspaceProps[Key] }
function mount(options: Partial<WorkspaceProps> = {}) {
  const props = reactive<MutableProps>({ session, rows, queueState: 'ready', threads: { 1: ready, 2: ready }, connection: 'online', ...options })
  const host = document.createElement('div')
  document.body.append(host)
  app = createApp({ render: () => h(Workspace, props) })
  app.mount(host)
  return { user: userEvent.setup(), props }
}

afterEach(() => {
  app?.unmount()
  document.body.replaceChildren()
  delete document.documentElement.dataset.theme
  vi.unstubAllGlobals()
})

test('recolhe e reabre a navegação pelo teclado sem perder o rascunho', async () => {
  const storage = new Map<string, string>()
  vi.stubGlobal('localStorage', { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) })
  const { user } = mount({ initialConversationId: 1 })
  await user.type(textarea(), 'Em edição')
  const toggle = button('Mostrar barra lateral')
  toggle.focus()
  await user.keyboard('{Enter}')
  expect(button('Ocultar barra lateral').getAttribute('aria-expanded')).toBe('true')
  expect(pick('#sac-rail').style.display).not.toBe('none')
  await user.keyboard(' ')
  expect(pick('#sac-rail').style.display).toBe('none')
  expect(textarea().value).toBe('Em edição')
  await user.click(toggle)
  app?.unmount()
  mount()
  expect(button('Ocultar barra lateral').getAttribute('aria-expanded')).toBe('true')
})

test('abre a conversa com Tab e Enter, preserva a posição da fila e devolve o foco com Esc', async () => {
  const { user } = mount()
  const first = pick<HTMLButtonElement>('.sac-row')
  pick('.sac-list').scrollTop = 37
  pick('.sac-inbox select').focus()
  await user.tab()
  expect(document.activeElement).toBe(first)
  await user.keyboard('{Enter}')
  expect(document.activeElement).toBe(pick('.sac-work-head h2'))
  expect(document.activeElement?.textContent).toBe('Contato Um')
  textarea().focus()
  await user.keyboard('{Escape}')
  expect(document.activeElement).toBe(first)
  expect(pick('.sac-list').scrollTop).toBe(37)
})

test('não mistura rascunhos de nota, resposta e conversas diferentes', async () => {
  const { user } = mount({ initialConversationId: 1 })
  await user.type(textarea(), 'Público')
  await user.click(button('Nota privada'))
  expect(textarea().value).toBe('')
  await user.type(textarea(), 'Privado')
  await user.click(pick('.sac-rows li:nth-child(2) button'))
  expect(textarea().value).toBe('')
  await user.type(textarea(), 'Segunda conversa')
  await user.click(pick('.sac-rows li:first-child button'))
  expect(textarea().value).toBe('Privado')
  await user.click(button('Resposta'))
  expect(textarea().value).toBe('Público')
})

test('Enter envia, Shift+Enter quebra linha, IME não dispara envio e a falha preserva a nota', async () => {
  const send = vi.fn<NonNullable<WorkspaceActions['send']>>().mockRejectedValueOnce(new Error('indisponível')).mockResolvedValue(undefined)
  const { user } = mount({ initialConversationId: 1, actions: { send } })
  await user.click(button('Nota privada'))
  await user.type(textarea(), 'Uma linha{Shift>}{Enter}{/Shift}Outra linha')
  textarea().dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
  await user.keyboard('{Enter}')
  expect(send).not.toHaveBeenCalled()
  textarea().dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }))
  const text = textarea().value.trim()
  expect(text).toBe('Uma linha\nOutra linha')
  await user.keyboard('{Enter}')
  expect(send).toHaveBeenLastCalledWith({ conversationId: 1, text, private: true })
  expect(textarea().value.trim()).toBe(text)
  expect(pick('[role="alert"]').textContent).toContain('não foi confirmado')
  await user.keyboard('{Enter}')
  expect(send).toHaveBeenCalledTimes(2)
  expect(textarea().value).toBe('')
})

test('notifica novas mensagens sem roubar o foco ou mudar a posição de quem lê', async () => {
  const { user, props } = mount({ initialConversationId: 1 })
  await nextTick()
  const history = pick('.sac-thread')
  Object.defineProperties(history, { scrollHeight: { value: 650 }, clientHeight: { value: 120 } })
  history.scrollTop = 90
  textarea().focus()
  props.threads = { 1: { ...ready, messages: [message, { ...message, id: 11, text: 'Nova mensagem' }] } }
  await nextTick()
  expect(history.scrollTop).toBe(90)
  expect(document.activeElement).toBe(textarea())
  await user.click(button('Ir para novas mensagens (1)'))
  expect(document.activeElement).toBe(history)
  expect(history.scrollTop).toBe(650)
  expect(button('Ir para novas mensagens (1)')).toBeUndefined()
})

test('no modo estreito, revogar acesso fecha detalhes e apaga rascunhos inacessíveis', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }))
  const { user, props } = mount({ initialConversationId: 1 })
  await user.type(textarea(), 'Texto restrito')
  await user.click(pick('.sac-rows li:nth-child(2) button'))
  await user.type(textarea(), 'Outro texto restrito')
  await user.click(button('Mostrar detalhes'))
  expect(document.activeElement).toBe(pick('#sac-contact-title'))
  expect(pick('.sac-workspace').classList.contains('sac-detail-takeover')).toBe(true)
  props.threads = { 1: { ...ready, state: 'forbidden' }, 2: { ...ready, state: 'forbidden' } }
  await nextTick(); await nextTick()
  expect(document.activeElement).toBe(pick('.sac-work-head h2'))
  expect(pick('#sac-contact')).toBeNull()
  expect(pick('.sac-detail-takeover')).toBeNull()
  expect(document.body.textContent).not.toContain(message.text)
  await user.click(pick('.sac-rows li:first-child button'))
  props.threads = { 1: ready, 2: ready }
  await nextTick()
  expect(textarea().value).toBe('')
  await user.click(pick('.sac-rows li:nth-child(2) button'))
  expect(textarea().value).toBe('')
})

test('emite consulta da fila e oferece recuperação, sem inventar resultados', async () => {
  const onQueue = vi.fn<(query: QueueQuery) => void>()
  const onRetryQueue = vi.fn()
  const { user, props } = mount({ onQueue, onRetryQueue, inboxes: [{ id: 4, name: 'Suporte' }] })
  await user.type(pick('input[type="search"]'), 'Ana')
  await user.click(button('Pendentes'))
  await user.selectOptions(pick('.sac-inbox select'), '4')
  expect(onQueue).toHaveBeenLastCalledWith({ search: 'Ana', filter: 'pending', inboxId: 4 })
  props.queueState = 'error'
  await nextTick()
  expect(pick('.sac-list').textContent).toContain('Não foi possível carregar a fila')
  await user.click(button('Tentar novamente'))
  expect(onRetryQueue).toHaveBeenCalledOnce()
})

test('canal fechado não envia resposta pública e offline impede até nota privada', async () => {
  const send = vi.fn<NonNullable<WorkspaceActions['send']>>().mockResolvedValue(undefined)
  const { user, props } = mount({ rows: [{ ...rows[0], canReply: false }], initialConversationId: 1, actions: { send } })
  expect(textarea().readOnly).toBe(true)
  expect(document.body.textContent).toContain('Canal fechado')
  await user.click(button('Nota privada'))
  await user.type(textarea(), 'Nota')
  props.connection = 'offline'
  await nextTick()
  await user.keyboard('{Enter}')
  expect(send).not.toHaveBeenCalled()
  expect(textarea().value).toBe('Nota')
  expect(document.body.textContent).toContain('Sem conexão')
})

test('em produção sem serviço explica a indisponibilidade da fila e desativa a busca', () => {
  mount({ rows: undefined, queueState: undefined, connection: undefined })
  expect(document.body.textContent).toContain('Fila indisponível')
  expect(pick<HTMLInputElement>('input[type="search"]').disabled).toBe(true)
  expect(pick('.sac-row')).toBeNull()
})

test('confirma transferência e resolução sem alterar a projeção até receber novo estado', async () => {
  const transfer = vi.fn<NonNullable<WorkspaceActions['transfer']>>().mockResolvedValue(undefined)
  const resolve = vi.fn<NonNullable<WorkspaceActions['resolve']>>().mockResolvedValue(undefined)
  const { user, props } = mount({ initialConversationId: 1, actions: { resolve, transfer }, assignees: [{ id: 7, name: 'Agente Dois' }] })
  const dialog = pick<HTMLDialogElement>('dialog')
  // jsdom exposes the element but does not implement the native dialog lifecycle.
  Object.assign(dialog, {
    showModal() { dialog.open = true },
    close() { dialog.open = false; dialog.dispatchEvent(new Event('close')) },
  })
  await user.click(button('Transferir'))
  expect(transfer).not.toHaveBeenCalled()
  await user.selectOptions(pick('dialog select'), '7')
  await user.click(button('Confirmar transferência'))
  expect(transfer).toHaveBeenCalledWith(1, 7)
  await user.click(button('Resolver'))
  await user.click(button('Confirmar resolução'))
  expect(resolve).toHaveBeenCalledWith(1)
  expect(pick('.sac-status').textContent).toBe('Aberta')
  props.rows = [{ ...rows[0], status: 'resolved' }, rows[1]]
  await nextTick()
  expect(pick('.sac-status').textContent).toBe('Resolvida')
  expect(button('Resolver').disabled).toBe(true)
  await user.click(button('Transferir'))
  expect(dialog.open).toBe(true)
  props.threads = { 1: { ...ready, state: 'forbidden' } }
  await nextTick(); await nextTick()
  expect(dialog.open).toBe(false)
  expect(document.activeElement).toBe(pick('.sac-work-head h2'))
  expect(transfer).toHaveBeenCalledTimes(1)
})

test('identifica o nome completo e o ID da conta ativa quando duas contas compartilham o mesmo nome', async () => {
  const onSwitchAccount = vi.fn()
  const name = 'Atendimento regional de São Paulo'
  const { user } = mount({ onSwitchAccount, session: { ...session, accountId: 2, accounts: [{ id: 1, name }, { id: 2, name }] } })
  const select = pick<HTMLSelectElement>('[aria-label="Trocar conta"]')
  expect(select.title).toBe(`${name} · #2`)
  expect(pick('.sac-account strong').textContent).toBe(`${name} #2`)
  expect(select.options[0].text).toBe(`${name} · #1`)
  await user.selectOptions(select, '1')
  expect(onSwitchAccount).toHaveBeenCalledWith(1)
})
