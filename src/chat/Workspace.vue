<script setup lang="ts">
defineOptions({ name: 'ChatWorkspace' })
import { computed, nextTick, onMounted, reactive, ref, useTemplateRef, watch } from 'vue'
import type { Session } from '../api'
import { edition, fontSize, preferenceKey, readPreference, savePreference } from '../preferences'
import Settings from '../Settings.vue'
import Icon from './Icon.vue'
import Avatar from './Avatar.vue'
import ConversationList from './ConversationList.vue'
import Thread from './Thread.vue'
import Composer from './Composer.vue'
import ContactPanel from './ContactPanel.vue'
import AssignmentForm from './AssignmentForm.vue'
import type { AssignmentOptions, ConversationChange, Message } from './model'
import { statusLabel, type Choice, type Connection, type Conversation, type DraftMode, type LoadState, type QueueQuery, type ThreadData, type WorkspaceActions } from './model'
import type { PendingMessage } from './composer'
import { useDraftGuard, useResume } from './resume'

type Theme = 'light' | 'dark' | 'system'
const props = withDefaults(defineProps<{
  session: Session; theme?: Theme; rows?: readonly Conversation[]; inboxes?: readonly Choice[]
  queueState?: LoadState; threads?: Readonly<Partial<Record<number, ThreadData>>>; connection?: Connection
  actions?: WorkspaceActions; assignees?: readonly Choice[]; notices?: readonly { id: number; text: string }[]
  initialConversationId?: number
  live?: {
    selected: Conversation | null; visible: boolean; inboxError: boolean
    unreadNotifications: number | null
    mutating: boolean
    query: QueueQuery; threadWarning: boolean
    page: { number: number; previous: boolean; next: boolean; loading: boolean }
    hasOlder: boolean; olderLoading: boolean; hasNewer: boolean
    contactState: LoadState; canSend: boolean; pending: readonly PendingMessage[]
    pageBy: (direction: -1 | 1) => void; loadOlder: () => Promise<unknown>; returnToTail: () => Promise<unknown>
    loadHistory: () => unknown; atTail: (value: boolean) => void
    contactId?: number; renameContact: (name: string) => Promise<void>; renaming: boolean
    options: (id: number) => Promise<AssignmentOptions | undefined>
    change: (id: number, intent: ConversationChange) => Promise<void>
    deleteMessage: (conversationId: number, messageId: number) => Promise<void>
    feedback?: string; blocked: ReadonlySet<number>; accessError: (id: number, reason: unknown) => void
    expired: () => void
    send: (id: number, text: string, privateNote: boolean, replyTo?: number, uploadId?: string, replaces?: number) => boolean
    reconcile: () => unknown; dismiss: (echoId: string) => void
  }
}>(), { rows: () => [], inboxes: () => [], queueState: 'unavailable', threads: () => ({}), connection: 'unavailable', actions: () => ({}), assignees: () => [] })
const emit = defineEmits<{
  switchAccount: [number]; logout: []; diagnostics: []; resumeDesk: []; 'update:theme': [Theme]
  queue: [QueueQuery]; selectConversation: [number]; retryQueue: []; retryThread: [number]
}>()
const root = useTemplateRef('root')
const railKey = preferenceKey(props.session, 'railOpen')
const railOpen = ref(readPreference(railKey) === 'true')
const railLabel = computed(() => railOpen.value ? 'Ocultar barra lateral' : 'Mostrar barra lateral')
function toggleRail() {
  railOpen.value = !railOpen.value
  savePreference(railKey, String(railOpen.value))
}
const dialog = useTemplateRef('dialog')
const title = useTemplateRef('title')
const detailButton = useTemplateRef('detailButton')
const resume = useResume(props.session)
const selectedId = ref(props.initialConversationId ?? resume.conversationId)
const surface = ref<'queue' | 'thread'>(props.initialConversationId || resume.inThread ? 'thread' : 'queue')
let restoring = Boolean(props.live && resume.conversationId)
watch(() => props.queueState, state => {
  if (!restoring || state !== 'ready' || !resume.conversationId) return
  restoring = false
  emit('selectConversation', resume.conversationId)
}, { immediate: true })
const narrowDetails = ref(false)
const detailOverride = ref<boolean | null>(null)
const detailKey = preferenceKey(props.session, 'detailsOpen')
const wideDetails = ref(props.live ? readPreference(detailKey) === 'true' : true)
const detailsOpen = computed(() => detailOverride.value ?? (!narrowDetails.value && wideDetails.value))
const dialogVisible = ref(false)
const panelTakesOver = computed(() => narrowDetails.value && detailOverride.value === true && contactAllowed.value)
watch(fontSize, (size, _, cleanup) => {
  const media = window.matchMedia?.(`(max-width: ${72 * size / 100}rem)`)
  function resize() {
    const narrow = media?.matches ?? false
    if (narrow !== narrowDetails.value) detailOverride.value = null
    narrowDetails.value = narrow
  }
  resize()
  media?.addEventListener('change', resize)
  cleanup(() => media?.removeEventListener('change', resize))
}, { immediate: true })

