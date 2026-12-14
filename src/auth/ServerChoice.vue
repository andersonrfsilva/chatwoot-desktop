<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import { serverApi } from '../api'
import { edition } from '../preferences'
import { serverAddress, serverOrigin } from './server'

defineEmits<{ cancel: [] }>()
const input = ref<HTMLInputElement>()
const confirm = ref<HTMLButtonElement>()
const address = ref('')
const candidate = ref<string | null>(null)
const error = ref('')
const busy = ref(false)
onMounted(() => input.value?.focus())

async function submit() {
  if (busy.value) return
  if (!candidate.value) {
    candidate.value = serverOrigin(address.value.trim())
    if (!candidate.value) {
      error.value = 'Informe uma URL HTTPS sem credenciais, caminho, consulta ou fragmento.'
      input.value?.focus()
      return
    }
    await nextTick()
    confirm.value?.focus()
    return
  }
  busy.value = true
  try {
    await serverApi.select(candidate.value)
  } catch (reason) {
    busy.value = false
    candidate.value = null
    error.value = typeof reason === 'string' && reason ? reason : 'Não foi possível selecionar o servidor.'
    await nextTick()
    input.value?.focus()
  }
}
</script>

<template>
  <main class="session-status">
    <div>
      <strong>{{ edition.name }}</strong>
      <h1>Escolher servidor</h1>
      <p v-if="edition.origin">Atual: {{ serverAddress(edition.origin) }}</p>
      <form novalidate :aria-busy="busy" @submit.prevent="submit">
        <label for="server-url">Endereço HTTPS do Chatwoot</label>
        <input id="server-url" ref="input" v-model="address" type="url" required autocomplete="off" spellcheck="false"
          placeholder="https://chat.exemplo.com" :readonly="busy" :aria-invalid="!!error" aria-describedby="server-help server-error"
          @input="candidate = null; error = ''">
        <p id="server-help">Use a raiz do servidor. Anexos em armazenamento externo não são compatíveis.</p>
        <p id="server-error" role="alert">{{ error }}</p>
        <p v-if="candidate" role="status">Confira o destino antes de entrar: <strong>{{ serverAddress(candidate) }}</strong></p>
        <button v-if="candidate" ref="confirm" type="submit" :disabled="busy">{{ busy ? 'Reiniciando…' : 'Confirmar e reiniciar' }}</button>
        <button v-else type="submit">Verificar endereço</button>
        <button v-if="edition.origin" type="button" :disabled="busy" @click="$emit('cancel')">Cancelar</button>
      </form>
    </div>
  </main>
</template>

<style scoped>
form { margin-top: 1rem; }
input { width: 100%; min-height: 2.75rem; margin-top: .5rem; padding: .5rem; font: inherit; color: inherit; background: var(--sac-page); border: 1px solid var(--sac-border); border-radius: .4rem; }
p { overflow-wrap: anywhere; }
[role='alert'] { color: var(--sac-error); }
</style>
