import { afterEach, expect, test, vi } from 'vitest'
import { createApp, type App } from 'vue'
import Shell from '../src/App.vue'
import type { CableEvent } from '../src/chat/model'

const ipc = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: ipc.listen }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: ipc.invoke, isTauri: () => true, Channel: class { constructor(public onmessage: unknown) {} } }))
let app: App | undefined
// Os testes partem de contas que já passaram pelo primeiro acesso, salvo quando `firstLogin` é ligado.
let firstLogin = false
const handlers = new Map<string, (event: { payload: unknown }) => void>()
const calls = (cmd: string) => ipc.invoke.mock.calls.filter(([name]) => name === cmd).map(([, args]) => args)
const settle = () => new Promise<void>(done => setTimeout(done, 0))
const button = (name: string) => [...document.querySelectorAll('button')].find(node => node.getAttribute('aria-label') === name || node.textContent?.trim() === name)!
const check = (index: number) => document.querySelectorAll<HTMLInputElement>('.preferences input')[index]
const dialog = () => document.querySelector('dialog')!
const alertsKey = 'chatwoot:https://a.test:sac:alerts:7:4'
const row = (id: number) => ({ id, name: `Pessoa ${id}`, inboxId: 1, contactId: 1, createdAt: 1, canReply: true, unread: 1, preview: '', status: 'open', labels: [] })
async function select(index: number) {
  document.querySelectorAll<HTMLButtonElement>('.sac-row')[index].click()
  await settle()
}
async function click(name: string) { button(name).click(); await settle() }
async function type(text: string) {
  const editor = document.querySelector<HTMLTextAreaElement>('#sac-draft')!
  editor.value = text
  editor.dispatchEvent(new Event('input'))
  await settle()
}
async function mount(userId = 7, accountId = 4, handle?: (cmd: string) => unknown) {
  if (!app) {
    const storage = new Map<string, string>()
    const getItem = (key: string) => storage.get(key) ?? (!firstLogin && key.includes(':alerts-asked:') ? '1' : null)
    vi.stubGlobal('localStorage', { getItem, setItem: storage.set.bind(storage), removeItem: storage.delete.bind(storage) })
  }
  ipc.listen.mockImplementation(async (name, listener) => {
    handlers.set(name, listener)
    return () => handlers.delete(name)
  })
  ipc.invoke.mockImplementation(async (cmd, args) => {
    const result = handle?.(cmd)
    if (result !== undefined) return result
    switch (cmd) {
      case 'edition': return { name: 'Chatwoot Desktop', origin: 'https://a.test', fixed: false }
      case 'restore_session': return { kind: 'signedIn', session: { userId, accountId, generation: 8, accounts: [{ id: accountId, name: 'Conta' }], name: 'Agente', persistent: false } }
      case 'logout': return { kind: 'signedOut' }
      case 'update_status': return { state: 'available', version: '2.0.0' }
      case 'desktop_settings': return { autostart: false, tray: true }
      case 'unread_notifications': return 6
      case 'list_inboxes': return []
      case 'list_conversations': return [row(41), row(42)]
      case 'conversation_detail': return row(args.conversationId)
      case 'conversation_messages': return args.after ? [] : [{ id: 5, conversationId: args.conversationId, author: 'Pessoa', kind: 'incoming', text: 'Olá', createdAt: 1 }]
      case 'checkpoint': return null
      case 'contact_history': return { history: [] }
    }
  })
  app = createApp(Shell)
  app.mount(document.body)
  await settle()
  if (!dialog()) return
  if (document.querySelector('[aria-label="Mostrar barra lateral"]')) await click('Mostrar barra lateral')
  Object.assign(dialog(), { showModal() { dialog().open = true }, close() { dialog().open = false; dialog().dispatchEvent(new Event('close')) } })
  cable({ kind: 'online' })
  await settle()
}
function cable(data: Omit<CableEvent, 'generation'>) {
  calls('start_cable').at(-1).onEvent.onmessage({ ...data, generation: 8 })
}
afterEach(() => {
  app?.unmount()
  document.body.replaceChildren()
  app = undefined
  handlers.clear()
  firstLogin = false
  vi.resetAllMocks()
  vi.unstubAllGlobals()
})
test('somente a edição fixa restaura alertas do formato anterior sem ativar prévia', async () => {
  await mount()
  localStorage.setItem('sac:alerts:7:4', JSON.stringify({ enabled: true, sound: true, preview: false }))
  app!.unmount()
  await mount()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: false, preview: false })
  app!.unmount()
  await mount(7, 4, cmd => cmd === 'edition' ? { name: 'Atendimento', origin: 'https://a.test', fixed: true } : undefined)
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, sound: true, preview: false })
})


