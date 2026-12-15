<script setup lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue'
import { readPreference, savePreference } from '../preferences'
import Icon from './Icon.vue'
import { initials, type Choice, type Conversation, type LoadState, type QueueQuery } from './model'
const props = defineProps<{
  unreadKey: string
  resume?: { queueTop: number }
  rows: readonly Conversation[]; inboxes: readonly Choice[]; query: QueueQuery; state: LoadState; selected: number | null
  page?: { number: number; previous: boolean; next: boolean; loading: boolean }; inboxError?: boolean
}>()
const emit = defineEmits<{ query: [QueueQuery]; select: [number, HTMLButtonElement]; retry: []; page: [direction: -1 | 1]; queueTop: [number] }>()
const list = useTemplateRef('list')
const unread = computed(() => props.rows.reduce((total, row) => total + row.unread, 0))
const unreadOnly = ref(readPreference(props.unreadKey) === 'true')
const visibleRows = computed(() => unreadOnly.value
  ? props.rows.filter(row => row.unread > 0)
  : props.rows.slice().sort((a, b) => Number(b.unread > 0) - Number(a.unread > 0)))
watch(unreadOnly, value => savePreference(props.unreadKey, String(value)))
watch([() => props.state, () => props.page?.number, unreadOnly], ([state], [previous]) => {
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
      <div class="sac-queue-heading"><slot /><p class="sac-kicker">CENTRAL DE ATENDIMENTO</p></div>
      <div class="sac-queue-title">
        <h1 id="sac-queue-title" tabindex="-1">Conversas</h1>
        <button v-if="state === 'ready'" type="button" class="sac-pill" :class="{ 'has-unread': unread }" :aria-pressed="unreadOnly"
          :title="unreadOnly ? 'Remover filtro de não lidas' : 'Mostrar só conversas com mensagens não lidas nesta página'"
          @click="unreadOnly = !unreadOnly">
          <span aria-live="polite">{{ unread }} {{ unread === 1 ? 'não lida' : 'não lidas' }}</span><span class="sac-sr"> nesta página, filtrar conversas</span>
          <Icon v-if="unreadOnly" name="check" />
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
          <span class="sac-avatar" :data-tone="row.id % 4" aria-hidden="true">{{ initials(row.name) }}</span>
          <span class="sac-row-copy"><strong>{{ row.name }}</strong><span class="sac-row-preview">{{ row.preview }}</span><span class="sac-row-inbox"><Icon name="inbox" />{{ row.inbox }}</span></span>
          <span class="sac-row-meta"><span>{{ row.time }}</span><span v-if="row.unread" class="sac-unread"><span class="sac-sr">Não lidas: </span>{{ row.unread }}</span></span>
        </button></li>
      </ul>
      <div v-else class="sac-state" role="status"><Icon name="inbox" />
        <strong>{{ { ready: 'Nenhuma conversa', unavailable: 'Fila indisponível', loading: 'Carregando conversas…', error: 'Não foi possível carregar a fila', forbidden: 'Sem acesso à fila' }[state] }}</strong>
        <p v-if="state === 'ready' && unreadOnly">Nenhuma mensagem não lida nesta página. Clique no contador para remover o filtro.</p>
        <p v-else-if="state === 'ready'">Altere a busca ou os filtros para ver outras conversas.</p>
        <p v-if="state === 'unavailable'">O serviço de atendimento não está disponível nesta versão.</p>
        <button v-if="state === 'error'" type="button" class="sac-button" @click="emit('retry')"><Icon name="refresh" /> Tentar novamente</button>
      </div>
    </div>
    <nav v-if="state === 'ready' && page && (page.previous || page.next)" class="sac-pagination" aria-label="Páginas de conversas">
      <button class="sac-button" type="button" :disabled="!page.previous" :aria-disabled="page.loading || undefined" @click="emit('page', -1)">Anterior</button>
      <span role="status">Página {{ page.number }}</span>
      <button class="sac-button" type="button" :disabled="!page.next" :aria-disabled="page.loading || undefined" @click="emit('page', 1)">Próxima</button>
    </nav>
  </section>
</template>
