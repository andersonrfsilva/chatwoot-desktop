import { Channel, invoke } from '@tauri-apps/api/core'
import type { AssignmentOptions, CableEvent, Choice, ContactHistory, ConversationChange, DeskFilter, Msg, Row } from './chat/model'

export type Session = {
  avatar?: string
  userId: number
  name: string
  accountId: number
  accounts: { id: number; name: string }[]
  generation: number
  persistent: boolean
}

export type Edition = { name: string; origin: string | null; fixed: boolean }

export const serverApi = {
  edition: () => invoke<Edition>('edition', {}),
  select: (origin: string) => invoke<void>('select_server', { origin }),
}

export type AuthResult =
  | { kind: 'signedIn'; session: Session; warning?: string }
  | { kind: 'mfa'; channel: 'app' | 'email' }
  | { kind: 'setup' }
  | { kind: 'signedOut'; warning?: string }

export const auth = {
  restore: () => invoke<AuthResult>('restore_session', {}),
  login: (email: string, password: string, remember: boolean) =>
    invoke<AuthResult>('login', { email, password, remember }),
  verify: (code: string, backup: boolean) => invoke<AuthResult>('verify_mfa', { code, backup }),
  switchAccount: (accountId: number, generation: number) =>
    invoke<AuthResult>('switch_account', { accountId, generation }),
  logout: () => invoke<AuthResult>('logout', {}),
}

export const deskApi = {
  react: (generation: number, conversationId: number, messageId: number, emoji: string) =>
    invoke<Msg>('react_message', { generation, conversationId, messageId, emoji }),
  checkpoint: (generation: number, conversationId: number, cursor: number) =>
    invoke<number | null>('checkpoint', { generation, conversationId, cursor }),
  unreadNotifications: (generation: number) => invoke<number>('unread_notifications', { generation }),
  list: (generation: number, requestId: number, page: number, filter: DeskFilter, inboxId: number | null, search: string) =>
    invoke<Row[]>('list_conversations', { generation, requestId, page, filter, inboxId, search }),
  inboxes: (generation: number) => invoke<Choice[]>('list_inboxes', { generation }),
  detail: (generation: number, conversationId: number) =>
    invoke<Row>('conversation_detail', { generation, conversationId }),
  history: (generation: number, contactId: number) =>
    invoke<ContactHistory>('contact_history', { generation, contactId }),
  renameContact: (generation: number, conversationId: number, contactId: number, name: string) =>
    invoke<string>('rename_contact', { generation, conversationId, contactId, name }),
  messages: (generation: number, conversationId: number, before: number | null, after: number | null) =>
    invoke<Msg[]>('conversation_messages', { generation, conversationId, before, after }),
  deleteMessage: (generation: number, conversationId: number, messageId: number) =>
    invoke<void>('delete_message', { generation, conversationId, messageId }),
  seen: (generation: number, conversationId: number) =>
    invoke<{ id: number; unread: number }>('mark_seen', { generation, conversationId }),
  options: (generation: number, conversationId: number) =>
    invoke<AssignmentOptions>('assignment_options', { generation, conversationId }),
  change: (generation: number, conversationId: number, change: ConversationChange) =>
    invoke<Row>('change_conversation', { generation, conversationId, change }),
  send: (generation: number, conversationId: number, text: string, isPrivate: boolean, echoId: string, replyTo?: number, uploadId?: string) =>
    invoke<Msg>('send_message', { generation, conversationId, text, private: isPrivate, echoId, replyTo, uploadId }),
  start: (generation: number, onEvent: Channel<CableEvent>) => invoke<void>('start_cable', { generation, onEvent }),
  stop: (generation: number) => invoke<void>('stop_cable', { generation }),
}

export type AlertSource = 'messages' | 'personal' | 'both'
export type AlertPrefs = { enabled: boolean; sound: boolean; preview: boolean; source: AlertSource }
export type UpdateStatus = {
  state: 'disabled' | 'managed' | 'checking' | 'current' | 'available' | 'error' | 'installing' | 'installed'
  version: string | null
}
export const desktopApi = {
  settings: () => invoke<{ autostart: boolean | null; tray: boolean }>('desktop_settings'),
  autostart: (enabled: boolean) => invoke<void>('set_autostart', { enabled }),
  permit: () => invoke<void>('enable_alerts'),
  configure: (generation: number, conversationId: number | null, prefs: AlertPrefs) =>
    invoke<void>('configure_alerts', { generation, conversationId, ...prefs }),
  quit: () => invoke<void>('quit_app'),
  status: () => invoke<UpdateStatus>('update_status'),
  install: (busy: boolean) => invoke<void>('install_update', { busy }),
}
