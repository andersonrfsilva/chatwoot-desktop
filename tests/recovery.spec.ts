import { afterEach, expect, test, vi } from 'vitest'
import { effectScope, type EffectScope } from 'vue'
import { useDesk } from '../src/chat/queue'
import { hasPendingSend } from '../src/chat/composer'
import { configureEdition, edition } from '../src/preferences'
import type { CableEvent, Msg } from '../src/chat/model'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ ...native, Channel: class { constructor(public onmessage: unknown) {} } }))
const scopes: EffectScope[] = []
afterEach(() => {
  for (const scope of scopes.splice(0)) scope.stop()
  native.invoke.mockReset()
  vi.restoreAllMocks()
  localStorage.clear()
})
function msg(id: number, fields: Partial<Msg> = {}): Msg {
  return { id, conversationId: 41, author: 'Teste', text: `Texto ${id}`, kind: 'outgoing', status: 'sent', createdAt: id, ...fields }
}
type Args = { generation: number; conversationId: number; after: number | null; before: number | null; cursor: number; echoId: string }
function calls(command: string) {
  return native.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args)
}
async function open(handle: (command: string, args: Args) => unknown, generation = 1, pending = false) {
  native.invoke.mockImplementation(async (command, args) => {
    const value = handle(command, args)
    if (value !== undefined) return value
    const row = { id: args.conversationId ?? 41, canReply: true, unread: 2 }
    switch (command) {
      case 'list_conversations': return [row]
      case 'conversation_detail': return row
      case 'unread_notifications': return 7
      case 'checkpoint': return null
      case 'conversation_messages': return args.after === null ? [msg(5)] : []
      default: return []
    }
  })
  const scope = effectScope()
  scopes.push(scope)
  const desk = scope.run(() => useDesk({ generation, accountId: generation, userId: 7, name: 'Teste', accounts: [], persistent: false }, vi.fn()))!
  function emit(kind: CableEvent['kind'], message?: Msg) {
    calls('start_cable').at(-1).onEvent.onmessage({ generation, kind, message })
  }
  emit('online')
  desk.select(41)
  await vi.waitFor(() => {
    if (pending) expect(desk.threadLoading.value).toBe(false)
    expect(desk.canSend.value).toBe(!pending)
  })
  return { desk, emit, scope }
}

test('queda só do socket: retoma na segunda página, rejeita cursor repetido e converge com sobreposição e edições antigas', async () => {
  let recovering = false, attempt = 0
  const rest = [1, 2, 3, 4, 5, 14, 25, 98, 900].map(id => msg(id))
  const { desk, emit } = await open((command, { after, before }) => {
    if (command !== 'conversation_messages') return
    if (!recovering) return rest.slice(0, 5)
    if (before !== null) return rest.filter(m => m.id < before).slice(-2)
    if (after === null) return rest.slice(-2)
    if (after === 5) return [msg(14), msg(5), msg(14)]
    if (after === 14) {
      if (++attempt === 1) return Promise.reject('failed')
      if (attempt === 2) return [msg(14)]
      return [msg(14), msg(25)]
    }
    return rest.filter(m => m.id > after).slice(0, 1)
  })
  emit('message', msg(900))
  emit('offline')
  expect(desk.canSend.value).toBe(false)
  rest[1] = msg(2, { text: 'Edição perdida', status: 'read' })
  recovering = true
  emit('online')
  await vi.waitFor(() => expect(desk.threadError.value).toBe('failed'))
  expect(calls('conversation_messages').map(a => a.after)).toEqual([null, 5, 14])
  await desk.refresh()
  expect(desk.threadError.value).toBe('failed')
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([5, 14])
  await desk.refresh()
  expect(desk.messages.value).toEqual(rest)
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([5, 14, 25, 98, 900])
  expect(desk.canSend.value).toBe(true)
})

function historyPage(history: Msg[], { after, before }: Args) {
  if (after !== null && before !== null) return history.filter(m => m.id >= after && m.id < before).slice(0, 1000)
  if (after !== null) return history.filter(m => m.id > after).slice(0, 100)
  return history.filter(m => before === null || m.id < before).slice(-20)
}

