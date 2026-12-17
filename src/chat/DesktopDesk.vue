<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import type { Session } from '../api'
import Workspace from './Workspace.vue'
import { statusLabel, type Conversation, type LoadState, type Message, type QueueQuery, type Row, type ThreadData } from './model'
import { useDesk } from './queue'
import { useResume } from './resume'

const props = defineProps<{ session: Session; visible: boolean; revalidate: (generation: number) => void }>()
const generation = props.session.generation
const desk = useDesk(props.session, () => props.revalidate(generation))
const resume = useResume(props.session)
desk.search.value = resume.search
const restoring = ref(resume.page > 0)
const { rows, inboxes, connection, loading, error, inboxError, selectedId, detail, messages, threadLoading, threadError, history, historyLoading, historyError } = desk
const hour = new Intl.DateTimeFormat('pt-BR', { hour: '2-digit', minute: '2-digit' })
const date = new Intl.DateTimeFormat('pt-BR', { dateStyle: 'medium' })
const pageLimit = 30
// Bounds DOM and resume work; search, filters and inbox reach conversations beyond it.
const queueCap = 300
// page counts "load more" steps since the query started; the visible cap only grows, so a resumed page restores the same rows.
const page = ref(0)
const end = computed(() => Math.min((page.value + 1) * pageLimit, queueCap))
const summary = shallowRef<Row>()
let queryRevision = 0
onBeforeUnmount(() => { queryRevision++ })

function project(row: Row, confirmed = false): Conversation {
  return {
    ...row, inbox: inboxes.value.find(inbox => inbox.id === row.inboxId)?.name ?? `Caixa #${row.inboxId}`,
    time: row.createdAt > 0 ? hour.format(row.createdAt * 1000) : '', canReply: confirmed && row.canReply,
  }
}
const visibleRows = computed(() => rows.value.slice(0, end.value).map(row => project(row)))
const selected = computed(() => {
  if (selectedId.value === null) return null
  if (threadError.value === 'forbidden') return { id: selectedId.value, name: 'Conversa indisponível', inbox: '', preview: '', time: '', unread: 0, status: '', canReply: false }
  const confirmed = detail.value?.id === selectedId.value ? detail.value : null
  const row = confirmed ?? rows.value.find(item => item.id === selectedId.value) ?? summary.value
  return row?.id === selectedId.value ? project(row, Boolean(confirmed)) : null
})
function select(id: number) {
  summary.value = rows.value.find(row => row.id === id)
  desk.select(id)
}

function queue(query: QueueQuery) {
  queryRevision++
  restoring.value = false
  resume.search = query.search
  resume.page = resume.queueTop = 0
  page.value = 0
  desk.filter.value = query.filter
  desk.inboxId.value = query.inboxId
  desk.search.value = query.search
}
async function more() {
  if (loading.value || visibleRows.value.length >= queueCap) return
  if (end.value < rows.value.length) { page.value++; return }
  if (!desk.hasMore.value) return
  const revision = queryRevision, before = rows.value.length
  await desk.loadMore()
  if (revision !== queryRevision || error.value || rows.value.length === before) return
  page.value++
}
watch(page, value => {
  if (!restoring.value) resume.page = value
})
let restoringPages = false
watch(loading, async busy => {
  if (busy || !restoring.value || restoringPages || error.value) return
  restoringPages = true
  const revision = queryRevision
  // Each step adds a visible row up to queueCap, so this bound holds even with REST pages shorter than pageLimit.
  for (let remaining = queueCap; remaining && page.value < resume.page; remaining--) {
    const before = page.value
    await more()
    if (revision !== queryRevision || error.value || page.value === before) break
  }
  restoringPages = false
  if (revision !== queryRevision || error.value) return
  if (page.value !== resume.page) resume.queueTop = 0
  resume.page = page.value
  restoring.value = false
})
const loadState = (failure: 'forbidden' | 'failed' | null, busy: boolean): LoadState =>
  failure === 'forbidden' ? 'forbidden' : failure ? 'error' : busy ? 'loading' : 'ready'
