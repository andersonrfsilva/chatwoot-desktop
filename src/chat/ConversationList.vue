<script setup lang="ts">
import { computed, onBeforeUnmount, ref, useTemplateRef, watch } from 'vue'
import { readPreference, savePreference } from '../preferences'
import Icon from './Icon.vue'
import Avatar from './Avatar.vue'
import type { Choice, Conversation, LoadState, QueueQuery } from './model'
const props = defineProps<{
  generation: number
  unreadKey: string
  resume?: { queueTop: number }
  rows: readonly Conversation[]; inboxes: readonly Choice[]; query: QueueQuery; state: LoadState; selected: number | null
  page?: { next: boolean; loading: boolean; capped?: boolean }; inboxError?: boolean
}>()
const emit = defineEmits<{ query: [QueueQuery]; select: [number, HTMLButtonElement]; retry: []; more: []; queueTop: [number] }>()
const list = useTemplateRef('list')
const sentinel = useTemplateRef('sentinel')
let atEnd = false
function requestMore() {
  if (atEnd && props.state === 'ready' && props.page?.next && !props.page.loading) emit('more')
}
let observer: IntersectionObserver | undefined
watch(sentinel, node => {
  observer?.disconnect()
  if (!node || typeof IntersectionObserver === 'undefined') return
  observer = new IntersectionObserver(([entry]) => {
    atEnd = entry.isIntersecting
    requestMore()
  }, { root: list.value, rootMargin: '0px 0px 240px 0px' })
  observer.observe(node)
}, { flush: 'post' })
onBeforeUnmount(() => observer?.disconnect())
// A short batch can leave the end in view without a new intersection event.
watch([() => props.rows.length, () => props.page?.loading, () => props.page?.next], requestMore, { flush: 'post' })
const unread = computed(() => props.rows.reduce((total, row) => total + row.unread, 0))
const unreadFirst = ref(readPreference(props.unreadKey) === 'true')
const visibleRows = computed(() => unreadFirst.value
  ? props.rows.slice().sort((a, b) => Number(b.unread > 0) - Number(a.unread > 0))
  : props.rows)
watch(unreadFirst, value => savePreference(props.unreadKey, String(value)))
watch([() => props.state, () => `${props.query.filter}|${props.query.inboxId}|${props.query.search}`, unreadFirst], ([state], [previous]) => {
  if (!list.value || state !== 'ready') return
  list.value.scrollTop = previous === 'ready' ? 0 : props.resume?.queueTop ?? 0
  if (previous === 'ready') emit('queueTop', 0)
}, { flush: 'post' })
function rememberScroll() {
  if (props.state === 'ready' && list.value) emit('queueTop', list.value.scrollTop)
}
const filters = [{ id: 'mine', name: 'Minhas' }, { id: 'all', name: 'Todas' }, { id: 'pending', name: 'Pendentes' }] as const
function change(value: Partial<QueueQuery>) { emit('query', { ...props.query, ...value }) }
</script>

<template>
  <section class="sac-queue" aria-labelledby="sac-queue-title">
    <header class="sac-queue-head">
      <div class="sac-queue-title">
        <slot />
        <h1 id="sac-queue-title" tabindex="-1">Conversas</h1>
        <button v-if="state === 'ready'" type="button" class="sac-pill" :class="{ 'has-unread': unread }" :aria-pressed="unreadFirst"
          :title="unreadFirst ? 'Restaurar ordem original' : 'Colocar conversas não lidas no topo desta página'"
          @click="unreadFirst = !unreadFirst">
          <span aria-live="polite">{{ unread }} {{ unread === 1 ? 'não lida' : 'não lidas' }}</span><span class="sac-sr"> nesta página, não lidas primeiro</span>
          <Icon v-if="unreadFirst" name="check" />
        </button>
      </div>
      <label class="sac-search"><Icon name="search" /><span class="sac-sr">Buscar conversas</span><input type="search" placeholder="Buscar conversas" :value="query.search" :disabled="state === 'unavailable'" @input="change({ search: ($event.target as HTMLInputElement).value })" /></label>
      <p v-if="page && query.search.trim()" class="sac-work-hint">Busca em toda a conta. Os filtros voltam ao limpar a busca.</p>
      <div class="sac-filters" aria-label="Filtrar conversas" role="group">
        <button v-for="filter in filters" :key="filter.id" type="button" :disabled="state === 'unavailable' || Boolean(page && query.search.trim())" :aria-pressed="query.filter === filter.id" @click="change({ filter: filter.id })">{{ filter.name }}</button>
      </div>
      <label class="sac-inbox"><Icon name="inbox" /><span class="sac-sr">Filtrar por caixa</span><select :value="query.inboxId ?? ''" :disabled="state === 'unavailable' || Boolean(page && query.search.trim())" @change="change({ inboxId: Number(($event.target as HTMLSelectElement).value) || null })"><option value="">Todas as caixas</option><option v-for="inbox in inboxes" :key="inbox.id" :value="inbox.id">{{ inbox.name }}</option></select></label>
      <p v-if="inboxError" class="sac-action-error" role="status">Não foi possível carregar as caixas. <button type="button" class="sac-button" @click="emit('retry')">Tentar novamente</button></p>
    </header>
    <div ref="list" class="sac-list" :aria-busy="state === 'loading' || page?.loading" @scroll="rememberScroll">
      <ul v-if="state === 'ready' && visibleRows.length" class="sac-rows">
        <li v-for="row in visibleRows" :key="row.id"><button class="sac-row" type="button" :aria-current="selected === row.id ? 'true' : undefined" @click="emit('select', row.id, $event.currentTarget as HTMLButtonElement)">
          <Avatar :generation="generation" :avatar="row.avatar" :name="row.name" :tone="row.id % 4" />
          <span class="sac-row-copy"><strong>{{ row.name }}</strong><span class="sac-row-preview">{{ row.preview }}</span><span class="sac-row-inbox"><Icon name="inbox" />{{ row.inbox }}</span></span>
          <span class="sac-row-meta"><span>{{ row.time }}</span><span v-if="row.unread" class="sac-unread"><span class="sac-sr">Não lidas: </span>{{ row.unread }}</span></span>
        </button></li>
      </ul>
      <div v-if="state === 'ready' && visibleRows.length && page?.next" ref="sentinel" class="sac-more" role="status">
        {{ page.loading ? 'Carregando mais conversas…' : '' }}
      </div>
      <p v-if="state === 'ready' && page?.capped" class="sac-work-hint" role="status">Mostrando as primeiras 300 conversas. Use a busca, os filtros ou a caixa para encontrar outras.</p>
      <div v-if="!(state === 'ready' && visibleRows.length)" class="sac-state" role="status"><Icon name="inbox" />
        <strong>{{ { ready: 'Nenhuma conversa', unavailable: 'Fila indisponível', loading: 'Carregando conversas…', error: 'Não foi possível carregar a fila', forbidden: 'Sem acesso à fila' }[state] }}</strong>
        <p v-if="state === 'ready'">Altere a busca ou os filtros para ver outras conversas.</p>
        <p v-if="state === 'unavailable'">O serviço de atendimento não está disponível nesta versão.</p>
        <button v-if="state === 'error'" type="button" class="sac-button" @click="emit('retry')"><Icon name="refresh" /> Tentar novamente</button>
      </div>
    </div>
  </section>
</template>