const unorderedHistory = Array.from({ length: 125 }, (_, i) =>
  msg(i === 104 ? 6 : i === 0 ? 2000 : 10 + i * 3, { createdAt: i + 6 }))

test('ordem por data diverge do ID: reconexão inclui a lacuna antes do checkpoint', async () => {
  const initial = msg(5)
  let recovering = false
  const persisted: number[] = []
  const { desk, emit } = await open((cmd, args) => {
    if (cmd === 'checkpoint') {
      if (recovering && !desk.messages.value.some(m => m.id === 6)) persisted.push(args.cursor)
      return null
    }
    if (cmd === 'conversation_messages') return historyPage(recovering ? [initial, ...unorderedHistory] : [initial], args)
  })
  recovering = true
  emit('offline')
  emit('online')
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  expect(desk.messages.value.map(m => m.id)).toEqual([initial, ...unorderedHistory].map(m => m.id))
  expect(persisted.every(id => id < 6)).toBe(true)
  expect(calls('checkpoint').at(-1)?.cursor).toBe(2000)
})

test.each(['after', 'before'] as const)('lote de 100: não avança se servidor ignora %s', async ignored => {
  let recovering = false
  const history = [msg(5), ...unorderedHistory.slice(0, 100)]
  const { desk } = await open((cmd, args) => {
    if (cmd !== 'conversation_messages') return
    const bounds = args.after !== null && args.before !== null ? { ...args, [ignored]: null } : args
    return historyPage(recovering ? history : history.slice(0, 1), bounds)
  })
  recovering = true
  await desk.refresh()
  expect(desk.canSend.value).toBe(false)
  expect(desk.threadError.value).toBe('failed')
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([5])
})

test.each(['falha', 'troca de visita'])('intervalo truncado mantém só a fronteira comprovada após %s', async interruption => {
  const history = [msg(5), msg(5000, { createdAt: 6 }), msg(6, { createdAt: 7 }),
    ...Array.from({ length: 1000 }, (_, i) => msg(3000 + i))]
  let recovering = false
  let resolve!: (batch: Msg[]) => void
  const slow = new Promise<Msg[]>(yes => { resolve = yes })
  const { desk } = await open((cmd, args) => {
    if (cmd !== 'conversation_messages') return
    if (args.conversationId === 42) return [msg(8, { conversationId: 42 })]
    if (args.before === 5000 && args.after === 2503) {
      return interruption === 'falha' ? Promise.reject('failed') : slow
    }
    return historyPage(recovering ? history : history.slice(0, 1), args)
  })
  recovering = true
  const work = desk.refresh()
  if (interruption === 'troca de visita') {
    await vi.waitFor(() => expect(calls('conversation_messages').at(-1)).toMatchObject({ after: 2503, before: 5000 }))
    desk.select(42)
    resolve(history.slice(-1000))
  }
  await work
  const checkpoints = calls('checkpoint').filter(a => a.conversationId === 41)
  expect(checkpoints.map(a => a.cursor)).toEqual([5, 6])
  if (interruption === 'falha') {
    expect(desk.threadError.value).toBe('failed')
    expect(desk.messages.value.map(m => m.id)).toEqual([5, 6])
    expect(desk.canSend.value).toBe(false)
  } else {
    await vi.waitFor(() => expect(desk.messages.value.map(m => m.id)).toEqual([8]))
  }
})

test('reconcilia do zero quando a primeira página por data omite o eco', async () => {
  let history: Msg[] = []
  const { desk } = await open((cmd, args) => {
    if (cmd === 'conversation_messages') return historyPage(history, args)
    if (cmd === 'send_message') {
      history = unorderedHistory.map(m => m.id === 6 ? { ...m, echoId: args.echoId } : m)
      return Promise.reject('uncertain')
    }
  })
  expect(desk.send('Resposta', false)).toBe(true)
  await vi.waitFor(() => expect(desk.pending.value).toHaveLength(0))
  expect(calls('conversation_messages')).toContainEqual(expect.objectContaining({ after: 0, before: null }))
  expect(calls('checkpoint').some(a => a.cursor === 0)).toBe(false)
  expect(hasPendingSend()).toBe(false)
  expect(calls('send_message')).toHaveLength(1)
})