const queueState = computed(() => loadState(error.value, restoring.value || (!rows.value.length && (loading.value || connection.value === 'connecting'))))
const threadState = computed(() => messages.value.length && detail.value && threadError.value !== 'forbidden'
  ? 'ready' : loadState(threadError.value, threadLoading.value || !detail.value))
watch(() => threadError.value, failure => {
  if (failure === 'forbidden') summary.value = undefined
})
watch(error, failure => {
  if (failure === 'forbidden') { summary.value = undefined; desk.select(null) }
})
const contactState = computed(() => historyError.value || historyLoading.value || history.value
  ? loadState(historyError.value, historyLoading.value) : 'unavailable')
const threadMessages = computed(() => messages.value.map((message): Message => ({
  ...message, day: date.format(message.createdAt * 1000), time: hour.format(message.createdAt * 1000),
  status: message.kind === 'outgoing' || message.kind === 'note' ? message.status ?? 'sent' : undefined,
})))
const threads = computed((): Partial<Record<number, ThreadData>> => {
  const id = selectedId.value
  if (id === null) return {}
  const contact = detail.value && history.value ? {
    ...history.value, team: detail.value.team, assignee: detail.value.assignee, labels: detail.value.labels,
    history: history.value.history.map(item => {
      const status = item.id === id ? detail.value!.status : item.status
      return { ...item, date: date.format(item.createdAt * 1000), status: statusLabel[status] ?? status }
    }),
  } : undefined
  const sent = desk.lastSent.value
  return { [id]: { state: threadState.value, messages: threadMessages.value, contact,
    sentId: sent?.conversationId === id ? sent.id : undefined, isDeleted: desk.isDeleted } }
})
const live = computed(() => ({
  selected: selected.value, visible: props.visible, inboxError: Boolean(inboxError.value),
  unreadNotifications: desk.unreadNotifications.value,
  mutating: Boolean(desk.changing.size || desk.sending.size || desk.deleting.size),
  deleteMessage: desk.deleteMessage,
  query: { filter: desk.filter.value, inboxId: desk.inboxId.value, search: desk.search.value },
  threadWarning: threadError.value === 'failed' && threadState.value === 'ready',
  page: {
    next: visibleRows.value.length < queueCap && (end.value < rows.value.length || desk.hasMore.value),
    capped: visibleRows.value.length >= queueCap && (rows.value.length > queueCap || desk.hasMore.value), loading: loading.value,
  },
  hasOlder: desk.hasOlder.value && threadState.value === 'ready', olderLoading: desk.olderLoading.value || threadLoading.value, hasNewer: desk.hasNewer.value,
  contactState: contactState.value, canSend: desk.canSend.value, pending: desk.pending.value,
  contactId: detail.value?.contactId, renameContact: desk.renameContact,
  renaming: Boolean(detail.value?.contactId && desk.renaming.has(detail.value.contactId)),
  more, loadOlder: desk.loadOlder, returnToTail: desk.returnToTail, loadHistory: desk.loadHistory,
  options: desk.options, change: desk.change, blocked: desk.blocked, accessError: desk.accessError,
  expired: () => desk.sessionExpired('session'),
  feedback: desk.storageError.value || (selectedId.value === null ? '' : desk.changing.has(selectedId.value) ? 'Atualizando conversa…' : desk.feedback.get(selectedId.value)),
  atTail: desk.setAtTail, reconcile: desk.reconcile, dismiss: desk.dismiss,
  send: (id: number, text: string, note: boolean, replyTo?: number, uploadId?: string, replaces?: number) =>
    selectedId.value === id && desk.send(text, note, replyTo, uploadId, replaces),
}))
</script>

<template>
  <Workspace :session="session" :rows="visibleRows" :inboxes="inboxes" :queue-state="queueState"
    :connection="connection" :threads="threads" :live="live" @queue="queue" @select-conversation="select"
    @retry-queue="desk.refresh" @retry-thread="desk.refresh" />
</template>
