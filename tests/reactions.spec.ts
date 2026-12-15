import { expect, test, vi } from 'vitest'
import { createApp, nextTick, reactive } from 'vue'
import Thread from '../src/chat/Thread.vue'
import type { Message, Reaction } from '../src/chat/model'
import { summarize } from '../src/chat/reactions'

function event(id: number, kind: Reaction['kind'], emoji: string, fields: Partial<Reaction> = {}) {
  return { id, kind: 'note' as const, replyTo: 3, createdAt: id, reaction: { kind, emoji, actor: 'self', ...fields } }
}

test('pedido não confirma; falha na remoção conserva a reação aplicada', () => {
  const request = event(10, 'request', '👍')
  const applied = event(11, 'confirmed', '👍', { request_id: 10 })
  const remove = event(12, 'request', '')
  expect(summarize([request]).get(3)).toMatchObject({ self: undefined, pending: '👍', pendingSince: 10 })
  expect(summarize([remove, applied, request]).get(3)).toMatchObject({ self: '👍', pending: '' })
  expect(summarize([applied, remove, event(13, 'failed', '', { request_id: 12 })]).get(3))
    .toMatchObject({ self: '👍', pending: undefined, failed: true })
})

test('confirmação atrasada não desfaz remoção nem encerra outro pedido', () => {
  const late = event(15, 'confirmed', '👍', { request_id: 10 })
  const request = event(12, 'request', '')
  expect(summarize([late, request]).get(3)?.pending).toBe('')
  expect(summarize([late, event(14, 'confirmed', '', { request_id: 12 }), request]).get(3))
    .toMatchObject({ self: undefined, pending: undefined, failed: false })
})

test('conta uma reação por autor e alvo; remoção barra evento antigo mesmo após troca', () => {
  const first = event(10, 'received', '🔥', { actor: 'a', label: 'Ana', timestamp_ms: 100 })
  const second = event(11, 'received', '🔥', { actor: 'b', label: 'Bia', timestamp_ms: 20 })
  expect(summarize([first, first, second]).get(3)?.chips.get('🔥')).toEqual(['Ana', 'Bia'])
  const states = summarize([first, second, { ...first, replyTo: 4 },
    event(12, 'received', '🙏', { actor: 'b', label: 'Bia', timestamp_ms: 30 }),
    event(13, 'received', '', { actor: 'a', timestamp_ms: 200 }),
    event(14, 'received', '👍', { actor: 'a', timestamp_ms: 150 })])
  expect(states.get(3)?.chips).toEqual(new Map([['🙏', ['Bia']]]))
  expect(states.get(4)?.chips.get('🔥')).toEqual(['Ana'])
})

test('histórico oculta os registros, preserva nota comum e avisa após um minuto sem confirmação', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(10000)
  const original: Message = { id: 3, kind: 'incoming', author: 'Ana', text: 'Olá', time: '10:00', day: 'Hoje' }
  const data = reactive({ state: 'ready' as const, messages: [
    original, { ...original, id: 4, kind: 'note' as const, text: 'Reagiu com 👍' },
    { ...original, ...event(10, 'request', '👍'), text: 'Pedido privado' },
  ] as Message[] })
  const root = document.createElement('div')
  const app = createApp(Thread, { data, active: true, conversationId: 41, generation: 1, live: true, canReact: true })
  try {
    app.mount(root)
    expect(root.querySelectorAll('[aria-label="Reagir"]')).toHaveLength(1)
    expect(root.textContent).toContain('Reagiu com 👍')
    expect(root.textContent).not.toContain('Pedido privado')
    expect(root.textContent).toContain('Aguardando confirmação')
    await vi.advanceTimersByTimeAsync(60000)
    expect(root.textContent).toContain('Sem confirmação')
    data.messages.push({ ...original, ...event(11, 'confirmed', '👍', { request_id: 10 }) })
    await nextTick()
    expect(root.textContent).not.toContain('Sem confirmação')
    expect(root.querySelector('[title="Você"]')?.textContent).toContain('👍 1')
  } finally {
    app.unmount()
    vi.useRealTimers()
  }
})