test('retomada e rede não duplicam assinatura; só após confirmação atualiza fila, avisos e leitura', async () => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible')
  let count = 3
  const { desk, emit } = await open(command => {
    if (command === 'unread_notifications') return count
    if (command === 'mark_seen') return { id: 41, unread: 0 }
  })
  const old = calls('start_cable')[0].onEvent
  document.dispatchEvent(new Event('resume'))
  window.dispatchEvent(new Event('online'))
  old.onmessage({ generation: 1, kind: 'online' })
  expect(calls('start_cable')).toHaveLength(2)
  expect(calls('list_conversations')).toHaveLength(1)
  expect(desk.unreadNotifications.value).toBeNull()
  count = 8
  desk.setAtTail(true)
  emit('online')
  await vi.waitFor(() => expect(desk.rows.value[0]?.unread).toBe(0))
  expect(desk.unreadNotifications.value).toBe(8)
  expect(calls('list_conversations')).toHaveLength(2)
  emit('offline')
  window.dispatchEvent(new Event('online'))
  expect(calls('start_cable')).toHaveLength(3)
})

test('evento sobre o mesmo ID concorre com REST sem versão: relê sem aplicar a resposta antiga', async () => {
  let resolve!: (messages: Msg[]) => void
  const slow = new Promise<Msg[]>(yes => { resolve = yes })
  let reads = 0
  const edited = msg(5, { text: 'Versão recente', status: 'delivered' })
  const { desk, emit } = await open((command, { after }) => {
    if (command === 'conversation_messages' && after === null) return [[msg(5)], slow, [edited]][reads++]
  })
  const work = desk.refresh()
  await vi.waitFor(() => expect(reads).toBe(2))
  emit('message', edited)
  resolve([msg(5)])
  await work
  expect(reads).toBe(3)
  expect(desk.messages.value).toEqual([edited])
})

test.each(['conta', 'janela'])('retorno de outra %s não grava checkpoint nem reaplica conteúdo', async kind => {
  let resolve!: (messages: Msg[]) => void
  const slow = new Promise<Msg[]>(yes => { resolve = yes })
  const a = await open((cmd, args) => {
    if (cmd === 'conversation_messages' && args.after === 5) return slow
    if (cmd === 'conversation_messages' && args.conversationId === 42) return [msg(8, { conversationId: 42 })]
  })
  const work = a.desk.refresh()
  await vi.waitFor(() => expect(calls('conversation_messages').at(-1).after).toBe(5))
  if (kind === 'conta') a.scope.stop()
  else a.desk.select(42)
  const next = kind === 'conta' ? await open(() => undefined, 2) : a
  resolve([msg(999)])
  await work
  await vi.waitFor(() => expect(next.desk.messages.value.map(m => m.id)).toEqual([kind === 'conta' ? 5 : 8]))
  expect(calls('checkpoint').some(a => a.cursor === 999)).toBe(false)
})

test('página de outra conversa ou cauda sem a lacuna não confirma avanço; retomada parte do último REST', async () => {
  let step = 0
  const { desk } = await open((cmd, { after }) => {
    if (cmd !== 'conversation_messages' || step === 0) return
    if (after === null) return [msg(5), msg(15)]
    if (step === 1) return [msg(15, { conversationId: 42 })]
    return step === 3 && after === 5 ? [msg(15)] : []
  })
  for (step = 1; step <= 2; step++) {
    await desk.refresh()
    expect(desk.threadError.value).toBe('failed')
    expect(calls('checkpoint').map(a => a.cursor)).toEqual([5])
  }
  await desk.refresh()
  expect(desk.canSend.value).toBe(true)
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([5, 15])
})

test('janela deslocada não confirma páginas descartadas até retornar à ponta', async () => {
  let recovered = false
  const all = Array.from({ length: 401 }, (_, i) => msg(i + 1))
  const { desk } = await open((cmd, { after, before }) => {
    if (cmd !== 'conversation_messages') return
    if (before !== null) return all.slice(0, before - 1)
    if (after !== null) return all.slice(after)
    return recovered ? all.slice(-2) : all.slice(0, 400)
  })
  recovered = true
  await desk.refresh()
  expect(desk.hasNewer.value).toBe(true)
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([400])
  await desk.returnToTail()
  expect(desk.messages.value).toEqual(all.slice(-2))
  expect(calls('checkpoint').map(a => a.cursor)).toEqual([400, 401])
})

