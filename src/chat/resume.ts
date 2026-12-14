import { inject, provide, reactive, shallowReactive, type InjectionKey } from 'vue'
import type { Session } from '../api'
import { preferenceKey } from '../preferences'
import type { DraftMode } from './model'

type Draft = { mode: DraftMode; reply: string; note: string; quoteId?: number; editing: Partial<Record<DraftMode, number>> }
class Resume {
  search = ''
  page = 0
  queueTop = 0
  conversationId: number | null = null
  inThread = false
  drafts = reactive(new Map<number, Draft>())
  positions = new Map<number, { id: number; offset: number }>()
}
type Accounts = Map<string, Resume>
const accountsKey: InjectionKey<Accounts> = Symbol('accounts')

// Keep customer text inside this login, never in WebView storage.
export function provideResume() {
  const accounts = shallowReactive<Accounts>(new Map())
  provide(accountsKey, accounts)
  return (session?: Session) => {
    if (!session) return accounts.clear()
    const allowed = new Set(session.accounts.map(({ id }) => preferenceKey({ ...session, accountId: id }, 'resume')))
    for (const key of accounts.keys()) if (!allowed.has(key)) accounts.delete(key)
  }
}

export function useResume(session: Session) {
  const accounts = inject(accountsKey, null)
  const key = preferenceKey(session, 'resume')
  const state = accounts?.get(key) ?? new Resume()
  accounts?.set(key, state)
  return state
}

export function useDraftGuard(current: Resume) {
  const accounts = inject(accountsKey, null)
  return () => {
    for (const state of accounts?.values() ?? [current]) {
      for (const draft of state.drafts.values()) if (draft.reply || draft.note || draft.quoteId !== undefined) return true
    }
    return false
  }
}
