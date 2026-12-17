export type LoadState = 'unavailable' | 'loading' | 'ready' | 'error' | 'forbidden'
export type Connection = 'unavailable' | 'connecting' | 'online' | 'offline' | 'rejected'
export type DraftMode = 'reply' | 'note'
export type Choice = { id: number; name: string; reactions?: boolean }
export type QueueQuery = { search: string; filter: 'mine' | 'all' | 'pending'; inboxId: number | null }
export type Conversation = {
  inboxId?: number
  avatar?: string
  id: number; name: string; inbox: string; preview: string; time: string; unread: number
  status: string; canReply: boolean
  team?: string; assignee?: string; labels?: string[]
}
export type AssignmentOptions = { agents: Choice[]; teams: Choice[]; labels: string[] }
export type ConversationChange =
  | { kind: 'agent' | 'team'; id: number }
  | { kind: 'status'; status: 'resolved' | 'open' }
  | { kind: 'label'; label: string; add: boolean }
export type Attachment = { id: number; name: string; kind: string; size?: number }
export type Reaction = {
  kind: 'request' | 'confirmed' | 'failed' | 'received'
  actor: string; emoji: string; label?: string; request_id?: number; timestamp_ms?: number
}
export type Message = {
  id: number; author: string; text: string; time: string; day: string
  kind: 'incoming' | 'outgoing' | 'note' | 'activity'
  status?: string
  senderId?: number; deleted?: boolean; hasText?: boolean
  replyTo?: number; attachments?: Attachment[]; reaction?: Reaction
}
export type Contact = {
  email?: string; phone?: string; team?: string; assignee?: string; labels: string[]
  history: { id: number; subject: string; date: string; status: string }[]
}
export type ThreadData = {
  state: LoadState; messages: readonly Message[]; contact?: Contact
  sentId?: number; isDeleted?: (conversationId: number, messageId: number) => boolean
}
export type SendIntent = { conversationId: number; text: string; private: boolean }
// Resolve only after confirmation. Reject without mutating the presented projection on failure.
export type WorkspaceActions = {
  send?: (intent: SendIntent) => Promise<void>
  resolve?: (conversationId: number) => Promise<void>
  transfer?: (conversationId: number, assigneeId: number) => Promise<void>
}
export const statusLabel: Readonly<Record<string, string>> = { open: 'Aberta', pending: 'Pendente', resolved: 'Resolvida', snoozed: 'Adiada' }
export function initials(name: string) {
  return name.trim().split(/\s+/, 2).map(word => word[0]).join('').toLocaleUpperCase('pt-BR')
}

export type DeskFilter = QueueQuery['filter']
export type Row = {
  avatar?: string
  previewMessageId?: number
  id: number; name: string; inboxId: number; preview: string; createdAt: number; unread: number
  status: string; canReply: boolean; contactId?: number; team?: string; assignee?: string; labels: string[]
}
export type Msg = {
  id: number; conversationId: number; createdAt: number; author: string; text: string
  senderId?: number; deleted?: boolean; hasText?: boolean
  replyTo?: number; attachments?: Attachment[]; reaction?: Reaction
  kind: Message['kind']; echoId?: string; status?: string
}
export type CableEvent = {
  generation: number; kind: 'online' | 'offline' | 'rejected' | 'refresh' | 'message' | 'notice'
  conversationId?: number; message?: Msg; unreadCount?: number
}
export type ContactHistory = {
  email?: string; phone?: string
  history: { id: number; subject: string; createdAt: number; status: string }[]
}