const query = ref<QueueQuery>({ search: '', filter: 'all', inboxId: null })
const activeAccount = computed(() => props.session.accounts.find(account => account.id === props.session.accountId))
const selected = computed(() => props.queueState === 'forbidden' ? undefined : props.live ? props.live.selected ?? undefined : props.rows.find(row => row.id === selectedId.value))
const unloaded: ThreadData = { state: 'unavailable', messages: [] }
const thread = computed(() => selected.value ? props.threads[selected.value.id] ?? unloaded : unloaded)
const contactAllowed = computed(() => Boolean(selected.value) && thread.value.state !== 'forbidden')
watch(() => detailsOpen.value && thread.value.state === 'ready' && props.live?.contactState === 'unavailable' && selected.value?.id,
  id => { if (id) props.live?.loadHistory() }, { immediate: true })
const draftById = resume.drafts
const hasDrafts = useDraftGuard(resume)
const draft = computed(() => selected.value ? draftById.get(selected.value.id) : undefined)
const mode = computed(() => draft.value?.mode ?? 'reply')
const quote = computed(() => {
  const id = draft.value?.quoteId
  if (id === undefined || !selected.value?.canReply || mode.value !== 'reply') return
  return thread.value.messages.find(item => item.id === id && !item.deleted && (item.kind === 'incoming' || item.kind === 'outgoing'))
})
function cancelQuote() { if (draft.value) draft.value.quoteId = undefined }
watch([() => thread.value.state, () => selected.value?.canReply], ([state, allowed]) => {
  if (state === 'ready' && !allowed) cancelQuote()
})
function accessError(id: number, reason: unknown) { props.live?.accessError(id, reason) }
const busyById = reactive(new Set<number>())
const errorById = reactive(new Map<number, string>())
const pendingHere = computed(() => props.live?.pending.filter(item => item.conversationId === selected.value?.id) ?? [])
const attempts = computed(() => pendingHere.value.filter(item => item.state !== 'sending'))
const otherUncertain = computed(() => props.live?.pending.filter(item => item.state === 'uncertain' && item.conversationId !== selected.value?.id))
const pendingLabel = { sending: 'Enviando…', accepted: 'Aceita pelo servidor', failed: 'O servidor recusou o envio', uncertain: 'Confirmação de envio incerta' }
const composer = useTemplateRef<InstanceType<typeof Composer>>('composer')
const installing = ref(false)
const hasWork = computed(() => Boolean(composer.value?.hasMedia || props.live?.mutating || props.live?.pending.length || hasDrafts()))
const activeThread = computed(() => !panelTakesOver.value && !dialogVisible.value && surface.value === 'thread' && (props.live?.visible ?? true))
const heldAlert = ref<number>()
function openAlert(id: number) {
  if (installing.value || props.queueState === 'forbidden' || props.live?.blocked.has(id)) return
  if (!props.live?.visible) emit('resumeDesk')
  dialogTrigger = null
  if (dialog.value?.open) dialog.value.close()
  detailOverride.value = null
  if (composer.value?.hasMedia && selected.value?.id !== id) {
    surface.value = 'thread'
    heldAlert.value = id
    return
  }
  heldAlert.value = undefined
  void openConversation(id)
}
const connectionLabel = { unavailable: 'Serviço indisponível', offline: 'Sem conexão', connecting: 'Conectando', online: 'Conectado', rejected: 'Assinatura recusada' }
const actionBlock = computed(() => props.connection !== 'online' ? {
  unavailable: 'Ações de atendimento indisponíveis nesta versão.', offline: 'Sem conexão. Os rascunhos ficam nesta sessão.', connecting: 'Aguarde a conexão com o atendimento.', online: '', rejected: 'O atendimento recusou a conexão em tempo real.',
}[props.connection] : thread.value.state !== 'ready' ? 'Ações indisponíveis sem acesso ao histórico.' : '')
const missingQuote = computed(() => mode.value === 'reply' && draft.value?.quoteId !== undefined && !quote.value)
const messageBlock = computed(() => {
  if (actionBlock.value) return actionBlock.value
  if (missingQuote.value) {
    if (props.live?.hasOlder) return 'Carregue as mensagens anteriores para recuperar a citação ou remova a referência.'
    if (props.live?.hasNewer) return 'Volte às mensagens recentes para recuperar a citação ou remova a referência.'
    return 'Mensagem citada indisponível. Remova a citação para enviar.'
  }
  if (!props.live) return props.actions.send ? '' : 'Envio indisponível. O serviço de mensagens não está ativo.'
  if (pendingHere.value.some(item => item.state === 'sending')) return 'Aguarde o envio.'
  if (pendingHere.value.some(item => item.state === 'uncertain')) {
    return 'Aguarde ou confira o envio anterior antes de enviar novamente.'
  }
  if (props.live.canSend) return ''
  return props.live.threadWarning ? 'Retome a sincronização antes de enviar.' : 'Aguarde a sincronização do histórico.'
})

