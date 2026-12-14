import { shallowRef, ref } from 'vue'
import type { Msg } from './model'

const WINDOW = 400
const statusOrder: Record<string, number> = { sent: 0, failed: 1, delivered: 2, read: 3 }
const order = (a: Msg, b: Msg) => a.createdAt - b.createdAt || a.id - b.id

export async function walkAfter(cursor: number, read: (after: number) => Promise<Msg[]>, apply: (batch: Msg[], cursor: number) => void, current: () => boolean) {
  while (current()) {
    const batch = await read(cursor)
    if (!current()) return false
    if (!batch.length) return true
    const next = batch.reduce((max, msg) => Math.max(max, msg.id), cursor)
    if (next === cursor) return false
    apply(batch, next)
    cursor = next
  }
  return false
}

export function useThread(accept: (msg: Msg) => void) {
  const messages = shallowRef<Msg[]>([])
  const hasOlder = ref(false)
  const hasNewer = ref(false)
  const olderLoading = ref(false)
  const atTail = ref(false)
  let revision = 0
  const liveChanges = new Map<number, number>()
  let restCursor: number | null = null
  let before: number | null = null
  function merge(batch: Msg[], direction: 'older' | 'newer' | 'latest', snapshot = revision, live = false) {
    const byId = new Map(messages.value.map(msg => [msg.id, msg]))
    for (const msg of batch) {
      accept(msg)
      if (direction === 'newer' && hasNewer.value && !byId.has(msg.id)) continue
      const old = byId.get(msg.id)
      if (live) liveChanges.set(msg.id, ++revision)
      if (!old) {
        byId.set(msg.id, msg)
        continue
      }
      const previousStatus = old.status && statusOrder[old.status]
      const nextStatus = msg.status && statusOrder[msg.status]
      const changed = !live && (liveChanges.get(msg.id) ?? 0) > snapshot
      const status = !msg.status || changed && typeof nextStatus !== 'number' ||
        typeof previousStatus === 'number' && typeof nextStatus === 'number' && previousStatus > nextStatus
        ? old.status : msg.status
      byId.set(msg.id, { ...(changed ? old : msg), echoId: msg.echoId ?? old.echoId, status })
    }
    const sorted = [...byId.values()].sort(order)
    const keepOlder = direction === 'older' || direction === 'newer' && !atTail.value && messages.value.length > 0
    if (sorted.length > WINDOW) {
      if (keepOlder) {
        hasNewer.value = true
        sorted.length = WINDOW
      } else {
        hasOlder.value = true
        sorted.splice(0, sorted.length - WINDOW)
        before = sorted.reduce((min, msg) => Math.min(min, msg.id), Infinity)
      }
    }
    for (const msg of sorted) byId.delete(msg.id)
    for (const id of byId.keys()) liveChanges.delete(id)
    messages.value = sorted
  }
  function latest(batch: Msg[], snapshot: number, replace: boolean) {
    if (replace) {
      hasNewer.value = false
      hasOlder.value = batch.length > 0
      before = batch.length ? batch.reduce((min, msg) => Math.min(min, msg.id), Infinity) : null
      // Retain live arrivals during the latest read, but do not bridge an old window with a gap.
      const ids = new Set(batch.map(msg => msg.id))
      messages.value = messages.value.filter(msg => ids.has(msg.id) || (liveChanges.get(msg.id) ?? 0) > snapshot)
      const retained = new Set(messages.value.map(msg => msg.id))
      for (const id of liveChanges.keys()) if (!retained.has(id)) liveChanges.delete(id)
    }
    merge(batch, replace ? 'latest' : 'newer')
  }
  function older(batch: Msg[], snapshot: number) {
    const cursor = before
    if (cursor === null) return false
    const next = batch.reduce((min, msg) => Math.min(min, msg.id), cursor)
    hasOlder.value = next < cursor
    before = next
    merge(batch, 'older', snapshot)
    return !batch.length || next < cursor
  }
  function clear() {
    messages.value = []
    hasOlder.value = hasNewer.value = olderLoading.value = atTail.value = false
    before = restCursor = null
    liveChanges.clear()
  }
  // No version on the wire: discard a raced response and read again, even for a duplicate ID.
  async function stable(read: () => Promise<Msg[]>, current: () => boolean) {
    for (let attempt = 0; attempt < 3 && current(); attempt++) {
      const snapshot = revision
      const batch = await read()
      if (snapshot === revision) return batch
    }
    throw new Error('Leitura interrompida')
  }
  return {
    messages, hasOlder, hasNewer, olderLoading, atTail, merge, latest, older, clear, stable,
    invalidate() { ++revision },
    get revision() { return revision },
    get cursor() { return restCursor },
    set cursor(value) { restCursor = value },
    get before() { return before },
  }
}