test('disco cheio não bloqueia envio; reinício com cursor à frente ou cache descartado carrega janela real sem replay', async () => {
  const a = await open(cmd => {
    if (cmd === 'checkpoint') return Promise.reject('disk full')
    if (cmd === 'send_message') return msg(9)
  })
  expect(a.desk.send('Uma vez', false)).toBe(true)
  await vi.waitFor(() => expect(a.desk.messages.value.at(-1)?.id).toBe(9))
  a.scope.stop()
  for (const previous of [900, null]) {
    const b = await open((cmd, args) => {
      if (cmd === 'checkpoint') return previous
      if (cmd === 'conversation_messages' && args.after === null) return [msg(5), msg(9)]
    })
    expect(b.desk.messages.value.map(m => m.id)).toEqual([5, 9])
    b.scope.stop()
  }
  expect(calls('conversation_messages').map(a => a.after)).toEqual([null, null, 9, null, null])
  expect(calls('send_message')).toHaveLength(1)
})

test('reconfere envio incerto da conversa inativa sem misturar janelas ou repetir POST', async () => {
  let echoId = '', accepted = false
  const { desk, emit } = await open((cmd, args) => {
    if (cmd === 'send_message') { echoId = args.echoId; return Promise.reject('uncertain') }
    if (cmd !== 'conversation_messages') return
    if (args.conversationId === 42) return args.after === null ? [msg(2, { conversationId: 42 })] : []
    if (accepted && args.after === 5) return [msg(7, { echoId })]
    if (accepted && args.after === null) return [msg(12)]
  })
  desk.send('Texto', false)
  await vi.waitFor(() => expect(desk.pending.value[0]?.reconciled).toBe(true))
  desk.select(42)
  await vi.waitFor(() => expect(desk.canSend.value).toBe(true))
  emit('offline')
  accepted = true
  emit('online')
  await vi.waitFor(() => expect(desk.pending.value).toHaveLength(0))
  expect(desk.messages.value.map(m => m.id)).toEqual([2])
  desk.select(41)
  await vi.waitFor(() => expect(desk.messages.value.map(m => m.id)).toEqual([12]))
  expect(calls('send_message')).toHaveLength(1)
})

test('queda antes da resposta preserva só o aviso na origem e conta certas até conferência humana', async () => {
  const initial = edition
  const server = (host: string) => configureEdition({ ...initial, origin: `https://${host}.example`, fixed: false })
  try {
    server('a')
    let protectedAtDispatch = false
    const first = await open(cmd => {
      if (cmd === 'send_message') {
        protectedAtDispatch = hasPendingSend()
        return new Promise<never>(() => {})
      }
    })
    expect(first.desk.send('Nota confidencial', true, undefined, 'arquivo-secreto')).toBe(true)
    expect(protectedAtDispatch).toBe(true)
    const [{ echoId }] = calls('send_message')
    expect(JSON.stringify(localStorage)).not.toMatch(/Nota confidencial|arquivo-secreto/)
    first.scope.stop()
    server('b')
    expect(hasPendingSend()).toBe(false)
    const other = await open(() => undefined)
    expect(other.desk.pending.value).toEqual([])
    other.scope.stop()
    server('a')
    const account = await open(() => undefined, 2)
    expect(account.desk.pending.value).toEqual([])
    expect(hasPendingSend()).toBe(true)
    account.scope.stop()
    const { desk, emit } = await open((cmd, args) => {
      if (cmd === 'conversation_messages' && args.after !== null) return Promise.reject('failed')
    }, 1, true)
    expect(desk.pending.value).toMatchObject([{ echoId, private: true, text: '', state: 'uncertain', reconciled: false }])
    desk.dismiss(echoId)
    expect(hasPendingSend()).toBe(true)
    emit('message', msg(7, { echoId }))
    emit('message', msg(8, { kind: 'note', text: 'Nota confidencial' }))
    expect(desk.send('Nota confidencial', true)).toBe(false)
    expect(hasPendingSend()).toBe(true)
    native.invoke.mockImplementation(async cmd => cmd === 'conversation_messages' ? [] : undefined)
    await desk.reconcile()
    expect(desk.pending.value[0].reconciled).toBe(true)
    expect(desk.send('Nota confidencial', true)).toBe(false)
    desk.dismiss(echoId)
    expect(hasPendingSend()).toBe(false)
    expect(desk.canSend.value).toBe(true)
    expect(calls('send_message')).toHaveLength(1)
  } finally {
    configureEdition(initial)
  }
})