test('primeiro acesso pede permissão uma vez e liga alertas sem som nem prévia', async () => {
  firstLogin = true
  await mount()
  expect(calls('enable_alerts')).toHaveLength(1)
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, sound: false, preview: false, source: 'both' })
  app!.unmount()
  await mount()
  expect(calls('enable_alerts')).toHaveLength(1)
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, sound: false, preview: false })
  app!.unmount()
  await mount(7, 3)
  expect(calls('enable_alerts')).toHaveLength(2)
})

test('recusa no primeiro acesso mantém alertas desligados e não repete o pedido', async () => {
  firstLogin = true
  await mount(7, 4, cmd => cmd === 'enable_alerts' ? Promise.reject('negado') : undefined)
  expect(calls('enable_alerts')).toHaveLength(1)
  expect(calls('configure_alerts').every(item => !item.enabled && !item.preview)).toBe(true)
  await click('Configurações')
  expect(check(0).checked).toBe(false)
  expect(check(0).disabled).toBe(false)
  expect(dialog().textContent).toContain('Permissão negada')
  app!.unmount()
  await mount(7, 4, cmd => cmd === 'enable_alerts' ? Promise.reject('negado') : undefined)
  expect(calls('enable_alerts')).toHaveLength(1)
})

test('fora do primeiro acesso, permissão apenas por gesto; negação não habilita nem revela conteúdo', async () => {
  await mount(7, 4, cmd => cmd === 'enable_alerts' ? Promise.reject('negado') : undefined)
  await click('Configurações')
  expect(calls('enable_alerts')).toEqual([])
  check(0).click()
  await settle()
  expect(check(0).checked).toBe(false)
  expect(check(2).disabled).toBe(true)
  expect(check(5).disabled).toBe(true)
  expect(dialog().textContent).toContain('Permissão negada')
  expect(calls('configure_alerts').every(item => !item.enabled && !item.preview)).toBe(true)
  check(6).click()
  await settle()
  expect(calls('set_autostart')).toEqual([{ enabled: true }])
})

test('consentimento e som persistem por agente e conta, prévia opt-in; histórico e replay não geram alertas Vue', async () => {
  await mount()
  await click('Configurações')
  check(0).click()
  await settle()
  check(4).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, preview: false, sound: true, conversationId: null })
  dialog().close()
  await select(0)
  expect(calls('configure_alerts').at(-1)).toMatchObject({ generation: 8, conversationId: 41 })
  const before = ipc.invoke.mock.calls.length
  for (let i = 0; i < 2; i++) cable({ kind: 'message', message: { id: 5, conversationId: 41, kind: 'incoming', createdAt: 1, text: 'Olá', author: 'Pessoa' } })
  await settle()
  expect(ipc.invoke.mock.calls.slice(before).filter(([name]) => /alert|notify/.test(name))).toEqual([])
  await click('Avisos')
  expect(dialog().textContent).toContain('Avisos pessoais não lidos: 6')
  expect(dialog().textContent).toContain('Total de mensagens não lidas indisponível')
  expect(calls('configure_alerts').at(-1).conversationId).toBeNull()
  app!.unmount()
  await mount(7, 4, cmd => cmd === 'edition' ? { name: 'Chatwoot Desktop', origin: 'https://a.test:8443', fixed: false } : undefined)
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: false, sound: false, preview: false })
  for (const [user, account, enabled] of [[8, 4, false], [7, 3, false], [7, 4, true]] as const) {
    app!.unmount()
    await mount(user, account)
    expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled, sound: enabled, preview: false })
  }
  expect(calls('enable_alerts')).toHaveLength(1)
  await click('Configurações')
  check(5).click()
  await settle()
  expect(calls('configure_alerts').at(-1).preview).toBe(true)
  check(0).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: false, sound: false, preview: false })
  handlers.get('desktop-open')!({ payload: { generation: 8, conversationId: 99 } })
  expect(dialog().open).toBe(true)
})

