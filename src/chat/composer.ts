import { shallowRef } from 'vue'
import type { Session } from '../api'
import { preferenceKey, scopedKey } from '../preferences'
import type { Msg } from './model'

export type PendingMessage = {
  conversationId: number; echoId: string; text: string; private: boolean
  attachment: boolean; replyTo?: number; replaces?: number
  state: 'sending' | 'accepted' | 'failed' | 'uncertain'; reconciled: boolean
}

function* storageKeys(prefix: string) {
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i)
    if (key?.startsWith(prefix)) yield key
  }
}

export function hasPendingSend(): boolean {
  try {
    const prefix = scopedKey('sac.')
    for (const key of storageKeys(prefix)) {
      if (key.includes('.pending-send.', prefix.length)) return true
    }
    return false
  } catch {
    return true
  }
}

export function useComposer(session: Session, replace: (message: Msg, original: number) => void) {
  const pending = shallowRef<PendingMessage[]>([])
  const lastSent = shallowRef<{ conversationId: number; id: number }>()
  const cursors = new Map<string, number | null>()
  const prefix = preferenceKey(session, 'pending-send.')
  const storageError = shallowRef('')
  const unavailable = 'Não foi possível proteger o envio. Verifique o armazenamento local e reinicie o aplicativo.'
  try {
    for (const key of storageKeys(prefix)) {
      const conversationId = Number(key.slice(prefix.length))
      const { echoId, private: isPrivate, cursor } = JSON.parse(localStorage.getItem(key)!)
      if (!Number.isSafeInteger(conversationId) || conversationId <= 0 || key !== prefix + conversationId ||
          typeof echoId !== 'string' || !/^[0-9a-f-]{36}$/.test(echoId) || cursors.has(echoId) ||
          typeof isPrivate !== 'boolean' || cursor !== null && (!Number.isSafeInteger(cursor) || cursor <= 0)) {
        throw new Error('Aviso de envio inválido')
      }
      cursors.set(echoId, cursor)
      pending.value.push({ conversationId, echoId, private: isPrivate, text: '', attachment: false, state: 'uncertain', reconciled: false })
    }
  } catch {
    storageError.value = unavailable
  }

  function begin(conversationId: number, text: string, isPrivate: boolean, cursor: number | null, attachment: boolean, replyTo?: number, replaces?: number) {
    const echoId = crypto.randomUUID()
    if (storageError.value) return
    try {
      const key = prefix + conversationId
      if (localStorage.getItem(key) != null) throw new Error('Envio anterior pendente')
      const warning = JSON.stringify({ echoId, private: isPrivate, cursor })
      localStorage.setItem(key, warning)
      if (localStorage.getItem(key) !== warning) throw new Error('Aviso não gravado')
    } catch {
      storageError.value = unavailable
      return
    }
    pending.value = [...pending.value, { conversationId, echoId, text, private: isPrivate, attachment, replyTo, replaces, state: 'sending', reconciled: false }]
    cursors.set(echoId, cursor)
    return echoId
  }
  function clearWarning(echoId: string) {
    const item = pending.value.find(item => item.echoId === echoId)
    if (!item || item.state === 'failed') return
    try {
      localStorage.removeItem(prefix + item.conversationId)
    } catch {
      storageError.value = unavailable
    }
  }
  function update(echoId: string, state: PendingMessage['state'], reconciled = false) {
    if (state === 'failed') clearWarning(echoId)
    pending.value = pending.value.map(item => item.echoId === echoId ? { ...item, state, reconciled } : item)
  }
  function remove(echoId: string) {
    clearWarning(echoId)
    cursors.delete(echoId)
    pending.value = pending.value.filter(item => item.echoId !== echoId)
  }
  function accept(message: Msg) {
    if (!message.echoId) return
    const item = pending.value.find(item => item.echoId === message.echoId && item.conversationId === message.conversationId &&
      message.kind === (item.private ? 'note' : 'outgoing'))
    if (!item) return
    remove(item.echoId)
    if (item.state === 'sending' && !message.deleted && message.status !== 'failed') {
      lastSent.value = { conversationId: message.conversationId, id: message.id }
    }
    if (!message.deleted && item.replyTo) message.replyTo ??= item.replyTo
    if (item.replaces && item.state !== 'failed') replace(message, item.replaces)
  }
  function redact(id?: number) {
    pending.value = pending.value.flatMap<PendingMessage>(item => {
      if (id !== undefined && item.conversationId !== id) return item
      if (item.state === 'failed') {
        cursors.delete(item.echoId)
        return []
      }
      return { ...item, text: '', attachment: false, replyTo: undefined, replaces: undefined, state: 'uncertain', reconciled: false }
    })
  }
  return { pending, cursors, storageError, lastSent, begin, update, accept, remove, redact }
}
