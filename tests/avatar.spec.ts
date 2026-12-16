import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { createApp, h, nextTick, ref, type App } from 'vue'
import Avatar from '../src/chat/Avatar.vue'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => native)
const mounted = new Set<App>()
const originalURL = URL
let id: number
const createURL = vi.fn<(blob: Blob) => string>(() => `blob:test-${++id}`)
const revokeURL = vi.fn<(url: string) => void>()
const photo = Uint8Array.of(0x89).buffer

beforeEach(() => {
  id = 0
  vi.useFakeTimers()
  vi.stubGlobal('URL', class extends originalURL {
    static createObjectURL = createURL
    static revokeObjectURL = revokeURL
  })
})
afterEach(() => {
  for (const app of mounted) app.unmount()
  mounted.clear()
  native.invoke.mockReset()
  createURL.mockClear()
  revokeURL.mockReset()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

function mount(generation = ref(1), avatar = ref('avatar')) {
  const host = document.createElement('div')
  const app = createApp(() => h(Avatar, { generation: generation.value, avatar: avatar.value, name: 'Ana Silva', tone: 1 }))
  app.mount(host)
  mounted.add(app)
  return { host, unmount() { app.unmount(); mounted.delete(app) } }
}

test('dois avatares compartilham o download, mas revogam URLs independentes', async () => {
  let resolve!: (value: ArrayBuffer) => void
  const downloading = new Promise<ArrayBuffer>(yes => { resolve = yes })
  native.invoke.mockReturnValue(downloading)
  const queue = mount(), header = mount()
  expect(native.invoke).toHaveBeenCalledExactlyOnceWith('download_avatar', { generation: 1, avatar: 'avatar' })
  expect(queue.host.textContent).toBe('AS')
  expect(header.host.textContent).toBe('AS')
  resolve(photo)
  await vi.advanceTimersByTimeAsync(0)
  expect(header.host.querySelector('img')?.src).toBe('blob:test-2')
  expect(queue.host.querySelector('img')?.src).toBe('blob:test-1')
  queue.unmount()
  expect(revokeURL.mock.calls).toEqual([['blob:test-1']])
  expect(header.host.querySelector('img')?.src).toBe('blob:test-2')
  header.unmount()
  expect(revokeURL.mock.calls).toEqual([['blob:test-1'], ['blob:test-2']])
  const remounted = mount()
  expect(native.invoke).toHaveBeenCalledTimes(2)
  await vi.advanceTimersByTimeAsync(0)
  expect(remounted.host.querySelector('img')?.src).toBe('blob:test-3')
})

test('troca de geração descarta download antigo e falha mantém as iniciais', async () => {
  let resolveOld!: (value: ArrayBuffer) => void
  let rejectNew!: (error: Error) => void
  native.invoke.mockReturnValueOnce(new Promise<ArrayBuffer>(yes => { resolveOld = yes }))
    .mockReturnValueOnce(new Promise<ArrayBuffer>((_, no) => { rejectNew = no }))
    .mockResolvedValueOnce(photo)
  const generation = ref(1), avatar = ref('avatar')
  const { host, unmount } = mount(generation, avatar)
  generation.value++
  await nextTick()
  expect(native.invoke).toHaveBeenLastCalledWith('download_avatar', { generation: 2, avatar: 'avatar' })
  expect(host.textContent).toBe('AS')
  rejectNew(new Error('indisponível'))
  await vi.advanceTimersByTimeAsync(0)
  expect(host.textContent).toBe('AS')
  expect(createURL).not.toHaveBeenCalled()
  avatar.value = 'nova-foto'
  await vi.advanceTimersByTimeAsync(0)
  expect(host.querySelector('img')?.src).toBe('blob:test-1')
  expect(createURL).toHaveBeenCalledTimes(1)
  resolveOld(photo)
  await vi.advanceTimersByTimeAsync(0)
  expect(createURL).toHaveBeenCalledTimes(1)
  expect(host.querySelector('img')?.src).toBe('blob:test-1')
  unmount()
  expect(revokeURL.mock.calls).toEqual([['blob:test-1']])
})
