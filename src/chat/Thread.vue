<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowReactive, useTemplateRef, watch } from 'vue'
import { deskApi } from '../api'
import Icon from './Icon.vue'
import EditorAction from './EditorAction.vue'
import { choices, summarize } from './reactions'
import Attachments from './Attachments.vue'
import WhatsAppText from './WhatsAppText.vue'
import type { Message, Msg, ThreadData } from './model'
defineOptions({ name: 'ChatThread' })
const props = defineProps<{
  generation?: number; conversationId: number; canQuote?: boolean; canReact?: boolean
  userId?: number; canDelete?: boolean; canEditReply?: boolean; canEditNote?: boolean
  positions?: Map<number, { id: number; offset: number }>
  data: ThreadData; active: boolean; live?: boolean; hasOlder?: boolean; olderLoading?: boolean; hasNewer?: boolean
  loadOlder?: () => Promise<unknown>; returnToTail?: () => Promise<unknown>
}>()
const emit = defineEmits<{
  retry: []; atTail: [boolean]; quote: [Message]; accessError: [number, unknown]
  edit: [Message]; remove: [number, HTMLElement]
}>()
function own(message: Message) {
  return props.userId !== undefined && message.senderId === props.userId && (message.kind === 'outgoing' || message.kind === 'note')
}
const originals = computed(() => new Map(props.data.messages.map(message => [message.id, message])))
const visible = computed(() => props.data.messages.filter(message => !message.reaction))
const requests = shallowReactive(new Map<number, Msg>())
const sending = shallowReactive(new Set<number>())
const errors = shallowReactive(new Set<number>())
const reactions = computed(() => {
  if (!requests.size) return summarize(props.data.messages)
  const extra = Array.from(requests.values()).filter(item => !originals.value.has(item.id))
  return summarize([...props.data.messages, ...extra])
})
const now = ref(Date.now())
watch(reactions, (states, _, cleanup) => {
  let timer: number | undefined
  function update() {
    now.value = Date.now()
    let next = Infinity
    for (const { pendingSince } of states.values()) {
      if (!pendingSince) continue
      const deadline = pendingSince * 1000 + 60000
      if (deadline > now.value) next = Math.min(next, deadline)
    }
    if (next !== Infinity) timer = window.setTimeout(update, next - now.value)
  }
  update()
  cleanup(() => window.clearTimeout(timer))
}, { immediate: true })
const picker = useTemplateRef('picker')
const target = ref<number>()
const selected = computed(() => target.value && reactions.value.get(target.value)?.self)
function eligible(message: Message) {
  return props.live && props.canReact && props.generation !== undefined && !message.deleted &&
    !message.reaction && message.status !== 'failed' && (message.kind === 'incoming' || message.kind === 'outgoing')
}
async function choose(id: number) {
  target.value = id
  await nextTick()
  picker.value?.showModal()
}
watch(() => [props.conversationId, props.generation] as const, () => {
  picker.value?.close()
  target.value = undefined
  requests.clear()
  sending.clear()
  errors.clear()
})
async function react(emoji: string) {
  const id = target.value
  picker.value?.close()
  const { generation, conversationId } = props
  if (!id || generation === undefined || sending.has(id)) return
  const original = originals.value.get(id)
  if (!original || !eligible(original)) return
  sending.add(id)
  errors.delete(id)
  try {
    const request = await deskApi.react(generation, conversationId, id, emoji)
    if (conversationId !== props.conversationId || generation !== props.generation) return
    if (request.conversationId === conversationId && request.replyTo === id && request.reaction?.kind === 'request') requests.set(id, request)
    else errors.add(id)
  } catch (reason) {
    if (conversationId !== props.conversationId || generation !== props.generation) return
    errors.add(id)
    emit('accessError', conversationId, reason)
  } finally {
    if (conversationId === props.conversationId && generation === props.generation) sending.delete(id)
  }
}
const earlier = shallowReactive(new Map<number, Msg | null>())
const missing = computed(() => {
  if (!props.live || props.data.state !== 'ready') return undefined
  return visible.value.find(({ replyTo }) => replyTo && !originals.value.has(replyTo) &&
    !earlier.has(replyTo) && !props.data.isDeleted?.(props.conversationId, replyTo))?.replyTo
})
watch([missing, () => props.data.messages], async ([id], _, onCleanup) => {
  if (!id || props.generation === undefined) return
  let current = true
  onCleanup(() => { current = false })
  try {
    // Chatwoot paginates by exclusive message ID. Keep this page out of the visible history.
    const page = await deskApi.messages(props.generation, props.conversationId, id + 1, null)
    if (!current) return
    const original = page.find(item => item.id === id && item.conversationId === props.conversationId)
    earlier.set(id, original ?? null)
  } catch (reason) {
    if (!current) return
    emit('accessError', props.conversationId, reason)
  }
}, { immediate: true })
function quoteGone(id: number) {
  return earlier.get(id) === null || Boolean(originals.value.get(id)?.deleted || props.data.isDeleted?.(props.conversationId, id))
}
const highlighted = ref<number>()
let highlightTimer: number | undefined
onBeforeUnmount(() => window.clearTimeout(highlightTimer))
async function goToQuote(id: number) {
  // Bounded: each loadOlder fetches one history page; stop before an unbounded scan.
  for (let tries = 0; !originals.value.has(id) && props.hasOlder && props.loadOlder && tries < 20; tries++) {
    const before = props.data.messages.length
    await older()
    if (props.data.messages.length === before) break
  }
  await nextTick()
  const item = viewport.value?.querySelector<HTMLElement>(`[data-message-id="${id}"]`)
  if (!item) return
  item.scrollIntoView({ block: 'center' })
  highlighted.value = id
  window.clearTimeout(highlightTimer)
  highlightTimer = window.setTimeout(() => { highlighted.value = undefined }, 1600)
}
function quoteText(id: number) {
  const original = originals.value.get(id) ?? earlier.get(id)
  if (original?.deleted || props.data.isDeleted?.(props.conversationId, id)) return 'Mensagem apagada'
  if (!original || original.kind === 'note' || original.kind === 'activity') return 'Mensagem original indisponível'
  return `${original.author}: ${original.text || original.attachments?.[0]?.name || 'Anexo'}`
}
const viewport = useTemplateRef('viewport')
const unseen = ref(0)
let resume = props.positions?.get(props.conversationId)
function savePosition() {
  const box = viewport.value
  const { positions, conversationId } = props
  if (!positions || resume || !box?.clientHeight || props.data.state !== 'ready') return
  if (!props.hasNewer && pinned(props.live ? 2 : 32)) {
    positions.delete(conversationId)
    return
  }
  const top = box.getBoundingClientRect().top
  for (const item of box.querySelectorAll<HTMLElement>('[data-message-id]')) {
    const rect = item.getBoundingClientRect()
    if (rect.bottom <= top) continue
    positions.set(conversationId, { id: Number(item.dataset.messageId), offset: rect.top - top })
    break
  }
}
function pinned(tolerance = 32) {
  const box = viewport.value
  return !box || box.scrollHeight - box.scrollTop - box.clientHeight <= tolerance
}
function readable() {
  return props.active && !document.hidden && document.hasFocus() && Boolean(viewport.value?.getClientRects().length)
}
function reportTail() {
  if (props.live) emit('atTail', !resume && props.data.state === 'ready' && !props.hasNewer && !props.olderLoading && !paging && !unseen.value && readable() && pinned(2))
}
function scroll() {
  if (pinned(props.live ? 2 : 32) && (!props.live || readable())) unseen.value = 0
  reportTail()
}
function bottom() {
  if (viewport.value) viewport.value.scrollTop = viewport.value.scrollHeight
  unseen.value = 0
  reportTail()
}
let paging = false
async function older() {
  const box = viewport.value
  if (!box || !props.loadOlder || paging) return
  paging = true
  reportTail()
  const top = box.getBoundingClientRect().top
  const anchor = Array.from(box.querySelectorAll<HTMLElement>('.sac-message, .sac-activity')).find(item => item.getBoundingClientRect().bottom > top)
  const offset = anchor?.getBoundingClientRect().top
  try {
    await props.loadOlder()
    await nextTick()
    if (anchor?.isConnected && offset !== undefined) box.scrollTop += anchor.getBoundingClientRect().top - offset
  } finally {
    paging = false
    reportTail()
  }
}
async function jump(focus = true) {
  if (paging) return
  if (props.hasNewer && props.returnToTail) {
    paging = true
    reportTail()
    try { await props.returnToTail(); await nextTick() } finally { paging = false }
  }
  if (focus) viewport.value?.focus({ preventScroll: true })
  bottom()
}
watch(() => props.data.sentId, id => {
  if (id && props.active) void jump(false)
}, { flush: 'post' })
watch([() => props.data.state, () => visible.value.at(-1)?.id, () => props.data.messages.at(-1)?.id], async ([state, tail], previous) => {
  if (props.live) emit('atTail', false)
  if (state !== 'ready') { unseen.value = 0; return }
  const previousTail = previous?.[1]
  const follow = !paging && !props.hasNewer && (previousTail === undefined || (props.active && pinned(props.live ? 2 : 32) && (!props.live || readable())))
  if (!follow && tail !== previousTail && previousTail !== undefined && !paging && tail !== undefined) {
    const boundary = visible.value.findIndex(message => message.id === previousTail)
    unseen.value += boundary >= 0 ? visible.value.length - boundary - 1 : 1
  }
  await nextTick()
  const box = viewport.value
  if (!box || props.data.state !== 'ready') return
  if (resume && tail !== undefined) {
    const anchor = box.querySelector<HTMLElement>(`[data-message-id="${resume.id}"]`)
    const { offset } = resume
    resume = undefined
    if (anchor) {
      box.scrollTop += anchor.getBoundingClientRect().top - box.getBoundingClientRect().top - offset
      reportTail()
      return
    }
  }
  if (follow) bottom()
  else reportTail()
}, { immediate: true })
watch(() => [props.active, props.hasNewer, props.olderLoading], reportTail, { flush: 'post' })
const blur = () => emit('atTail', false)
let resize: ResizeObserver | undefined
onMounted(() => {
  if (!props.live) return
  window.addEventListener('focus', scroll)
  window.addEventListener('blur', blur)
  document.addEventListener('visibilitychange', scroll)
  if (viewport.value && typeof ResizeObserver !== 'undefined') {
    resize = new ResizeObserver(reportTail)
    resize.observe(viewport.value)
  }
})
onBeforeUnmount(() => {
  savePosition()
  if (!props.live) return
  emit('atTail', false)
  window.removeEventListener('focus', scroll)
  window.removeEventListener('blur', blur)
  document.removeEventListener('visibilitychange', scroll)
  resize?.disconnect()
})
</script>