test('após reinício, só o eco correto na conversa certa libera uma nova ação', async () => {
  const first = await open(cmd => cmd === 'send_message' ? new Promise<never>(() => {}) : undefined)
  first.desk.send('Resposta', false)
  first.scope.stop()
  const [{ echoId }] = calls('send_message')
  const { desk, emit } = await open(() => undefined, 1, true)
  emit('message', msg(6, { echoId, conversationId: 42 }))
  expect(hasPendingSend()).toBe(true)
  emit('message', msg(7, { echoId }))
  expect(hasPendingSend()).toBe(false)
  expect(desk.canSend.value).toBe(true)
  expect(calls('send_message')).toHaveLength(1)
})

test.each([false, true])('conversa inicialmente vazia: encontra eco antigo (reinício: %s)', async restart => {
  let echoId = ''
  const latest = Array.from({ length: 20 }, (_, i) => msg(i + 2))
  const { desk, scope } = await open((cmd, args) => {
    if (cmd === 'send_message') {
      echoId = args.echoId
      return restart ? new Promise<never>(() => {}) : Promise.reject('uncertain')
    }
    if (cmd === 'conversation_messages') {
      if (!echoId) return []
      if (args.after === 0) return [msg(1, { echoId }), ...latest]
      return args.after === null ? latest : []
    }
  })
  expect(desk.send('Resposta', false)).toBe(true)
  if (restart) {
    scope.stop()
    await open((cmd, { after }) => cmd === 'conversation_messages'
      ? after === null ? latest : after === 0 ? [msg(1, { echoId }), ...latest] : []
      : undefined)
  }
  await vi.waitFor(() => expect(hasPendingSend()).toBe(false))
  expect(calls('conversation_messages')).toContainEqual(expect.objectContaining({ after: 0 }))
  expect(calls('send_message')).toHaveLength(1)
})

test.each([0, null])('conversa inicialmente vazia: dispensa exige conferência (cursor: %s)', async cursor => {
  const first = await open(cmd => {
    if (cmd === 'conversation_messages') return []
    if (cmd === 'send_message') return new Promise<never>(() => {})
  })
  expect(first.desk.send('Resposta', false)).toBe(true)
  first.scope.stop()
  const [{ echoId }] = calls('send_message')
  if (cursor === null) {
    const key = Object.keys(localStorage).find(key => key.includes('pending-send.'))!
    localStorage.setItem(key, JSON.stringify({ echoId, private: false, cursor }))
  }
  let reachable = false
  const { desk } = await open((cmd, { after }) => {
    if (cmd !== 'conversation_messages') return
    if (after === 0 && !reachable) return Promise.reject('failed')
    return []
  }, 1, true)
  await desk.reconcile()
  expect(desk.pending.value[0]?.reconciled).toBe(cursor === null)
  if (cursor === 0) {
    desk.dismiss(echoId)
    expect(hasPendingSend()).toBe(true)
    reachable = true
    await desk.reconcile()
  }
  expect(desk.pending.value[0]?.reconciled).toBe(true)
  expect(desk.canSend.value).toBe(false)
  desk.dismiss(echoId)
  expect(hasPendingSend()).toBe(false)
  expect(calls('send_message')).toHaveLength(1)
})

test('sem gravação do aviso o envio não chega ao transporte', async () => {
  const { desk } = await open(() => undefined)
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('disco cheio') })
  expect(desk.send('Rascunho', false)).toBe(false)
  expect(desk.storageError.value).toContain('armazenamento local')
  expect(calls('send_message')).toHaveLength(0)
})