const canDelete = computed(() => Boolean(props.live?.canSend && !actionBlock.value && !composer.value?.hasMedia && !props.live.mutating))
const canCopy = computed(() => !messageBlock.value && !composer.value?.hasMedia && !draft.value?.quoteId)
const canEditReply = computed(() => canCopy.value && selected.value?.canReply && !draft.value?.reply)
const canEditNote = computed(() => canCopy.value && !draft.value?.note)
const editing = computed(() => draft.value?.editing[mode.value])
function cancelEdit() {
  if (!draft.value || !editing.value) return
  delete draft.value.editing[mode.value]
  draft.value[mode.value] = ''
}
async function editMessage(message: Message) {
  const note = message.kind === 'note'
  if (!selected.value || !(note ? canEditNote.value : canEditReply.value)) return
  const target = getDraft(selected.value.id)
  target.mode = note ? 'note' : 'reply'
  target[target.mode] = message.text
  target.editing[target.mode] = message.id
  await nextTick()
  composer.value?.focus()
}

function restoreAttempt(item: PendingMessage) {
  if (!props.live || selected.value?.id !== item.conversationId) return
  const target = getDraft(item.conversationId)
  const draftMode = item.private ? 'note' : 'reply'
  if (target[draftMode]) return
  target[draftMode] = item.text
  target.editing[draftMode] = item.replaces
  target.quoteId = item.private || !selected.value.canReply ? undefined : item.replyTo
  target.mode = draftMode
  props.live.dismiss(item.echoId)
}

function updateQuery(value: QueueQuery) { query.value = value; emit('queue', value) }
let queuePosition = resume.queueTop
async function openConversation(id: number) {
  restoring = false
  resume.conversationId = id
  resume.inThread = true
  queuePosition = root.value?.querySelector('.sac-list')?.scrollTop ?? 0
  selectedId.value = id
  surface.value = 'thread'
  emit('selectConversation', id)
  await nextTick()
  title.value?.focus({ preventScroll: true })
}
async function backToQueue() {
  const wasThread = surface.value === 'thread'
  resume.inThread = false
  detailOverride.value = null
  surface.value = 'queue'
  await nextTick()
  const list = root.value?.querySelector('.sac-list')
  if (list && wasThread) list.scrollTop = queuePosition
  const target = root.value?.querySelector<HTMLElement>('.sac-row[aria-current="true"]') ?? root.value?.querySelector<HTMLElement>('#sac-queue-title')
  target?.focus({ preventScroll: true })
}
async function toggleDetails(open: boolean) {
  detailOverride.value = open
  if (!narrowDetails.value) {
    wideDetails.value = open
    savePreference(detailKey, String(open))
  }
  await nextTick()
  if (open) root.value?.querySelector<HTMLElement>('#sac-contact-title')?.focus({ preventScroll: true })
  else detailButton.value?.focus({ preventScroll: true })
}
function escape(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229 || dialog.value?.open) return
  if (detailsOpen.value && (panelTakesOver.value || (event.target as HTMLElement).closest('.sac-contact'))) {
    event.preventDefault(); void toggleDetails(false)
  } else if ((event.target as HTMLElement).closest('.sac-work-area')) {
    event.preventDefault(); void backToQueue()
  }
}
function getDraft(id: number) {
  if (!draftById.has(id)) draftById.set(id, { mode: 'reply', reply: '', note: '', editing: {} })
  return draftById.get(id)!
}
function changeMode(value: DraftMode) {
  if (value === 'note') cancelQuote()
  if (selected.value) getDraft(selected.value.id).mode = value
}
function changeDraft(value: string) { if (selected.value) getDraft(selected.value.id)[mode.value] = value }