<template>
  <div class="sac-thread-wrap">
    <section ref="viewport" class="sac-thread" :class="{ 'sac-thread-live': live }" tabindex="0" aria-label="Histórico de mensagens" :aria-busy="data.state === 'loading' || olderLoading" @scroll="scroll">
      <button v-if="hasOlder" type="button" class="sac-button sac-older" :disabled="olderLoading" @click="older">{{ olderLoading ? 'Carregando anteriores…' : 'Carregar mensagens anteriores' }}</button>
      <ol v-if="data.state === 'ready' && visible.length" class="sac-messages">
        <li v-for="(message, index) in visible" :key="message.id" class="sac-message-item" :data-message-id="message.id">
          <p v-if="message.day !== visible[index - 1]?.day" class="sac-day"><span>{{ message.day }}</span></p>
          <p v-if="message.kind === 'activity'" class="sac-activity"><Icon name="clock" />{{ message.text }} <span>· {{ message.time }}</span></p>
          <article v-else class="sac-message" :data-kind="message.kind"
            :class="{ 'own-note': message.kind === 'note' && own(message), 'own-actions': live && !message.deleted && own(message), 'sac-quoted-target': highlighted === message.id }">
            <header>
              <strong>{{ message.author }}</strong>
              <span v-if="message.kind === 'note'" class="sac-note-label"><Icon name="lock" /> Nota privada</span>
              <span class="time">{{ message.time }}
                <span v-if="message.status === 'delivered' || message.status === 'read'" role="img"
                  :aria-label="message.status === 'read' ? 'Lida' : 'Entregue'" :title="message.status === 'read' ? 'Lida' : 'Entregue'">
                  <Icon :name="message.status === 'read' ? 'read' : 'check'" />
                </span>
              </span>
            </header>
            <blockquote v-if="message.replyTo" aria-label="Mensagem citada">
              <button type="button" class="quote-link" :disabled="quoteGone(message.replyTo)" title="Ir para a mensagem citada"
                @click="goToQuote(message.replyTo)">{{ quoteText(message.replyTo) }}</button>
            </blockquote>
            <p><WhatsAppText :text="message.text" /></p>
            <template v-if="generation !== undefined">
              <Attachments v-for="attachment in message.attachments" :key="attachment.id" :remote="attachment" :generation="generation" :conversation-id="conversationId" :message-id="message.id" @access-error="emit('accessError', conversationId, $event)" />
            </template>
            <small v-if="message.status === 'failed'" class="sac-action-error">Falha no canal</small>
            <div v-if="!message.deleted && (reactions.has(message.id) || sending.has(message.id) || errors.has(message.id))" class="reactions" role="status">
              <span v-for="[emoji, names] in reactions.get(message.id)?.chips" :key="emoji" :title="names.join(', ')"
                :class="{ mine: reactions.get(message.id)?.self === emoji }">{{ emoji }} {{ names.length }}<span class="sac-sr">: {{ names.join(', ') }}</span></span>
              <small v-if="sending.has(message.id)">Solicitando reação…</small>
              <small v-else-if="errors.has(message.id)" class="sac-action-error">Não foi possível solicitar a reação.</small>
              <small v-else-if="reactions.get(message.id)?.pending !== undefined">
                {{ reactions.get(message.id)?.pending || 'Remoção' }} ·
                {{ now - (reactions.get(message.id)?.pendingSince ?? 0) * 1000 >= 60000 ? 'Sem confirmação. Confira no WhatsApp antes de tentar novamente.' : 'Aguardando confirmação' }}
              </small>
              <small v-else-if="reactions.get(message.id)?.failed" class="sac-action-error">Falha ao aplicar reação.</small>
            </div>
            <div v-if="live && !message.deleted && (message.kind !== 'note' || own(message))" class="message-actions" role="group" aria-label="Ações da mensagem">
              <button v-if="message.kind !== 'note'" :disabled="!canQuote" type="button"
                aria-label="Citar" title="Citar" @click="emit('quote', message)"><Icon name="reply" /></button>
              <EditorAction v-if="eligible(message)" icon="smile" label="Reagir" aria-label="Reagir" aria-haspopup="dialog"
                :disabled="sending.has(message.id)" @click="choose(message.id)" />
              <template v-if="own(message)">
                <button v-if="message.hasText" type="button" :disabled="message.kind === 'note' ? !canEditNote : !canEditReply"
                  aria-label="Editar mensagem" title="Editar mensagem · apaga a original após o envio" @click="emit('edit', message)"><Icon name="edit" /></button>
                <button type="button" :disabled="!canDelete" class="remove" aria-haspopup="dialog"
                  aria-label="Apagar" title="Apagar do Chatwoot" @click="emit('remove', message.id, $event.currentTarget as HTMLElement)"><Icon name="trash" /></button>
              </template>
            </div>
          </article>
        </li>
      </ol>
      <div v-else class="sac-state" role="status"><Icon name="chat" /><strong>{{ { ready: 'Nenhuma mensagem neste atendimento', unavailable: 'Histórico indisponível', loading: 'Carregando histórico…', error: 'Não foi possível carregar o histórico', forbidden: 'Sem acesso a esta conversa' }[data.state] }}</strong><button v-if="data.state === 'error'" type="button" class="sac-button" @click="emit('retry')">Tentar novamente</button></div>
    </section>
    <dialog v-if="target" ref="picker" class="sac-dialog" aria-label="Reagir no WhatsApp" @keydown.esc.stop @close="target = undefined">
      <header><h2>Reagir no WhatsApp</h2><button class="sac-icon-button" type="button" aria-label="Fechar" @click="picker?.close()"><Icon name="close" /></button></header>
      <div class="choices">
        <button v-for="emoji in choices" :key="emoji" class="sac-button" type="button" :aria-pressed="selected === emoji"
          :aria-label="selected === emoji ? `Remover ${emoji}` : `Reagir com ${emoji}`" @click="react(selected === emoji ? '' : emoji)">{{ emoji }}</button>
      </div>
      <button v-if="selected" class="sac-button" type="button" @click="react('')">Remover reação {{ selected }}</button>
    </dialog>
    <div v-if="unseen || hasNewer" class="sac-jump"><span v-if="unseen" class="sac-sr" role="status">{{ unseen }} novas mensagens</span><button class="sac-button" type="button" @click="jump()"><Icon name="down" /> {{ hasNewer ? 'Voltar às mensagens recentes' : `Ir para novas mensagens (${unseen})` }}</button></div>
  </div>
