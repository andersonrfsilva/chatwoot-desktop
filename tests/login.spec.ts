import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App as VueApp } from 'vue'
import App from '../src/App.vue'
import type { AuthResult, Edition } from '../src/api'

const native = vi.hoisted(() => ({ isTauri: vi.fn(), invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => native)
vi.mock('../src/chat/DesktopDesk.vue', () => {
  return {
    default: defineComponent({
      props: { session: { type: Object, required: true }, theme: String },
      emits: ['switchAccount', 'logout', 'diagnostics', 'update:theme'],
      setup: (props, { emit }) => () => h('main', { 'data-station': '' }, [
        h('h1', props.session.accountId === 1 ? 'Fila da conta A' : 'Fila da conta B'),
        h('input', { 'aria-label': 'Rascunho' }),
        h('button', { onClick: () => emit('update:theme', 'light') }, `Tema da estação: ${props.theme}`),
        h('button', { onClick: () => emit('switchAccount', props.session.accountId === 1 ? 2 : 1) }, 'Trocar conta'),
        h('button', { onClick: () => emit('diagnostics') }, 'Diagnóstico da estação'),
        h('button', { onClick: () => emit('logout') }, 'Sair da estação'),
      ]),
    }),
  }
})

const signedOut = { kind: 'signedOut' } as const
const signedIn = (accountId = 1, generation = 1, persistent = true): AuthResult => ({
  kind: 'signedIn',
  session: { userId: 9, name: 'Agente sintético', accountId, generation, persistent, accounts: [{ id: 1, name: 'A' }, { id: 2, name: 'B' }] },
})
let app: VueApp | undefined

const generic = { name: 'Chatwoot Desktop', origin: 'https://a.example.test', fixed: false }

function mount(restore: AuthResult | Promise<AuthResult> = signedOut, edition: Edition = generic) {
  native.isTauri.mockReturnValue(true)
  native.invoke.mockResolvedValueOnce(edition)
  if (edition.origin) native.invoke.mockReturnValueOnce(Promise.resolve(restore))
  const host = document.createElement('div')
  document.body.append(host)
  app = createApp(App)
  app.mount(host)
  return userEvent.setup()
}

function field(id: string) {
  const input = document.querySelector<HTMLInputElement>(`#${id}`)
  if (!input) throw new Error(`Campo ausente: ${id}`)
  return input
}

function button(text: string) {
  const control = [...document.querySelectorAll('button')].find(element => element.textContent?.trim() === text)
  if (!control) throw new Error(`Botão ausente: ${text}`)
  return control
}

function deferred() {
  let resolve!: (value: AuthResult) => void
  let reject!: (reason: string) => void
  // Node 20 and the ES2022 target do not provide Promise.withResolvers.
  const promise = new Promise<AuthResult>((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}

async function submit(user: UserEvent, remember = false) {
  await vi.waitFor(() => expect(document.querySelector('#login-email')).not.toBeNull())
  await user.type(field('login-email'), 'agente@example.test')
  await user.type(field('login-password'), 'senha-de-teste')
  if (remember) await user.click(document.querySelector<HTMLInputElement>('input[type="checkbox"]')!)
  field('login-password').focus()
  await user.keyboard('{Enter}')
}

afterEach(() => {
  app?.unmount()
  document.body.replaceChildren()
  delete document.documentElement.dataset.theme
  vi.unstubAllGlobals()
  vi.resetAllMocks()
})

test('exige raiz HTTPS e confirmação antes de reiniciar, sem restaurar ou pedir senha', async () => {
  const user = mount(signedOut, { ...generic, origin: null })
  await vi.waitFor(() => expect(document.activeElement?.id).toBe('server-url'))
  const input = field('server-url')
  for (const address of ['http://a.test', 'https://u:p@a.test', 'https://a.test/?', 'https://a.test#', 'https://a.test/..',
    'https://a.test:0', 'https://a.test:65536', 'https://127.1', 'https://0x7f000001', 'https://a..test', 'https://-a.test']) {
    await user.clear(input)
    await user.type(input, address)
    await user.click(button('Verificar endereço'))
    expect(input.getAttribute('aria-invalid')).toBe('true')
    expect(document.querySelector('#login-password')).toBeNull()
  }
  await user.clear(input)
  await user.type(input, 'https://B.example.test:8443/')
  await user.click(button('Verificar endereço'))
  expect(document.querySelector('[role=status]')?.textContent).toContain('b.example.test:8443')
  expect(native.invoke.mock.calls).toEqual([['edition', {}]])
  native.invoke.mockRejectedValueOnce('Servidor recusado.')
  await user.click(button('Confirmar e reiniciar'))
  expect(native.invoke).toHaveBeenLastCalledWith('select_server', { origin: 'https://b.example.test:8443' })
  expect(document.querySelector('[role=alert]')?.textContent).toContain('Servidor recusado.')
  await user.clear(input)
  await user.type(input, 'HTTPS://B.example.test:443/')
  await user.click(button('Verificar endereço'))
  await user.click(button('Confirmar e reiniciar'))
  expect(native.invoke).toHaveBeenLastCalledWith('select_server', { origin: 'https://b.example.test' })
  expect(document.querySelector('#login-password')).toBeNull()
  expect(button('Reiniciando…').disabled).toBe(true)
})

test('edição fixa identifica a instância e não oferece troca', async () => {
  mount(signedOut, { ...generic, fixed: true, name: 'Atendimento de teste' })
  await vi.waitFor(() => expect(field('login-email')).toBeTruthy())
  expect(document.body.textContent).toContain('Atendimento de teste')
  expect(document.body.textContent).toContain('a.example.test:443')
  expect(document.body.textContent).not.toContain('Trocar servidor')
})

test('não restaura sessão nem abre login com origem inválida da edição', async () => {
  mount(signedIn(), { ...generic, origin: 'http://a.test' })
  await vi.waitFor(() => expect(document.body.textContent).toContain('Servidor não confirmado'))
  expect(native.invoke.mock.calls).toEqual([['edition', {}]])
  expect(document.querySelector('#login-password, [data-station]')).toBeNull()
})

test('só permite trocar após sair e descarta credenciais ao abrir a escolha', async () => {
  vi.stubGlobal('localStorage', { length: 0, getItem: () => null, setItem: vi.fn() })
  const user = mount(signedIn())
  await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
  expect(document.body.textContent).not.toContain('Trocar servidor')
  native.invoke.mockResolvedValueOnce(signedOut)
  await user.click(button('Sair da estação'))
  await user.type(field('login-password'), 'senha-de-teste')
  await user.click(button('Trocar servidor'))
  expect(document.querySelector('#login-password')).toBeNull()
  expect(field('server-url').value).toBe('')
  await user.click(button('Cancelar'))
  expect(field('login-password').value).toBe('')
  expect(native.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(['edition', 'restore_session', 'logout'])
})

test('bloqueia troca se não puder consultar os avisos de envio', async () => {
  vi.stubGlobal('localStorage', undefined)
  const user = mount()
  await vi.waitFor(() => expect(field('login-email')).toBeTruthy())
  await user.click(button('Trocar servidor'))
  expect(document.querySelector('[role=alert]')?.textContent).toContain('Troca bloqueada')
  expect(document.querySelector('#server-url')).toBeNull()
})

test('completa MFA por app após erro, usando código de recuperação por teclado', async () => {
  const user = mount()
  native.invoke.mockResolvedValueOnce({ kind: 'mfa', channel: 'app' })
    .mockRejectedValueOnce('Código inválido ou expirado.')
    .mockResolvedValueOnce(signedIn())
  await nextTick()
  await submit(user, true)
  expect(native.invoke).toHaveBeenCalledWith('login', { email: 'agente@example.test', password: 'senha-de-teste', remember: true })
  expect(document.body.textContent).toContain('aplicativo autenticador')
  expect(document.activeElement).toBe(field('login-code'))
  expect(document.querySelector('[data-station]')).toBeNull()
  await user.keyboard('111111{Enter}')
  expect(native.invoke).toHaveBeenLastCalledWith('verify_mfa', { code: '111111', backup: false })
  expect(document.querySelector('[role="alert"]')?.textContent).toContain('Código inválido ou expirado.')
  expect(field('login-code').value).toBe('')
  expect(document.activeElement).toBe(field('login-code'))
  await user.click(button('Usar código de recuperação'))
  expect(document.activeElement).toBe(field('login-code'))
  await user.keyboard('recovery-code{Enter}')
  expect(native.invoke).toHaveBeenLastCalledWith('verify_mfa', { code: 'recovery-code', backup: true })
  expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta A')
})

test('mostra MFA por e-mail e encaminha configuração obrigatória para a web', async () => {
  const user = mount()
  native.invoke.mockResolvedValueOnce({ kind: 'mfa', channel: 'email' })
    .mockResolvedValueOnce({ kind: 'setup' })
    .mockResolvedValueOnce(signedOut)
  await nextTick()
  await submit(user)
  expect(document.body.textContent).toContain('código enviado ao seu e-mail')
  expect(document.body.textContent).not.toContain('Usar código de recuperação')
  await user.keyboard('111111{Enter}')
  expect(native.invoke).toHaveBeenLastCalledWith('verify_mfa', { code: '111111', backup: false })
  expect(document.body.textContent).toContain(generic.origin)
  expect(document.activeElement?.textContent).toBe('Configure a autenticação')
  expect(document.querySelector('[data-station]')).toBeNull()
  await user.click(button('Voltar ao login'))
  expect(native.invoke).toHaveBeenLastCalledWith('logout', {})
  expect(field('login-password').value).toBe('')
})

test('restaura apenas a conta confirmada e sai mesmo sem revogação remota', async () => {
  const restore = deferred()
  const user = mount(restore.promise)
  expect(document.querySelector('[data-station]')).toBeNull()
  expect(document.body.textContent).toContain('Verificando sessão')
  await vi.waitFor(() => expect(native.invoke).toHaveBeenCalledWith('restore_session', {}))
  restore.resolve(signedIn(2, 7))
  await vi.waitFor(() => expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta B'))
  native.invoke.mockResolvedValueOnce({ kind: 'signedOut', warning: 'A revogação remota não foi confirmada.' })
  await user.click(button('Sair da estação'))
  expect(document.querySelector('[data-station]')).toBeNull()
  expect(document.querySelector('[role="status"]')?.textContent).toContain('A revogação remota não foi confirmada.')
})

test('cofre indisponível permite sessão transitória com aviso', async () => {
  const user = mount({ kind: 'signedOut', warning: 'O cofre do sistema está indisponível.' })
  await vi.waitFor(() => expect(document.querySelector('[role="status"]')?.textContent).toContain('cofre do sistema'))
  native.invoke.mockResolvedValueOnce(signedIn(1, 1, false))
  await submit(user, true)
  expect(document.querySelector('[role="status"]')?.textContent).toContain('Esta sessão termina ao fechar o aplicativo.')
  expect(document.querySelector('[data-station]')).not.toBeNull()
})

test('troca A/B/A descarta a estação anterior e não abre recursos durante a confirmação', async () => {
  const user = mount(signedIn(1, 6))
  await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
  await user.type(document.querySelector<HTMLInputElement>('[aria-label="Rascunho"]')!, 'rascunho da conta A')
  const switching = deferred()
  native.invoke.mockReturnValueOnce(switching.promise)
  await user.click(button('Trocar conta'))
  expect(native.invoke).toHaveBeenLastCalledWith('switch_account', { accountId: 2, generation: 6 })
  expect(document.querySelector('[data-station]')).toBeNull()
  switching.resolve(signedIn(2, 7))
  await vi.waitFor(() => expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta B'))
  native.invoke.mockResolvedValueOnce(signedIn(1, 8))
  await user.click(button('Trocar conta'))
  expect(native.invoke).toHaveBeenLastCalledWith('switch_account', { accountId: 1, generation: 7 })
  expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta A')
  expect(document.querySelector<HTMLInputElement>('[aria-label="Rascunho"]')?.value).toBe('')
})

test('troca sem perfil confirmado bloqueia ambos os espaços até sair', async () => {
  const user = mount(signedIn())
  await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
  native.invoke.mockRejectedValueOnce('Não foi possível confirmar a conta.').mockResolvedValueOnce(signedOut)
  await user.click(button('Trocar conta'))
  expect(document.querySelector('[data-station]')).toBeNull()
  expect(document.activeElement?.textContent).toBe('Conta não confirmada')
  await user.click(button('Sair'))
  expect(native.invoke).toHaveBeenLastCalledWith('logout', {})
  expect(field('login-password').value).toBe('')
})

test('Sair do aplicativo está acessível sem bandeja no login e com conta não confirmada', async () => {
  const user = mount(Promise.reject('Sem acesso ao perfil'))
  await vi.waitFor(() => expect(document.querySelector('h1')?.textContent).toBe('Conta não confirmada'))
  native.invoke.mockRejectedValueOnce('falha').mockResolvedValueOnce(signedOut).mockResolvedValueOnce(undefined)
  await user.click(button('Sair do aplicativo'))
  expect(native.invoke).toHaveBeenLastCalledWith('quit_app')
  expect(document.querySelector('[role=alert]')?.textContent).toContain('Não foi possível sair')
  await user.click(button('Sair'))
  expect(field('login-password').value).toBe('')
  await user.click(button('Sair do aplicativo'))
  expect(native.invoke).toHaveBeenLastCalledWith('quit_app')
})

test('mantém o aviso nativo ao reabrir apenas a conta confirmada numa troca frustrada', async () => {
  const user = mount(signedIn())
  await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
  native.invoke.mockResolvedValueOnce({ ...signedIn(1, 4, false), warning: 'Não foi possível apagar a credencial anterior.' })
  await user.click(button('Trocar conta'))
  const notice = document.querySelector('[role="status"]')?.textContent
  expect(notice).toContain('Não foi possível apagar a credencial anterior.')
  expect(notice).toContain('A troca não foi confirmada.')
  expect(notice).not.toContain('O cofre do sistema está indisponível.')
  expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta A')
})

test.each(['restauração', 'troca'] as const)('revalida perfil após falha de %s sem mostrar conta ainda não confirmada', async origin => {
  const restore = deferred()
  const user = mount(origin === 'restauração' ? restore.promise : signedIn())
  if (origin === 'restauração') restore.reject('Não foi possível consultar o perfil.')
  else {
    await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
    native.invoke.mockRejectedValueOnce('Não foi possível consultar o perfil.')
    await user.click(button('Trocar conta'))
  }
  await vi.waitFor(() => expect(document.querySelector('[role="alert"]')?.textContent).toContain('consultar o perfil'))
  expect(document.querySelector('[data-station], #login-email')).toBeNull()
  const retry = deferred()
  native.invoke.mockReturnValueOnce(retry.promise)
  await user.click(button('Repetir verificação'))
  expect(native.invoke).toHaveBeenLastCalledWith('restore_session', {})
  expect(document.querySelector('[data-station], #login-email')).toBeNull()
  retry.resolve(signedIn(2, 3, false))
  await vi.waitFor(() => expect(document.querySelector('[data-station] h1')?.textContent).toBe('Fila da conta B'))
  if (origin === 'troca') expect(document.querySelector('[role="status"]')?.textContent).toContain('cofre do sistema')
})

test('sincroniza o tema entre login, estação e diagnóstico', async () => {
  const user = mount()
  await vi.waitFor(() => expect(document.querySelector('#login-email')).not.toBeNull())
  await user.selectOptions(document.querySelector('select')!, 'dark')
  expect(document.documentElement.dataset.theme).toBe('dark')
  native.invoke.mockResolvedValueOnce(signedIn())
  await submit(user)
  await user.click(button('Tema da estação: dark'))
  expect(document.documentElement.dataset.theme).toBe('light')
  await user.click(button('Diagnóstico da estação'))
  expect(document.querySelector('select')?.value).toBe('light')
  await user.selectOptions(document.querySelector('select')!, 'system')
  await user.click(button('Voltar'))
  expect(document.documentElement.dataset.theme).toBe('system')
  expect(button('Tema da estação: system')).toBeTruthy()
})

test.each(['sucesso', 'erro'] as const)('ignora resultado antigo após sair durante troca: %s', async outcome => {
  const user = mount(signedIn())
  await vi.waitFor(() => expect(document.querySelector('[data-station]')).not.toBeNull())
  const switching = deferred()
  native.invoke.mockReturnValueOnce(switching.promise).mockResolvedValueOnce(signedOut)
  await user.click(button('Trocar conta'))
  await user.click(button('Sair'))
  if (outcome === 'sucesso') switching.resolve(signedIn(2, 2))
  else switching.reject('A sessão anterior expirou.')
  await switching.promise.catch(() => undefined)
  await nextTick()
  expect(document.querySelector('[data-station]')).toBeNull()
  expect(document.querySelector('[role="alert"]')).toBeNull()
  expect(field('login-email').value).toBe('')
})

test('diagnóstico retorna o foco ao controle de origem no login e na estação', async () => {
  const user = mount()
  await vi.waitFor(() => expect(document.activeElement?.textContent).toBe('Entrar na estação'))
  const fromLogin = button('Diagnóstico do aplicativo')
  await user.click(fromLogin)
  expect(document.activeElement).toBe(document.querySelector('.diagnostics h1'))
  await user.click(button('Voltar'))
  expect(document.activeElement).toBe(fromLogin)

  native.invoke.mockResolvedValueOnce(signedIn())
  await submit(user)
  const fromStation = button('Diagnóstico da estação')
  await user.click(fromStation)
  expect(document.activeElement).toBe(document.querySelector('.diagnostics h1'))
  await user.click(button('Voltar'))
  expect(document.activeElement).toBe(fromStation)
})
