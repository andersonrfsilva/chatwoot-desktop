import { Channel } from '@tauri-apps/api/core'
import { computed, onScopeDispose, reactive, ref, shallowRef, watch } from 'vue'
import { deskApi, type Session } from '../api'
import { preferenceKey, readPreference, savePreference } from '../preferences'
import { useComposer } from './composer'
import type { CableEvent, Choice, ContactHistory, ConversationChange, DeskFilter, Msg, Row } from './model'
import { deletedText, useThread, walkAfter } from './thread'

type LoadError = 'forbidden' | 'failed'
// Rust remembers the last queue request even after a WebView reload.
let requestId = Math.floor(performance.timeOrigin * 1000)

export function useDesk(session: Session, revalidate: () => void) {
  const { generation } = session
  const filterKey = preferenceKey(session, 'filter')
  const inboxKey = preferenceKey(session, 'inbox')
  const savedFilter = readPreference(filterKey)
  const savedInbox = Number(readPreference(inboxKey))
  const rows = shallowRef<Row[]>([])
  const inboxes = shallowRef<Choice[]>([])
  const filter = ref<DeskFilter>(savedFilter === 'all' || savedFilter === 'pending' ? savedFilter : 'mine')
  const inboxId = ref<number | null>(Number.isSafeInteger(savedInbox) && savedInbox > 0 ? savedInbox : null)
  const search = ref('')
  const selectedId = ref<number | null>(null)
  const detail = shallowRef<Row | null>(null)
  const history = shallowRef<ContactHistory | null>(null)
  const loading = ref(false), hasMore = ref(false), threadLoading = ref(false), historyLoading = ref(false)
  const error = ref<LoadError | null>(null), inboxError = ref<LoadError | null>(null)
  const threadError = ref<LoadError | null>(null), historyError = ref<LoadError | null>(null)
  const connection = ref<'connecting' | 'online' | 'offline' | 'rejected'>('connecting')
  const unreadNotifications = ref<number | null>(null)
  let notificationRequest = 0
  const threadReady = ref(false)
  const composer = useComposer(session, replaceOriginal)
  const { pending } = composer
  const thread = useThread(composer.accept)
  const { messages, hasOlder, hasNewer, olderLoading, atTail } = thread
  const visible = ref(document.visibilityState === 'visible' && document.hasFocus())
  let live = true, page = 0, listRequest = 0, inboxRequest = 0, detailRequest = 0, historyRequest = 0
  let visit = 0, windowVersion = 0, tip = 0, seenTip = -1, incomingTip = 0, confirmationVersion = 0
  let syncing = false, again = false, latestRequested = false, cableRevision = 0
  let emptyHistoryWindow = -1
  let queueDirty = false
  let queueTimer: ReturnType<typeof setTimeout> | undefined
  let detailTimer: ReturnType<typeof setTimeout> | undefined
  const seen = new Map<number, { version: number; unread: number }>()
  const renamed = new Map<number, { version: number; name: string }>()
  const sending = reactive(new Set<number>())
  const deleting = reactive(new Set<string>())
  const blocked = reactive(new Set<number>())
  const changing = reactive(new Set<number>())
  const feedback = reactive(new Map<number, string>())
  const refreshedMessages = new Set<string>()
  const reconciling = new Set<string>()
  const canSend = computed(() => !composer.storageError.value && connection.value === 'online' && detail.value !== null && detail.value.id === selectedId.value &&
    threadReady.value && !sending.has(detail.value.id) && !changing.has(detail.value.id) && !threadLoading.value && !threadError.value &&
    !pending.value.some(item => item.conversationId === selectedId.value && (item.state === 'sending' || item.state === 'uncertain')))

  function sessionExpired(reason: unknown) {
    if (reason !== 'session') return false
    if (live) {
      dispose()
      revalidate()
    }
    return true
  }

  function failure(reason: unknown): LoadError | null {
    if (reason === 'stale') return null
    return reason === 'forbidden' ? 'forbidden' : 'failed'
  }

  function preserveConfirmed(row: Row, startedAt: number) {
    if (row.previewMessageId && thread.isDeleted(row.id, row.previewMessageId)) row = { ...row, preview: deletedText }
    const newer = seen.get(row.id)
    const rename = row.contactId && renamed.get(row.contactId)
    if (rename && rename.version > startedAt) row = { ...row, name: rename.name }
    return newer && newer.version > startedAt ? { ...row, unread: newer.unread } : row
  }

  async function list(nextPage: number, preserve = false) {
    if (!live || connection.value === 'connecting') return
    const own = ++listRequest
    const seenAt = confirmationVersion
    const query = search.value.trim()
    const which = query ? 'all' : filter.value, inbox = query ? null : inboxId.value
    loading.value = true
    error.value = null
    try {
      const response = await deskApi.list(generation, ++requestId, nextPage, which, inbox, query)
      if (!live || own !== listRequest) return
      const batch = blocked.size ? response.filter(row => !blocked.has(row.id)) : response
      if (preserve && page > 1) {
        const updated = new Map(batch.map(row => [row.id, preserveConfirmed(row, seenAt)]))
        rows.value = [...updated.values(), ...rows.value.filter(row => !updated.has(row.id))]
      } else {
        const byId = new Map(nextPage === 1 ? [] : rows.value.map(row => [row.id, row]))
        for (const row of batch) byId.set(row.id, preserveConfirmed(row, seenAt))
        rows.value = [...byId.values()]
        page = nextPage
        hasMore.value = batch.length > 0
      }
    } catch (reason) {
      if (sessionExpired(reason) || !live || own !== listRequest) return
      error.value = failure(reason)
      if (reason === 'forbidden') {
        rows.value = []
        hasMore.value = false
        composer.redact()
        feedback.clear()
        renamed.clear()
        select(null)
      }
    } finally {
      if (live && own === listRequest) {
        loading.value = false
        if (queueDirty) scheduleRefresh()
      }
    }
  }

  async function loadInboxes() {
    if (!live || connection.value === 'connecting') return
    const own = ++inboxRequest
    inboxError.value = null
    try {
      const choices = await deskApi.inboxes(generation)
      if (live && own === inboxRequest) {
        inboxes.value = choices
        if (inboxId.value !== null && !choices.some(choice => choice.id === inboxId.value)) inboxId.value = null
      }
    } catch (reason) {
      if (sessionExpired(reason)) return
      if (live && own === inboxRequest) {
        inboxError.value = failure(reason)
        if (reason === 'forbidden') { inboxes.value = []; inboxId.value = null }
      }
    }
  }

  function deny(id: number) {
    blocked.add(id)
    rows.value = rows.value.filter(row => row.id !== id)
    feedback.delete(id)
    seen.delete(id)
    if (history.value) history.value = { ...history.value, history: history.value.history.filter(item => item.id !== id) }
    composer.redact(id)
    if (selectedId.value !== id) return
    ++visit
    ++windowVersion
    syncing = again = latestRequested = false
    threadReady.value = false
    detail.value = history.value = null
    historyLoading.value = threadLoading.value = false
    thread.clear()
    threadError.value = 'forbidden'
  }

  function accessError(id: number, reason: unknown) {
    if (!sessionExpired(reason) && live && reason === 'forbidden') deny(id)
  }

  async function options(id: number) {
    if (!live || detail.value?.id !== id || !canSend.value) return
    const opened = visit
    try {
      const result = await deskApi.options(generation, id)
      if (live && visit === opened) return result
    } catch (reason) {
      accessError(id, reason)
    }
  }

  async function change(id: number, intent: ConversationChange) {
    if (!live || detail.value?.id !== id || !canSend.value) return
    const seenAt = confirmationVersion
    const detailAt = detailRequest
    changing.add(id)
    feedback.delete(id)
    try {
      const row = await deskApi.change(generation, id, intent)
      if (!live || blocked.has(id) || error.value === 'forbidden') return
      if (row.id !== id) throw new Error('Conversa divergente')
      const confirmed = preserveConfirmed(row, seenAt)
      if (detail.value?.id === id && detailRequest === detailAt) projectDetail(confirmed)
      if (history.value) {
        history.value = { ...history.value, history: history.value.history.map(item => item.id === id ? { ...item, status: row.status } : item) }
      }
      const inQueue = search.value.trim() || row.status === (filter.value === 'pending' ? 'pending' : 'open')
      rows.value = inQueue ? rows.value.map(item => item.id === id ? confirmed : item) : rows.value.filter(item => item.id !== id)
      feedback.set(id, 'Alteração confirmada.')
      // A transferência pode tirar a conversa do filtro atual.
      if (loading.value || intent.kind !== 'label') void list(1)
      if (selectedId.value === id && detailRequest !== detailAt) await refreshThread()
    } catch (reason) {
      accessError(id, reason)
      if (!live || blocked.has(id) || error.value === 'forbidden') return
      feedback.set(id, reason === 'conflict' ? 'A conversa mudou durante a operação. Confira os dados atualizados.'
        : reason === 'uncertain' ? 'Alteração não confirmada. Confira o estado antes de repetir.'
          : 'Não foi possível alterar a conversa. Confira os dados e tente novamente.')
      void list(1)
      if (detail.value?.id === id) await loadDetail(id)
    } finally {
      changing.delete(id)
    }
  }

  function projectDetail(row: Row) {
    if (detail.value?.contactId !== row.contactId) {
      ++historyRequest
      history.value = null
      historyLoading.value = false
      historyError.value = null
    }
    detail.value = row
  }

  async function loadDetail(id: number) {
    const own = ++detailRequest, opened = visit, seenAt = confirmationVersion
    try {
      const row = await deskApi.detail(generation, id)
      if (!live || own !== detailRequest || opened !== visit) return
      blocked.delete(id)
      projectDetail(preserveConfirmed(row, seenAt))
      threadError.value = null
      return true
    } catch (reason) {
      if (sessionExpired(reason)) return
      if (!live || own !== detailRequest || opened !== visit) return
      if (reason === 'forbidden') deny(id)
      else threadError.value = failure(reason)
    }
  }

  const renaming = reactive(new Set<number>())
  async function renameContact(name: string) {
    const row = detail.value
    if (!live || !row?.contactId || !history.value || renaming.has(row.contactId)) throw 'stale'
    const { id, contactId } = row
    renaming.add(contactId)
    try {
      const confirmed = await deskApi.renameContact(generation, id, contactId, name)
      if (!live) return
      renamed.set(contactId, { version: ++confirmationVersion, name: confirmed })
      if (detail.value?.contactId === contactId) detail.value = { ...detail.value, name: confirmed }
      rows.value = rows.value.map(item => item.contactId === contactId || (item.id === id && !item.contactId)
        ? { ...item, name: confirmed } : item)
    } catch (reason) {
      sessionExpired(reason)
      if (live && reason === 'conflict' && selectedId.value === id) void loadDetail(id)
      throw reason
    } finally {
      renaming.delete(contactId)
    }
  }

  async function loadHistory() {
    const id = detail.value?.contactId
    if (!live || id === undefined) return
    const own = ++historyRequest, opened = visit
    historyLoading.value = true
    history.value = null
    historyError.value = null
    try {
      const data = await deskApi.history(generation, id)
      if (live && own === historyRequest && opened === visit) {
        history.value = blocked.size ? { ...data, history: data.history.filter(item => !blocked.has(item.id)) } : data
      }
    } catch (reason) {
      if (sessionExpired(reason)) return
      if (live && own === historyRequest && opened === visit) historyError.value = failure(reason)
    } finally {
      if (live && own === historyRequest && opened === visit) historyLoading.value = false
    }
  }

  function readPage(id: number, before: number | null, after: number | null, current: () => boolean) {
    return thread.stable(async () => {
      const batch = await deskApi.messages(generation, id, before, after)
      if (batch.some(msg => msg.conversationId !== id || !Number.isSafeInteger(msg.id) || msg.id <= 0)) {
        throw new Error('Página inválida')
      }
      return batch
    }, current)
  }

  // The disk stores no history. Only applied REST pages can move this window's frontier.
  function checkpoint(id: number, cursor: number, current: () => boolean, initial = false) {
    thread.cursor = cursor
    void deskApi.checkpoint(generation, id, cursor).then(previous => {
      if (initial && current() && previous !== null && previous > cursor && thread.cursor === cursor) void sync()
    }).catch(sessionExpired)
  }

  async function sync(replace = false) {
    const id = selectedId.value
    if (!live || id === null || detail.value?.id !== id || connection.value === 'connecting') return
    if (syncing) {
      again = true
      latestRequested ||= replace
      return
    }
    const opened = visit, window = windowVersion, subscribed = cableRevision
    const current = () => live && opened === visit && window === windowVersion && subscribed === cableRevision
    syncing = true
    emptyHistoryWindow = -1
    threadLoading.value = true
    threadReady.value = false
    threadError.value = null
    try {
      const initial = thread.cursor === null
      let scanned = thread.cursor ?? 0
      const missing = new Set(initial || replace ? [] : messages.value.map(msg => msg.id))
      const covered = (batch: Msg[]) => { for (const msg of batch) missing.delete(msg.id) }
      const walkSnapshot = thread.revision
      const complete = thread.cursor === null || await walkAfter(thread.cursor,
        (after, before) => readPage(id, before ?? null, after, current), (batch, cursor) => {
          thread.merge(batch, 'newer', walkSnapshot)
          covered(batch)
          scanned = cursor
          // A scrolled window can discard new rows. Keep its durable frontier unchanged.
          if (!hasNewer.value) checkpoint(id, cursor, current)
        }, current)
      if (!current()) return
      if (!complete) { threadError.value = 'failed'; return }
      const snapshot = thread.revision
      const batch = await readPage(id, null, null, current)
      if (!current()) return
      thread.latest(batch, snapshot, initial || replace)
      if ((initial || replace) && batch.length) {
        const tail = batch.reduce((max, msg) => Math.max(max, msg.id), 0)
        if (initial || tail === scanned && tail !== thread.cursor) checkpoint(id, tail, current, initial)
      }
      if (!initial && batch.some(msg => msg.id > scanned)) {
        // A newer tail alone cannot prove the intervening pages were applied.
        threadError.value = 'failed'
        return
      }
      covered(batch)
      // Revisit old visible IDs directly, without replaying the gap to a scrolled window.
      while (missing.size) {
        const upper = Math.max(...missing)
        const page = await readPage(id, upper + 1, null, current)
        if (!current()) return
        if (!page.some(msg => msg.id === upper)) { threadError.value = 'failed'; return }
        thread.merge(page.filter(msg => missing.has(msg.id)), 'newer')
        covered(page)
      }
      if (current()) {
        if (initial && !batch.length) emptyHistoryWindow = window
        threadReady.value = true
        noteIncoming(messages.value)
      }
    } catch (reason) {
      if (sessionExpired(reason) || !current()) return
      if (reason === 'forbidden') deny(id)
      else threadError.value = failure(reason)
    } finally {
      if (current()) {
        syncing = false
        threadLoading.value = false
        if (again) {
          const next = latestRequested
          again = latestRequested = false
          void sync(next)
        }
      }
    }
  }

  function noteIncoming(batch: Msg[]) {
    const newest = batch.reduce((max, msg) => msg.kind === 'incoming' ? Math.max(max, msg.id) : max, incomingTip)
    if (newest !== incomingTip) {
      incomingTip = newest
      ++tip
      atTail.value = false
    }
  }

  function select(id: number | null) {
    if (!live || id === selectedId.value && threadError.value !== 'forbidden') return
    ++visit
    ++windowVersion
    selectedId.value = id
    detail.value = history.value = null
    thread.clear()
    threadError.value = historyError.value = null
    historyLoading.value = threadLoading.value = false
    syncing = again = latestRequested = false
    threadReady.value = false
    seenTip = -1
    incomingTip = 0
    if (id !== null) {
      const opened = visit
      threadLoading.value = true
      void loadDetail(id).then(ok => {
        if (!live || opened !== visit) return
        threadLoading.value = false
        if (ok) void sync()
      })
    }
  }

  async function loadOlder() {
    const id = selectedId.value, before = thread.before
    if (!live || id === null || before === null || !hasOlder.value || olderLoading.value || threadLoading.value) return
    const opened = visit, window = windowVersion, snapshot = thread.revision
    const current = () => live && opened === visit && window === windowVersion
    olderLoading.value = true
    threadError.value = null
    try {
      const batch = await readPage(id, before, null, current)
      if (live && opened === visit && window === windowVersion && !thread.older(batch, snapshot)) threadError.value = 'failed'
    } catch (reason) {
      if (sessionExpired(reason) || !live || opened !== visit || window !== windowVersion) return
      if (reason === 'forbidden') deny(id)
      else threadError.value = failure(reason)
    } finally {
      if (live && opened === visit && window === windowVersion) olderLoading.value = false
    }
  }

  function returnToTail() {
    ++windowVersion
    olderLoading.value = false
    syncing = again = latestRequested = false
    atTail.value = false
    return sync(true)
  }

  const marking = new Set<number>()
  const readTick = ref(0)
  async function mark() {
    const id = selectedId.value
    if (!live || id === null || detail.value?.id !== id || !visible.value || !atTail.value || hasNewer.value ||
      connection.value !== 'online' || !threadReady.value || threadLoading.value || olderLoading.value || threadError.value ||
      !messages.value.length || seenTip === tip || marking.has(id)) return
    const opened = visit, started = tip, subscribed = cableRevision
    seenTip = started
    marking.add(id)
    try {
      const result = await deskApi.seen(generation, id)
      if (!live || result.id !== id || blocked.has(id) || opened !== visit || subscribed !== cableRevision || started !== tip) return
      seen.set(id, { version: ++confirmationVersion, unread: result.unread })
      rows.value = rows.value.map(row => row.id === id ? { ...row, unread: result.unread } : row)
      if (detail.value?.id === id) detail.value = { ...detail.value, unread: result.unread }
    } catch (reason) {
      if (sessionExpired(reason) || !live || opened !== visit || subscribed !== cableRevision || reason === 'stale') return
      if (reason === 'forbidden') deny(id)
      else seenTip = -1
    } finally {
      marking.delete(id)
      // A failed receipt must not block replies or trigger its own retry.
      if (live && (opened !== visit || subscribed !== cableRevision || started !== tip)) ++readTick.value
    }
  }

  async function reconcile() {
    for (const item of pending.value) {
      const { conversationId: id, echoId } = item
      if (!live || blocked.has(id) || item.state !== 'uncertain' || reconciling.has(echoId)) continue
      reconciling.add(echoId)
      const subscribed = cableRevision
      try {
        const cursor = composer.cursors.get(echoId)
        const current = () => live && !blocked.has(id) && subscribed === cableRevision && composer.cursors.has(echoId)
        const opened = visit, window = windowVersion, snapshot = thread.revision
        const apply = (batch: Msg[]) => {
          if (!syncing && opened === visit && window === windowVersion && detail.value?.id === id) {
            thread.merge(batch, 'newer', snapshot)
            noteIncoming(batch)
          } else {
            batch.forEach(composer.accept)
          }
        }
        const latest = await readPage(id, null, null, current)
        if (!current()) continue
        apply(latest)
        if (!current()) continue
        let scanned = cursor ?? 0
        const complete = cursor == null || await walkAfter(cursor,
          (after, before) => readPage(id, before ?? null, after, current), (batch, next) => {
            apply(batch)
            scanned = next
          }, current) && latest.every(msg => msg.id <= scanned)
        if (current()) composer.update(echoId, 'uncertain', complete)
      } catch (reason) {
        if (!sessionExpired(reason) && live && subscribed === cableRevision && composer.cursors.has(echoId) && reason === 'forbidden') deny(id)
      } finally {
        if (subscribed === cableRevision) reconciling.delete(echoId)
      }
    }
  }

  function confirmDeletion(id: number, messageId: number) {
    thread.markDeleted(id, messageId)
    const index = rows.value.findIndex(row => row.id === id && row.previewMessageId === messageId)
    if (index >= 0) {
      const updated = rows.value.slice()
      updated[index] = { ...updated[index], preview: deletedText }
      rows.value = updated
    }
    if (detail.value?.id === id && detail.value.previewMessageId === messageId) {
      detail.value = { ...detail.value, preview: deletedText }
    }
    scheduleRefresh(id)
  }

  async function deleteMessage(id: number, messageId: number): Promise<void> {
    const key = `${id}:${messageId}`
    const msg = messages.value.find(item => item.conversationId === id && item.id === messageId)
    if (!live || connection.value !== 'online' || selectedId.value !== id || detail.value?.id !== id ||
      !msg || msg.deleted || msg.senderId !== session.userId || (msg.kind !== 'outgoing' && msg.kind !== 'note') ||
      deleting.has(key)) throw 'stale'
    await removeOriginal(id, messageId)
  }

  async function replaceOriginal(message: Msg, original: number) {
    const id = message.conversationId
    if (!live || blocked.has(id) || thread.isDeleted(id, original) || deleting.has(`${id}:${original}`)) return
    if (message.deleted || message.status === 'failed' || message.id === original ||
        message.senderId !== undefined && message.senderId !== session.userId) {
      feedback.set(id, 'Edição não confirmada. A mensagem original foi mantida.')
      return
    }
    try {
      await removeOriginal(id, original)
    } catch {
      if (live && !blocked.has(id)) feedback.set(id, 'Edição enviada. Exclusão da original não confirmada. Confira o histórico.')
    }
  }

  async function removeOriginal(id: number, messageId: number) {
    const key = `${id}:${messageId}`
    deleting.add(key)
    try {
      await deskApi.deleteMessage(generation, id, messageId)
      if (live) confirmDeletion(id, messageId)
    } catch (reason) {
      sessionExpired(reason)
      throw reason
    } finally {
      deleting.delete(key)
    }
  }

  function send(text: string, isPrivate: boolean, replyTo?: number, uploadId?: string, replaces?: number) {
    const id = selectedId.value
    const content = text.trim()
    if (!live || id === null || (!content && !uploadId) || !canSend.value || !isPrivate && !detail.value?.canReply) return false
    if (replyTo !== undefined && (isPrivate || !messages.value.some(item => item.id === replyTo && !item.deleted && (item.kind === 'incoming' || item.kind === 'outgoing')))) return false
    if (replaces !== undefined && !messages.value.some(item => item.id === replaces && item.conversationId === id &&
        item.senderId === session.userId && !item.deleted && item.kind === (isPrivate ? 'note' : 'outgoing'))) {
      feedback.set(id, 'Original indisponível. Carregue a mensagem ou cancele a edição.')
      return false
    }
    const cursor = thread.cursor ?? (emptyHistoryWindow === windowVersion ? 0 : null)
    const echoId = composer.begin(id, content, isPrivate, cursor, Boolean(uploadId), replyTo, replaces)
    if (!echoId) return false
    sending.add(id)
    void deskApi.send(generation, id, content, isPrivate, echoId, replyTo, uploadId).then(msg => {
      if (!live || blocked.has(id) || !composer.cursors.has(echoId)) return
      const confirmed = { ...msg, echoId }
      // An edit or delivery update may already have arrived by cable or REST.
      if (detail.value?.id === id && !messages.value.some(item => item.id === msg.id)) thread.merge([confirmed], 'newer', thread.revision, true)
      else composer.accept(confirmed)
      refreshForMessage(confirmed)
    }).catch((reason: unknown) => {
      if (sessionExpired(reason) || !live) return
      if (reason === 'forbidden') { composer.remove(echoId); deny(id) }
      else if (reason === 'failed') composer.update(echoId, 'failed')
      else {
        composer.update(echoId, 'uncertain')
        void reconcile()
      }
    }).finally(() => sending.delete(id))
    return true
  }

  function dismiss(echoId: string) {
    const item = pending.value.find(message => message.echoId === echoId)
    if (item?.state === 'failed' || item?.state === 'uncertain' && item.reconciled &&
        item.conversationId === selectedId.value && threadReady.value && !threadError.value && !sending.has(item.conversationId)) composer.remove(echoId)
  }

  async function refreshThread() {
    const id = selectedId.value
    if (id === null) return
    if (await loadDetail(id) && selectedId.value === id) await sync()
  }

  async function refresh() {
    if (!live) return
    if (connection.value === 'offline' || connection.value === 'rejected') {
      connection.value = 'connecting'
      start()
      return
    }
    await reload()
  }

  async function loadNotifications() {
    if (connection.value !== 'online') return
    const own = ++notificationRequest
    try {
      const count = await deskApi.unreadNotifications(generation)
      if (live && own === notificationRequest) unreadNotifications.value = count
    } catch (reason) {
      if (!sessionExpired(reason) && live && own === notificationRequest) unreadNotifications.value = null
    }
  }

  async function reload() {
    clearTimeout(queueTimer)
    queueTimer = undefined
    queueDirty = false
    clearTimeout(detailTimer)
    detailTimer = undefined
    await Promise.all([list(1), loadInboxes(), loadNotifications(), refreshThread(), reconcile()])
  }

  function scheduleRefresh(id?: number, includeThread = false) {
    queueDirty = true
    if (!loading.value && queueTimer === undefined) queueTimer = setTimeout(() => {
      queueTimer = undefined
      if (loading.value) return
      queueDirty = false
      void list(1, true)
    }, 100)
    if (includeThread && (id === undefined || id === selectedId.value) && detailTimer === undefined) {
      detailTimer = setTimeout(() => {
        detailTimer = undefined
        void refreshThread()
      }, 100)
    }
  }

  function refreshForMessage(message: Msg) {
    const key = `${message.conversationId}:${message.id}`
    if (refreshedMessages.has(key)) return
    if (refreshedMessages.size === 400) refreshedMessages.delete(refreshedMessages.values().next().value!)
    refreshedMessages.add(key)
    scheduleRefresh(message.conversationId, detail.value === null)
  }

  function receive(event: CableEvent) {
    if (!live || event.generation !== generation) return
    switch (event.kind) {
      case 'online':
      case 'offline':
      case 'rejected': {
        const initial = connection.value === 'connecting'
        connection.value = event.kind
        threadReady.value = false
        ++cableRevision
        ++windowVersion
        ++notificationRequest
        unreadNotifications.value = null
        seenTip = -1
        syncing = again = latestRequested = false
        olderLoading.value = threadLoading.value = false
        reconciling.clear()
        if (initial || event.kind === 'online') void reload()
        break
      }
      case 'refresh':
        if (event.conversationId === undefined || event.conversationId === selectedId.value) thread.invalidate()
        scheduleRefresh(event.conversationId, true)
        void reconcile()
        break
      case 'message': {
        const msg: Msg | undefined = event.message
        if (!msg || blocked.has(msg.conversationId)) return
        composer.accept(msg)
        if (selectedId.value === msg.conversationId && detail.value?.id === msg.conversationId) {
          thread.merge([msg], 'newer', thread.revision, true)
          noteIncoming([msg])
        }
        if (msg.deleted) confirmDeletion(msg.conversationId, msg.id)
        else refreshForMessage(msg)
        break
      }
      case 'notice':
        // Invalidar uma leitura REST antiga ainda em voo.
        if (Number.isSafeInteger(event.unreadCount) && event.unreadCount! >= 0) {
          ++notificationRequest
          unreadNotifications.value = event.unreadCount!
        }
        break
    }
  }

  let channel: Channel<CableEvent> | undefined
  function updateVisibility() {
    visible.value = document.visibilityState === 'visible' && document.hasFocus()
  }
  function blur() { visible.value = false }
  function reconnect() {
    if (!live || connection.value === 'connecting' || connection.value === 'rejected') return
    receive({ generation, kind: 'offline' })
    connection.value = 'connecting'
    start()
  }
  function dispose() {
    if (!live) return
    live = false
    if (channel) channel.onmessage = () => {}
    channel = undefined
    void deskApi.stop(generation).catch(() => {})
    clearTimeout(queueTimer)
    clearTimeout(detailTimer)
    document.removeEventListener('visibilitychange', updateVisibility)
    window.removeEventListener('focus', updateVisibility)
    window.removeEventListener('blur', blur)
    window.removeEventListener('online', reconnect)
    document.removeEventListener('resume', reconnect)
    unreadNotifications.value = null
    rows.value = inboxes.value = pending.value = []
    detail.value = history.value = selectedId.value = null
    search.value = ''
    inboxId.value = null
    thread.clear()
    threadReady.value = loading.value = hasMore.value = threadLoading.value = historyLoading.value = false
    composer.cursors.clear()
    seen.clear()
    renamed.clear()
    blocked.clear()
    sending.clear()
    deleting.clear()
    reconciling.clear()
    refreshedMessages.clear()
    marking.clear()
  }

  watch(filter, value => { if (live) savePreference(filterKey, value) })
  watch(inboxId, value => { if (live) savePreference(inboxKey, String(value ?? '')) })
  watch([filter, inboxId, search], () => {
    if (!live) return
    clearTimeout(queueTimer)
    queueTimer = undefined
    queueDirty = false
    ++listRequest
    loading.value = false
    rows.value = []
    page = 0
    hasMore.value = false
    void list(1)
  })
  watch([visible, atTail, messages, threadLoading, olderLoading, connection, readTick], () => void mark(), { flush: 'post' })
  document.addEventListener('visibilitychange', updateVisibility)
  window.addEventListener('focus', updateVisibility)
  window.addEventListener('blur', blur)
  window.addEventListener('online', reconnect)
  document.addEventListener('resume', reconnect)
  onScopeDispose(dispose)
  function start() {
    if (channel) channel.onmessage = () => {}
    // Every Rust channel starts its event index at zero.
    const next = new Channel<CableEvent>(event => {
      if (channel === next) receive(event)
    })
    channel = next
    void deskApi.start(generation, next).catch(reason => {
      if (sessionExpired(reason) || !live || channel !== next || reason === 'stale') return
      receive({ generation, kind: 'offline' })
    })
  }
  start()

  return {
    rows, inboxes, filter, inboxId, search, selectedId, detail, history, messages, pending,
    lastSent: composer.lastSent, isDeleted: thread.isDeleted,
    options, change, changing, sending, deleteMessage, deleting, feedback, blocked, accessError, sessionExpired,
    loading, hasMore, olderLoading, hasOlder, hasNewer, error, threadError, historyError, inboxError,
    connection, canSend, threadLoading, historyLoading, unreadNotifications, storageError: composer.storageError,
    select, loadOlder, returnToTail, loadHistory, renameContact, renaming, send, reconcile, dismiss, refresh,
    loadMore: () => !loading.value && hasMore.value ? list(page + 1) : undefined,
    setAtTail(value: boolean) { atTail.value = value },
  }
}
