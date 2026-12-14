<script setup lang="ts">
import Icon from './Icon.vue'
import { initials, type Contact, type Conversation, type LoadState } from './model'
defineProps<{ row: Conversation; contact?: Contact; state?: LoadState }>()
const emit = defineEmits<{ close: []; retry: [] }>()
</script>

<template>
  <aside id="sac-contact" class="sac-contact" aria-labelledby="sac-contact-title">
    <header class="sac-contact-head"><div><p class="sac-kicker">CONTEXTO</p><h2 id="sac-contact-title" tabindex="-1">Detalhes do contato</h2></div><button class="sac-icon-button" type="button" aria-label="Fechar detalhes" @click="emit('close')"><Icon name="close" /></button></header>
    <div class="sac-contact-body">
      <div class="sac-contact-card">
        <span class="sac-avatar" :data-tone="row.id % 4" aria-hidden="true">{{ initials(row.name) }}</span>
        <h3>{{ row.name }}</h3><p>Contato · {{ row.inbox }}</p>
      </div>
      <template v-if="row.labels || contact">
        <section class="sac-contact-block"><h3>Atribuição</h3><dl><div><dt>Equipe</dt><dd>{{ row.team || contact?.team || 'Sem equipe' }}</dd></div><div><dt>Responsável</dt><dd>{{ row.assignee || contact?.assignee || 'Sem responsável' }}</dd></div></dl></section>
        <section class="sac-contact-block"><h3>Etiquetas</h3><ul v-if="(row.labels ?? contact?.labels)?.length" class="sac-tags"><li v-for="label in row.labels ?? contact?.labels" :key="label">{{ label }}</li></ul><p v-else class="sac-muted">Sem etiquetas.</p></section>
      </template>
      <template v-if="contact">
        <div v-if="contact.email || contact.phone" class="sac-contact-block sac-contact-lines">
          <p v-if="contact.email"><Icon name="mail" /><span class="sac-sr">E-mail: </span>{{ contact.email }}</p>
          <p v-if="contact.phone"><Icon name="phone" /><span class="sac-sr">Telefone: </span>{{ contact.phone }}</p>
        </div>
        <section class="sac-contact-block"><h3>Histórico do contato</h3><ul v-if="contact.history.length" class="sac-contact-history"><li v-for="item in contact.history" :key="item.id"><p class="sac-history-date"><Icon name="clock" />{{ item.date }} · #{{ item.id }}</p><strong>{{ item.subject }}</strong><p>{{ item.status }}</p></li></ul><p v-else class="sac-muted">Nenhum atendimento anterior.</p></section>
      </template>
      <p v-else-if="state === 'loading'" class="sac-contact-block sac-muted" role="status">Carregando dados do contato…</p>
      <p v-else-if="state === 'forbidden'" class="sac-contact-block sac-muted" role="status">Sem acesso aos dados do contato.</p>
      <div v-else-if="state === 'error'" class="sac-contact-block" role="status">Não foi possível carregar os dados do contato. <button type="button" class="sac-button" @click="emit('retry')">Tentar novamente</button></div>
      <p v-else class="sac-contact-block sac-muted">Dados complementares indisponíveis.</p>
    </div>
  </aside>
</template>