async function act(id: number, work: () => Promise<void>, failure: string) {
  if (actionBlock.value || busyById.has(id)) return
  busyById.add(id)
  errorById.delete(id)
  try { await work() } catch { errorById.set(id, failure) } finally { busyById.delete(id) }
}
function send(id: number, currentMode: DraftMode, uploadId?: string, replyTo?: number) {
  const row = selected.value, sendMessage = props.actions.send, current = draft.value
  const text = current?.[currentMode].trim()
  if (!row || id !== row.id || currentMode !== mode.value || quote.value?.id !== replyTo || (!text && !uploadId) ||
    messageBlock.value || (currentMode === 'reply' && !row.canReply)) return false
  if (props.live) {
    if (!props.live.send(id, text ?? '', currentMode === 'note', replyTo, uploadId, editing.value)) return false
    if (current) {
      current[currentMode] = ''
      delete current.editing[currentMode]
    }
    cancelQuote()
    return true
  }
  if (!sendMessage || !current || !text || busyById.has(id)) return false
  void act(row.id, async () => { await sendMessage({ conversationId: row.id, text, private: currentMode === 'note' }); current[currentMode] = '' }, 'O envio não foi confirmado. O rascunho foi mantido.')
  return true
}

const dialogKind = ref<'settings' | 'notices' | 'transfer' | 'resolve' | 'reopen' | 'manage' | 'delete'>('settings')
const deleteId = ref<number>()
function askDelete(messageId: number, trigger: HTMLElement) {
  deleteId.value = messageId
  void showDialog('delete', trigger)
}
function confirmDelete() {
  const id = dialogId.value, messageId = deleteId.value, live = props.live
  if (!live || !id || id !== selected.value?.id || !messageId || !canDelete.value || !dialog.value?.open) return
  dialog.value.close()
  void act(id, () => live.deleteMessage(id, messageId), 'Exclusão não confirmada. Confira o histórico antes de tentar novamente.')
}
const dialogId = ref<number>()
const recipient = ref(0)
const localTheme = ref<Theme>('system')
onMounted(() => {
  const value = document.documentElement.dataset.theme
  if (value === 'light' || value === 'dark' || value === 'system') localTheme.value = value
})
function setTheme(value: Theme) { localTheme.value = value; document.documentElement.dataset.theme = value; emit('update:theme', value) }
let dialogTrigger: HTMLElement | null = null
async function showDialog(kind: typeof dialogKind.value, trigger: HTMLElement) {
  dialogKind.value = kind
  dialogId.value = selected.value?.id
  recipient.value = 0
  dialogTrigger = trigger
  await nextTick()
  dialog.value?.showModal()
  dialogVisible.value = Boolean(dialog.value?.open)
}
function restoreDialogFocus() {
  dialogVisible.value = false
  dialogId.value = undefined
  if (!dialogTrigger) return
  const target = dialogTrigger.isConnected && !(dialogTrigger as HTMLButtonElement).disabled ? dialogTrigger : title.value
  target?.focus({ preventScroll: true })
  dialogTrigger = null
}
function openDiagnostics() {
  dialog.value?.close()
  restoreDialogFocus()
  emit('diagnostics')
}
function confirmAction() {
  if (props.live) {
    const resolved = selected.value?.status === 'resolved'
    if (dialogKind.value === (resolved ? 'reopen' : 'resolve')) change({ kind: 'status', status: resolved ? 'open' : 'resolved' })
    return
  }
  const id = selected.value?.id, target = recipient.value
  const { transfer, resolve } = props.actions
  if (id === undefined || actionBlock.value || busyById.has(id)) return
  if (dialogKind.value === 'transfer' && transfer && props.assignees.some(agent => agent.id === target)) {
    dialog.value?.close()
    void act(id, () => transfer(id, target), 'A transferência não foi confirmada. Confira a atribuição antes de tentar novamente.')
  } else if (dialogKind.value === 'resolve' && resolve && selected.value?.status !== 'resolved') {
    dialog.value?.close()
    void act(id, () => resolve(id), 'A resolução não foi confirmada. Confira o estado da conversa antes de tentar novamente.')
  }
}
function change(intent: ConversationChange) {
  const id = dialogId.value
  if (id === undefined || id !== selected.value?.id || !props.live?.canSend || !dialog.value?.open || actionBlock.value) return
  dialog.value.close()
  void props.live.change(id, intent)
}
watch(() => props.session.generation, () => {
  draftById.clear()
  errorById.clear()
  resume.positions.clear()
  dialog.value?.close()
})
watch(() => [...draftById.keys()].filter(id => props.threads[id]?.state === 'forbidden' || props.live?.blocked.has(id)), ids => {
  for (const id of ids) { draftById.delete(id); errorById.delete(id); resume.positions.delete(id) }
})
watch([() => selected.value?.id, () => thread.value.state, () => props.queueState], async ([id, state, queue], [oldId]) => {
  if (props.live && id !== oldId) detailOverride.value = null
  if (id === oldId && state !== 'forbidden' && queue !== 'forbidden') return
  const focusInWork = root.value?.contains(document.activeElement) &&
    Boolean(document.activeElement?.closest('.sac-work-area, .sac-contact'))
  const actionOpen = dialog.value?.open && dialogKind.value !== 'notices' && dialogKind.value !== 'settings'
  if (actionOpen) {
    dialogTrigger = null
    dialog.value?.close()
  }
  if (queue === 'forbidden') {
    draftById.clear()
    resume.positions.clear()
    resume.search = ''
    resume.page = resume.queueTop = 0
    selectedId.value = null
  }
  if (queue === 'forbidden' || state === 'forbidden') {
    restoring = false
    resume.conversationId = null
    resume.inThread = false
    if (id) resume.positions.delete(id)
  }
  if (state === 'forbidden' || !id) detailOverride.value = null
  if (id === undefined && (!props.live || selectedId.value === null || queue === 'forbidden')) surface.value = 'queue'
  if (actionOpen || focusInWork || (id && !oldId && activeThread.value)) {
    await nextTick()
    const target = title.value ?? root.value?.querySelector<HTMLElement>('#sac-queue-title')
    target?.focus({ preventScroll: true })
  }
})
</script>