test('preferências antigas mantêm toda mensagem recebida e a troca de origem persiste', async () => {
  await mount()
  localStorage.setItem(alertsKey, JSON.stringify({ enabled: true, sound: false, preview: false }))
  app!.unmount()
  await mount()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, source: 'messages' })
  await click('Configurações')
  expect(dialog().textContent).toContain('Origem dos alertas')
  expect([1, 2, 3].map(index => check(index).checked)).toEqual([true, false, false])
  check(3).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, source: 'both' })
  expect(JSON.parse(localStorage.getItem(alertsKey)!)).toMatchObject({ enabled: true, source: 'both' })
  check(0).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: false, source: 'both' })
  expect(check(1).disabled).toBe(true)
})

test('primeira ativação avisa pelas duas origens e mostra a falha do comando', async () => {
  let reason: string | undefined
  await mount(7, 4, cmd => reason && cmd === 'configure_alerts' ? Promise.reject(reason) : undefined)
  await click('Configurações')
  check(0).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, source: 'both' })
  expect(check(3).checked).toBe(true)
  reason = 'Não foi possível ler suas preferências de notificação do Chatwoot.'
  check(2).click()
  await settle()
  expect(calls('configure_alerts').at(-1)).toMatchObject({ enabled: true, source: 'personal' })
  expect(dialog().textContent).toContain(reason)
  expect(JSON.parse(localStorage.getItem(alertsKey)!).source).toBe('personal')
  reason = 'stale'
  check(1).click()
  await settle()
  expect(dialog().textContent).toContain('Não foi possível confirmar os alertas')
  expect(dialog().textContent).not.toContain('stale')
})

test('aviso pessoal pelo canal atualiza a contagem sem recarregar', async () => {
  await mount()
  await click('Avisos')
  expect(dialog().textContent).toContain('Avisos pessoais não lidos: 6')
  cable({ kind: 'notice', unreadCount: 9 })
  await settle()
  expect(dialog().textContent).toContain('Avisos pessoais não lidos: 9')
  expect(calls('unread_notifications')).toHaveLength(1)
})

test('clique revalidado abre fora da fila; geração antiga, sessão encerrada e login não acionam conversa nem instalação', async () => {
  await mount()
  const open = handlers.get('desktop-open')!
  await click('Configurações')
  check(0).click()
  await settle()
  for (const generation of [7, 8]) open({ payload: { generation, conversationId: 99 } })
  await settle()
  expect(calls('conversation_detail')).toEqual([{ generation: 8, conversationId: 99 }])
  expect(document.querySelector('.sac-work-head')?.textContent).toContain('Pessoa 99')
  await click('Sair da conta')
  open({ payload: { generation: 8, conversationId: 41 } })
  await settle()
  expect(calls('conversation_detail')).toHaveLength(1)
  expect(handlers.size).toBe(0)
  expect(button('Instalar atualização')).toBeUndefined()
  expect(calls('install_update')).toEqual([])
})

test('rascunho privado em outra conversa bloqueia a instalação e nenhuma atualização força reinício', async () => {
  let finish!: () => void
  const installing = new Promise<void>(done => { finish = done })
  await mount(7, 4, cmd => cmd === 'install_update' ? installing : undefined)
  await select(0)
  await click('Nota privada')
  await type('Nota pendente')
  await click('Resposta')
  await select(1)
  await click('Configurações')
  expect(button('Instalar atualização').disabled).toBe(true)
  dialog().close()
  await select(0)
  await click('Nota privada')
  await type('')
  await click('Configurações')
  await click('Instalar atualização')
  expect(calls('install_update')).toEqual([{ busy: false }])
  expect(document.querySelector('.sac-workspace')?.hasAttribute('inert')).toBe(true)
  expect(button('Fechar').disabled).toBe(true)
  finish()
  await settle()
  expect(dialog().textContent).toContain('Atualização instalada')
  expect(calls('quit_app')).toEqual([])
})

