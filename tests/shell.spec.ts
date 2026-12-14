import userEvent from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import { createApp, nextTick } from 'vue'
import Diagnostics from '../src/auth/Diagnostics.vue'

const native = vi.hoisted(() => ({ isTauri: vi.fn(), invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => native)

let app: ReturnType<typeof createApp> | undefined

function mount() {
  const host = document.createElement('div')
  document.body.append(host)
  app = createApp(Diagnostics)
  app.mount(host)
  return userEvent.setup()
}

afterEach(() => {
  app?.unmount()
  document.body.replaceChildren()
  vi.unstubAllGlobals()
  vi.resetAllMocks()
  vi.useRealTimers()
})

test('começa no título, salta para os testes e só solicita microfone por teclado', async () => {
  const getUserMedia = vi.fn().mockRejectedValue(new DOMException('', 'NotAllowedError'))
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
  vi.stubGlobal('MediaRecorder', class {})
  const user = mount()

  expect(document.activeElement).toBe(document.querySelector('h1'))
  expect(getUserMedia).not.toHaveBeenCalled()
  await user.tab({ shift: true })
  expect(document.activeElement).toBe(document.querySelector('a'))
  await user.keyboard('{Enter}')
  expect(document.activeElement).toBe(document.querySelector('main'))
  await user.tab()
  expect(document.activeElement?.textContent).toContain('Gravar teste de áudio')
  await user.keyboard(' ')

  expect(getUserMedia).toHaveBeenCalledOnce()
  expect(document.querySelector('[role="status"]')?.textContent).toContain('Acesso ao microfone negado')
})

test('aciona e remove a bandeja com Enter sem perder o foco', async () => {
  native.isTauri.mockReturnValue(true)
  native.invoke.mockResolvedValue(undefined)
  const user = mount()
  await user.tab()
  await user.tab()
  const button = document.activeElement
  expect(button?.textContent).toContain('Mostrar ícone de teste')
  await user.keyboard('{Enter}')
  await nextTick()
  expect(native.invoke).toHaveBeenLastCalledWith('diagnosticar_bandeja', { mostrar: true })
  expect(document.activeElement).toBe(button)
  expect(button?.textContent).toContain('Remover ícone de teste')
  await user.keyboard('{Enter}')
  expect(native.invoke).toHaveBeenLastCalledWith('diagnosticar_bandeja', { mostrar: false })
  expect(document.activeElement).toBe(button)
})

test('encerra a captura e disponibiliza a gravação local para reprodução', async () => {
  vi.useFakeTimers()
  const stop = vi.fn()
  const createObjectURL = vi.fn(() => 'blob:http://localhost/ensaio')
  const revokeObjectURL = vi.fn()
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL, revokeObjectURL }))
  vi.stubGlobal('navigator', {
    mediaDevices: { getUserMedia: vi.fn().mockResolvedValue({ getTracks: () => [{ stop }] }) },
  })
  vi.stubGlobal('MediaRecorder', class {
    state = 'inactive'
    ondataavailable?: (event: { data: Blob }) => void
    onstop?: () => void

    start() { this.state = 'recording' }

    stop() {
      this.state = 'inactive'
      this.ondataavailable?.({ data: new Blob(['som'], { type: 'audio/webm' }) })
      this.onstop?.()
    }
  })
  mount()
  document.querySelector('button')?.click()
  await vi.advanceTimersByTimeAsync(3000)

  expect(stop).toHaveBeenCalledOnce()
  const audio = document.querySelector('audio')
  expect(audio?.src).toBe('blob:http://localhost/ensaio')
  expect(audio?.controls).toBe(true)
  expect(document.querySelector('code')?.textContent).toBe('audio/webm')
  app?.unmount()
  app = undefined
  expect(revokeObjectURL).toHaveBeenCalledWith('blob:http://localhost/ensaio')
})