<template>
  <div ref="root" class="sac-workspace" :inert="installing || undefined" :class="{ 'sac-rail-open': railOpen, 'sac-detail-open': contactAllowed && detailsOpen, 'sac-detail-takeover': panelTakesOver, 'sac-show-thread': surface === 'thread' && selected }" @keydown.esc="escape">
    <aside v-show="railOpen" id="sac-rail" class="sac-rail" aria-label="Conta e navegação">
      <div class="sac-brand" :title="edition.name">
        <strong v-if="edition.fixed" aria-hidden="true">{{ edition.name.charAt(0) }}</strong>
        <Icon v-else name="chat" />
        <span class="sac-sr">{{ edition.name }}</span>
      </div>
      <div v-if="session.accounts.length > 1" class="sac-account">
        <Icon name="accounts" />
         <select :value="session.accountId" :disabled="composer?.hasMedia || live?.mutating" aria-label="Trocar conta" :title="composer?.hasMedia ? 'Conclua ou remova a mídia antes de trocar de conta.' : `${activeAccount?.name ?? 'Conta ativa'} · #${session.accountId}`" @change="emit('switchAccount', Number(($event.target as HTMLSelectElement).value))">
          <option v-for="account in session.accounts" :key="account.id" :value="account.id">{{ account.name }} · #{{ account.id }}</option>
        </select>
      </div>
      <nav class="sac-nav" aria-label="Estação">
        <button type="button" aria-label="Conversas" title="Conversas" aria-current="page" @click="backToQueue"><Icon name="chat" /><span>Conversas</span></button>
        <button type="button" aria-label="Avisos" title="Avisos" aria-haspopup="dialog" @click="showDialog('notices', $event.currentTarget as HTMLElement)"><Icon name="bell" /><span>Avisos</span></button>
        <button type="button" aria-label="Configurações" title="Configurações" aria-haspopup="dialog" @click="showDialog('settings', $event.currentTarget as HTMLElement)"><Icon name="settings" /><span>Configurações</span></button>
      </nav>
      <div class="sac-rail-foot">
        <button v-if="live && (connection === 'offline' || connection === 'rejected')" type="button" class="sac-icon-button" aria-label="Reconectar" title="Reconectar" @click="emit('retryQueue')"><Icon name="refresh" /></button>
        <button class="sac-icon-button" type="button" title="Sair da conta" aria-label="Sair da conta" @click="emit('logout')"><Icon name="logout" /></button>
        <div class="sac-agent" :title="`${session.name} · ${activeAccount?.name} · ${connectionLabel[connection]}`">
          <Avatar :name="session.name" :avatar="session.avatar" :generation="session.generation" :tone="0" />
          <span class="sac-sr">{{ session.name }} · {{ activeAccount?.name }}</span>
          <span class="sac-connection" :data-state="connection" role="status"><span class="sac-sr">{{ connectionLabel[connection] }}</span></span>
        </div>
      </div>
    </aside>
    <ConversationList :generation="session.generation" :resume="resume" @queue-top="resume.queueTop = $event" :unread-key="preferenceKey(session, 'unreadOnly')" :rows="rows" :inboxes="inboxes" :query="live?.query ?? query" :state="queueState" :selected="selected?.id ?? null" :page="live?.page" :inbox-error="live?.inboxError" @query="updateQuery" @select="openConversation" @retry="emit('retryQueue')" @page="live?.pageBy($event)">
      <strong v-if="session.accounts.length > 1" class="sac-account-name">{{ activeAccount?.name }} #{{ session.accountId }}</strong>
      <button type="button" class="sac-icon-button sac-rail-toggle" aria-controls="sac-rail" :aria-expanded="railOpen" :aria-label="railLabel" :title="railLabel" @click="toggleRail"><Icon name="panel" /></button>
      <button v-for="item in otherUncertain" :key="item.echoId" type="button" class="sac-button" :disabled="queueState === 'forbidden' || live?.blocked.has(item.conversationId)" @click="openAlert(item.conversationId)">Conferir envio #{{ item.conversationId }}</button>
    </ConversationList>
    <main class="sac-work-area" aria-label="Atendimento">
      <template v-if="selected">
        <header class="sac-work-head">
          <div class="sac-work-identity">
            <button type="button" class="sac-icon-button sac-back" aria-label="Voltar para a fila" @click="backToQueue"><Icon name="arrow" /></button>
            <Avatar :generation="session.generation" :avatar="selected.avatar" :name="selected.name" :tone="selected.id % 4" />
            <div><h2 ref="title" tabindex="-1">{{ selected.name }}</h2><p class="sac-work-reference">#{{ selected.id }} · {{ selected.inbox }}</p></div>
          </div>
          <div class="sac-work-actions">
            <span v-if="statusLabel[selected.status]" class="sac-status" :data-status="selected.status">{{ statusLabel[selected.status] }}</span>
            <template v-if="live && thread.state !== 'forbidden'">
              <button class="sac-button" type="button" aria-haspopup="dialog" :disabled="!live.canSend" @click="showDialog('manage', $event.currentTarget as HTMLElement)"><Icon name="swap" /> Gerenciar</button>
              <button class="sac-button sac-primary" type="button" aria-haspopup="dialog" :disabled="!live.canSend" @click="showDialog(selected.status === 'resolved' ? 'reopen' : 'resolve', $event.currentTarget as HTMLElement)"><Icon name="check" />{{ selected.status === 'resolved' ? 'Reabrir' : 'Resolver' }}</button>
            </template>
            <button v-if="!live" class="sac-button" type="button" aria-haspopup="dialog" :disabled="Boolean(actionBlock) || !actions.transfer || !assignees.length || busyById.has(selected.id)" @click="showDialog('transfer', $event.currentTarget as HTMLElement)"><Icon name="swap" /> Transferir</button>
            <button v-if="!live" class="sac-button sac-primary" type="button" aria-haspopup="dialog" :disabled="Boolean(actionBlock) || !actions.resolve || selected.status === 'resolved' || busyById.has(selected.id)" @click="showDialog('resolve', $event.currentTarget as HTMLElement)"><Icon name="check" /> Resolver</button>
            <button v-if="thread.state !== 'forbidden'" ref="detailButton" class="sac-icon-button" type="button" :disabled="Boolean(live && thread.state !== 'ready')" :aria-expanded="detailsOpen" :aria-label="detailsOpen ? 'Ocultar detalhes' : 'Mostrar detalhes'" aria-controls="sac-contact" title="Detalhes do contato" @click="toggleDetails(!detailsOpen)"><Icon name="panel" /></button>
          </div>
        </header>
        <p v-if="heldAlert" role="status" class="sac-work-hint">
          {{ composer?.hasMedia ? 'Conclua ou remova a mídia antes de abrir o alerta.' : 'Outra conversa recebeu uma mensagem.' }}
          <button type="button" class="sac-button" :disabled="composer?.hasMedia" @click="openAlert(heldAlert)">Abrir alerta</button>
          <button type="button" class="sac-button" @click="heldAlert = undefined">Dispensar</button>
        </p>
        <p v-if="!live && thread.state === 'ready' && connection === 'online' && (!actions.transfer || !actions.resolve || !assignees.length)" class="sac-work-hint">{{ [!actions.transfer || !assignees.length ? 'Transferência' : '', !actions.resolve ? 'Resolução' : ''].filter(Boolean).join(' / ') }}: indisponível.</p>
        <p v-if="live?.threadWarning" class="sac-work-hint" role="status">Sincronização incompleta. <button type="button" class="sac-button" @click="emit('retryThread', selected.id)">Retomar sincronização</button></p>
        <p v-if="live?.feedback" class="sac-work-hint" role="status">{{ live.feedback }}</p>
        <Thread :key="`${session.generation}:${selected.id}`" :generation="live ? session.generation : undefined" :conversation-id="selected.id"
          :positions="resume.positions" :can-quote="Boolean(live && mode === 'reply' && selected.canReply && !messageBlock)" @quote="getDraft(selected.id).quoteId = $event.id" @access-error="accessError"
          :can-react="Boolean(live?.canSend && selected.canReply && inboxes.some(box => box.id === selected?.inboxId && box.reactions))"
          :user-id="session.userId" :can-delete="canDelete" :can-edit-reply="canEditReply" :can-edit-note="canEditNote" @edit="editMessage" @remove="askDelete"
          :data="thread" :active="activeThread" :live="Boolean(live)" :has-older="live?.hasOlder" :older-loading="live?.olderLoading" :has-newer="live?.hasNewer" :load-older="live?.loadOlder" :return-to-tail="live?.returnToTail" @retry="emit('retryThread', selected.id)" @at-tail="live?.atTail($event)" />
        <div v-if="thread.state === 'ready'" class="sac-composer-area">
          <ul v-if="attempts.length" class="sac-attempts" aria-label="Envios desta conversa">
            <li v-for="item in attempts" :key="item.echoId">
              <strong role="status">{{ item.private ? 'Nota privada · ' : 'Resposta · ' }}{{ pendingLabel[item.state] }}</strong>
              <p v-if="item.text">{{ item.text }}</p>
              <p v-if="item.attachment">Para reenviar, selecione o anexo novamente.</p>
              <button v-if="item.state === 'uncertain' && !item.reconciled" class="sac-button" type="button" @click="live?.reconcile()">Conferir histórico</button>
              <template v-if="item.state === 'failed' || (item.state === 'uncertain' && item.reconciled)">
                <p v-if="item.state === 'uncertain'">O histórico não confirmou o envio. Uma nova tentativa pode duplicar a mensagem.</p>
                <button v-if="item.text && !draft?.[item.private ? 'note' : 'reply']" class="sac-button" type="button" @click="restoreAttempt(item)">{{ item.state === 'uncertain' ? 'Conferi o histórico · recuperar no rascunho' : 'Recuperar no rascunho' }}</button>
                <button class="sac-button" type="button" @click="live?.dismiss(item.echoId)">{{ item.state === 'uncertain' ? 'Conferi o histórico' : 'Dispensar aviso' }}</button>
              </template>
            </li>
          </ul>
          <div v-if="editing" class="sac-work-hint">
            <span role="status">Editando #{{ editing }}. Após o envio, o Chatwoot apagará a original e seus anexos.</span>
            <button type="button" class="sac-button" @click="cancelEdit">Cancelar edição</button>
          </div>
          <Composer ref="composer" :key="`${session.generation}:${selected.id}`" :generation="live ? session.generation : undefined" :conversation-id="selected.id"
            :quote="quote" :missing-quote="missingQuote" :submit="send" @cancel-quote="cancelQuote" @access-error="accessError"
            :mode="mode" :text="draft?.[mode] ?? ''" :can-reply="selected.canReply" :blocked="messageBlock" :busy="busyById.has(selected.id) || pendingHere.some(item => item.state === 'sending')" :error="errorById.get(selected.id) ?? ''" @mode="changeMode" @draft="changeDraft" />
        </div>
      </template>
      <div v-else class="sac-state"><Icon name="chat" /><h2>Nenhuma conversa aberta</h2><p>{{ queueState === 'unavailable' ? 'O histórico estará disponível quando o serviço de atendimento estiver ativo.' : 'Selecione uma conversa na fila para ver o histórico.' }}</p></div>
    </main>
    <ContactPanel v-if="selected && thread.state !== 'forbidden'" v-show="detailsOpen" :key="`${selected.id}:${live?.contactId}:${detailsOpen}`"
      :generation="session.generation" :row="selected" :contact="thread.contact" :state="live?.contactState" :rename="live?.renameContact" :saving="live?.renaming"
      @retry="live?.loadHistory()" @close="toggleDetails(false)" />
    <dialog ref="dialog" class="sac-dialog" aria-labelledby="sac-dialog-title" @close="restoreDialogFocus" @cancel="installing && $event.preventDefault()">
      <header><h2 id="sac-dialog-title">{{ { settings: 'Configurações', notices: 'Avisos', transfer: 'Transferir conversa', resolve: 'Resolver conversa', reopen: 'Reabrir conversa', manage: 'Gerenciar conversa', delete: 'Apagar mensagem?' }[dialogKind] }}</h2><form method="dialog"><button type="submit" :disabled="installing" class="sac-icon-button" aria-label="Fechar"><Icon name="close" /></button></form></header>
      <template v-if="dialogKind === 'settings'">
        <p class="sac-settings-account"><strong>Conta ativa:</strong> {{ activeAccount?.name }} · #{{ session.accountId }}</p>
        <label class="sac-theme">Aparência<select :disabled="installing" :value="theme ?? localTheme" @change="setTheme(($event.target as HTMLSelectElement).value as Theme)"><option value="system">Seguir o sistema</option><option value="light">Claro</option><option value="dark">Escuro</option></select></label>
        <div class="sac-theme">
          <label for="font-size">Tamanho da fonte</label>
          <input id="font-size" v-model.number="fontSize" type="range" min="80" max="150" step="5" :aria-valuetext="`${fontSize}%`" :disabled="installing">
          <output for="font-size">{{ fontSize }}%</output>
        </div>
        <button class="sac-button" type="button" :disabled="installing" @click="openDiagnostics">Diagnóstico do aplicativo</button>
      </template>
      <template v-else-if="dialogKind === 'notices'">
        <p v-if="live">Total de mensagens não lidas indisponível.</p>
        <p v-if="live" role="status">{{ live.unreadNotifications === null ? 'Contagem de avisos indisponível.' : `Avisos pessoais não lidos: ${live.unreadNotifications}` }}</p>
        <p v-else-if="!notices">O serviço de avisos não está disponível nesta versão.</p><p v-else-if="!notices.length">Nenhum aviso por enquanto.</p><ul v-else><li v-for="notice in notices" :key="notice.id">{{ notice.text }}</li></ul>
      </template>
      <div v-else-if="dialogKind === 'delete'" class="sac-action-form">
        <p>O texto e os anexos serão apagados do histórico do Chatwoot. Isso não garante a remoção no canal do destinatário.</p>
        <button class="sac-button" type="button" @click="dialog?.close()">Cancelar</button>
        <button class="sac-button" type="button" :disabled="!canDelete" @click="confirmDelete">Confirmar exclusão</button>
      </div>
      <template v-else-if="dialogKind === 'manage'">
        <AssignmentForm v-if="dialogVisible && live && selected && dialogId === selected.id && contactAllowed" :row="selected" :disabled="!live.canSend" :load="live.options" @confirm="change" />
      </template>
      <form v-else-if="live" class="sac-action-form" @submit.prevent="confirmAction">
        <p>{{ dialogKind === 'reopen' ? 'Reabrir' : 'Resolver' }} a conversa #{{ dialogId }}?</p>
        <p v-if="(dialogKind === 'reopen') !== (selected?.status === 'resolved')" role="alert">O estado mudou. Feche e confira a conversa.</p>
        <button v-else class="sac-button sac-primary" type="submit" :disabled="!live.canSend">Confirmar {{ dialogKind === 'reopen' ? 'reabertura' : 'resolução' }}</button>
      </form>
      <form v-else class="sac-action-form" @submit.prevent="confirmAction">
        <label v-if="dialogKind === 'transfer'">Novo responsável<select v-model.number="recipient" required><option :value="0" disabled>Selecione um agente</option><option v-for="agent in assignees" :key="agent.id" :value="agent.id">{{ agent.name }}</option></select></label>
        <p v-else>Marcar a conversa #{{ selected?.id }} como resolvida?</p>
        <button class="sac-button sac-primary" type="submit" :disabled="!selected || Boolean(actionBlock) || (dialogKind === 'transfer' && !recipient)">Confirmar {{ dialogKind === 'transfer' ? 'transferência' : 'resolução' }}</button>
      </form>
      <Settings v-if="live" v-show="dialogKind === 'settings'" :session="session" :busy="hasWork || !live.visible"
        :conversation-id="activeThread && thread.state === 'ready' ? selected?.id ?? null : null"
        @expired="live.expired" @forbidden="accessError($event, 'forbidden')"
        @open="openAlert" @installing="installing = $event" />
    </dialog>
  </div>
</template>