test('envio em curso e falha de outra conversa mantêm proteção mesmo com editor já limpo', async () => {
  let fail!: () => void
  const sending = new Promise<never>((_, reject) => { fail = () => reject('failed') })
  await mount(7, 4, cmd => cmd === 'send_message' ? sending : undefined)
  await select(0)
  await type('Resposta')
  await click('Enviar')
  expect(calls('send_message')).toHaveLength(1)
  await select(1)
  await click('Configurações')
  expect(button('Instalar atualização').disabled).toBe(true)
  fail()
  await settle()
  expect(button('Instalar atualização').disabled).toBe(true)
})

test('microfone, anexo e upload adiam atualização', async () => {
  vi.stubGlobal('MediaRecorder', class {
    static isTypeSupported() { return true }
    state = 'recording'
    stream = { getTracks: () => [] }
    start = vi.fn()
    stop = vi.fn()
  })
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia: async () => ({ getTracks: () => [] }) } })
  await mount(7, 4, cmd => cmd === 'begin_upload' ? new Promise(() => {}) : undefined)
  await select(0)
  await click('Gravar áudio')
  expect(button('Parar e revisar')).toBeTruthy()
  await click('Configurações')
  expect(button('Instalar atualização').disabled).toBe(true)
  check(0).click()
  await settle()
  handlers.get('desktop-open')!({ payload: { generation: 8, conversationId: 42 } })
  await settle()
  expect(button('Abrir alerta').disabled).toBe(true)
  expect(button('Parar e revisar')).toBeTruthy()
  await click('Cancelar gravação')
  const input = document.querySelector('input[type=file]')!
  Object.defineProperty(input, 'files', { value: [new File(['%PDF-1234'], 'teste.pdf', { type: 'application/pdf' })] })
  input.dispatchEvent(new Event('change'))
  await vi.waitFor(() => expect(button('Remover anexo')).toBeTruthy())
  await click('Configurações')
  expect(button('Instalar atualização').disabled).toBe(true)
  dialog().close()
  await click('Enviar')
  expect(calls('begin_upload')).toHaveLength(1)
  await click('Configurações')
  expect(button('Instalar atualização').disabled).toBe(true)
})

test('manifesto indisponível ou instalação recusada não força saída nem deixa a estação travada', async () => {
  await mount(7, 4, cmd => cmd === 'install_update' ? Promise.reject('Assinatura inválida') : undefined)
  await click('Configurações')
  const notify = handlers.get('update-status')!
  for (const state of ['disabled', 'managed', 'error']) {
    notify({ payload: { state, version: null } })
    await settle()
    expect(button('Instalar atualização')).toBeUndefined()
  }
  notify({ payload: { state: 'available', version: '2.0.0' } })
  await settle()
  await click('Instalar atualização')
  expect(dialog().textContent).toContain('Assinatura inválida')
  expect(document.querySelector('.sac-workspace')?.hasAttribute('inert')).toBe(false)
  expect(calls('quit_app')).toEqual([])
})

test('revogação em segundo plano apaga a conversa ou a sessão apenas na geração ativa', async () => {
  let expired = false
  await mount(7, 4, cmd => expired && cmd === 'restore_session' ? { kind: 'signedOut' } : undefined)
  await select(0)
  await type('Conteúdo privado')
  const deny = handlers.get('desktop-forbidden')!
  const expire = handlers.get('desktop-session')!
  deny({ payload: { generation: 7, conversationId: 41 } })
  expire({ payload: { generation: 7 } })
  await settle()
  expect(document.querySelector<HTMLTextAreaElement>('#sac-draft')?.value).toBe('Conteúdo privado')
  deny({ payload: { generation: 8, conversationId: 41 } })
  await settle()
  expect(document.querySelector('#sac-draft')).toBeNull()
  expect(document.body.textContent).not.toContain('Pessoa 41')
  expect(document.body.textContent).toContain('Pessoa 42')
  expired = true
  expire({ payload: { generation: 8 } })
  await settle()
  expect(calls('stop_cable')).toEqual([{ generation: 8 }])
  expect(document.querySelector('#login-password')).not.toBeNull()
  expect(document.body.textContent).not.toContain('Pessoa 42')
})
