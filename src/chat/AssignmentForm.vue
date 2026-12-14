<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import type { AssignmentOptions, Conversation, ConversationChange } from './model'

const props = defineProps<{
  row: Conversation; disabled: boolean
  load: (id: number) => Promise<AssignmentOptions | undefined>
}>()
const emit = defineEmits<{ confirm: [change: ConversationChange] }>()
const choices = shallowRef<AssignmentOptions>()
const loading = ref(false)
const kind = ref<'agent' | 'team' | 'label'>('agent')
const recipient = ref(0)
const label = ref('')
const recipients = computed(() => kind.value === 'agent' ? choices.value?.agents : choices.value?.teams)
const applied = computed(() => props.row.labels?.includes(label.value) ?? false)
const valid = computed(() => kind.value === 'label' ? choices.value?.labels.includes(label.value) : recipients.value?.some(item => item.id === recipient.value))
watch([kind, () => props.row.assignee, () => props.row.team, () => props.row.labels], () => {
  recipient.value = 0
  label.value = ''
})
async function loadOptions() {
  loading.value = true
  choices.value = await props.load(props.row.id)
  loading.value = false
}
onMounted(loadOptions)
function confirm() {
  if (!valid.value || props.disabled) return
  emit('confirm', kind.value === 'label' ? { kind: 'label', label: label.value, add: !applied.value } : { kind: kind.value, id: recipient.value })
}
</script>

<template>
  <p v-if="loading" role="status">Carregando opções de atendimento…</p>
  <p v-else-if="!choices" role="alert">Não foi possível carregar as opções. <button type="button" class="sac-button" :disabled="disabled" @click="loadOptions">Tentar novamente</button></p>
  <form v-else class="sac-action-form" @submit.prevent="confirm">
    <p>#{{ row.id }} · {{ row.assignee || 'Sem responsável' }} · {{ row.team || 'Sem equipe' }}</p>
    <p>Etiquetas: {{ row.labels?.join(', ') || 'Nenhuma' }}</p>
    <label>Ação<select v-model="kind"><option value="agent">Transferir para agente</option><option value="team">Transferir para equipe</option><option value="label">Alterar etiqueta</option></select></label>
    <template v-if="kind === 'label'">
      <label v-if="choices.labels.length">Etiqueta<select v-model="label" required><option value="" disabled>Selecione uma etiqueta</option><option v-for="name in choices.labels" :key="name" :value="name">{{ name }}</option></select></label>
      <p v-else role="status">Nenhuma etiqueta disponível.</p>
    </template>
    <label v-else-if="recipients?.length">{{ kind === 'agent' ? 'Novo responsável' : 'Nova equipe' }}<select v-model.number="recipient" required><option :value="0" disabled>Selecione o destino</option><option v-for="item in recipients" :key="item.id" :value="item.id">{{ item.name }} · #{{ item.id }}</option></select></label>
    <p v-else role="status">Nenhum destino disponível.</p>
    <button type="submit" class="sac-button sac-primary" :disabled="disabled || !valid">{{ kind !== 'label' ? 'Confirmar transferência' : applied ? 'Remover etiqueta' : 'Adicionar etiqueta' }}</button>
  </form>
</template>
