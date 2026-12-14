import type { Edition, Session } from './api'
import { ref } from 'vue'

export const fontSize = ref(100)

export let edition: Edition = { name: 'Chatwoot Desktop', origin: null, fixed: false }

export function configureEdition(metadata: Edition) {
  edition = metadata
}

export function scopedKey(key: string) {
  return edition.fixed ? key : `chatwoot:${edition.origin ?? 'preview'}:${key}`
}

export function preferenceKey({ userId, accountId }: Session, name: string) {
  return scopedKey(`sac.${userId}.${accountId}.${name}`)
}

export function readPreference(key: string) {
  try { return localStorage.getItem(key) } catch { return null }
}

export function savePreference(key: string, value: string) {
  try { localStorage.setItem(key, value) } catch { /* A preferência continua válida nesta sessão. */ }
}