</template>

<style scoped>
blockquote {
  margin: .35rem 0; padding: .25rem .55rem; border-inline-start: 3px solid var(--sac-accent);
  font-size: .85rem; white-space: pre-wrap; overflow-wrap: anywhere;
}
.quote-link { all: unset; display: block; cursor: pointer; white-space: pre-wrap; overflow-wrap: anywhere; }
.quote-link:disabled { cursor: default; }
.quote-link:focus-visible { outline: 2px solid var(--sac-accent); outline-offset: 2px; }
.sac-quoted-target { box-shadow: 0 0 0 2px var(--sac-accent); }
.time { display: inline-flex; align-items: center; gap: .25rem; }
.time .sac-icon { display: block; width: 1rem; height: 1rem; }
.sac-message { position: relative; max-width: min(88%, 100% - 2.75rem); }
.own-actions { max-width: min(88%, 100% - 6.75rem); }
.sac-message:has([aria-label="Reagir"]) { max-width: min(88%, 100% - 4.75rem); }
.own-actions:has([aria-label="Reagir"]) { max-width: min(88%, 100% - 9rem); }
.reactions { display: flex; flex-wrap: wrap; gap: .3rem; align-items: center; }
.reactions > span { margin-top: .3rem; background: var(--sac-bg); padding: .1rem .45rem; border-radius: 1rem; font-size: .85rem; }
.choices { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); gap: .3rem; margin-block: .7rem; }
.choices button { padding: .35rem; font-size: 1.4rem; }
.mine, .choices button[aria-pressed="true"] { box-shadow: inset 0 0 0 2px var(--sac-accent); }
.message-actions { position: absolute; display: flex; inset-inline-start: 100%; top: 0; padding-inline: .15rem; }
[data-kind="outgoing"] .message-actions, [data-kind="note"] .message-actions { inset-inline-start: auto; inset-inline-end: 100%; }
.message-actions button {
  display: grid; place-items: center; width: 2.1rem; height: 2.25rem;
  border: 0; border-radius: .45rem; background: transparent; color: var(--sac-muted);
}
.message-actions button:is(:hover, :focus-visible):enabled { color: var(--sac-ink); background: var(--sac-surface); }
.message-actions .remove:is(:hover, :focus-visible):enabled { color: var(--sac-error); }
@media (hover: hover) {
  .sac-message:not(:hover):not(:focus-within) .message-actions { opacity: 0; pointer-events: none; }
}
.message-actions button:disabled { display: none; }
</style>
