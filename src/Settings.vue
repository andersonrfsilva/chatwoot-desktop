<script setup lang="ts">
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { desktopApi, type AlertPrefs, type AlertSource, type Session, type UpdateStatus } from './api'
import { readPreference, savePreference, scopedKey } from './preferences'

defineOptions({ name: 'DesktopSettings' })
const props = defineProps<{ session: Session; conversationId: number | null; busy: boolean }>()
const emit = defineEmits<{ open: [number]; installing: [boolean]; expired: []; forbidden: [number] }>()
const { generation, userId, accountId } = props.session
const key = scopedKey(`sac:alerts:${userId}:${accountId}`)
const asked = scopedKey(`sac:alerts-asked:${userId}:${accountId}`)
const sources: Record<AlertSource, string> = {
  messages: 'Toda mensagem recebida',
  personal: 'Avisos do Chatwoot (atribuição, menção, SLA, conforme suas preferências no Chatwoot)',
  both: 'Os dois, sem repetir',
}
const prefs = ref<AlertPrefs>({ enabled: false, sound: false, preview: false, source: 'both' })
const warning = ref('')
const alertError = ref('')
const changing = ref(false)
const autostart = ref<boolean | null>(null)
const tray = ref(false)
let disposed = false
const listeners: UnlistenFn[] = []
function register(stop: UnlistenFn) {
  if (disposed) stop()
  else listeners.push(stop)
}
onBeforeUnmount(() => {
  disposed = true
  for (const stop of listeners) stop()
})

let firstLogin = false
try {
  const saved = JSON.parse(localStorage.getItem(key) ?? 'null')
  firstLogin = saved === null && !readPreference(asked)
  // Preferências anteriores à escolha de origem mantêm o aviso de toda mensagem recebida.
  const source: AlertSource = Object.hasOwn(sources, saved?.source) ? saved.source : 'messages'
  if (saved?.enabled === true) prefs.value = { enabled: true, sound: saved.sound === true, preview: saved.preview === true, source }
} catch { warning.value = 'Não foi possível ler as preferências locais.' }

// Serializar mudanças de conversa e de privacidade para não reaplicar um estado antigo.
let applied = Promise.resolve()
function configure() {
  applied = applied.then(async () => {
    if (disposed) return
    await desktopApi.configure(generation, props.conversationId, prefs.value)
    alertError.value = ''
  }).catch((reason) => {
    // Mensagens do comando são frases em pt-BR; códigos internos ('stale', 'failed') ficam com o texto genérico.
    alertError.value = typeof reason === 'string' && reason.includes(' ') ? reason : 'Não foi possível confirmar os alertas. Confira as permissões do sistema.'
  })
  return applied
}
function save() {
  savePreference(asked, '1')
  try {
    localStorage.removeItem(key)
    if (prefs.value.enabled) localStorage.setItem(key, JSON.stringify(prefs.value))
  } catch { warning.value = 'Não foi possível salvar a preferência. Confira os alertas no próximo acesso.' }
}
watch(() => props.conversationId, () => { if (prefs.value.enabled) void configure() })
void configure()

// No primeiro acesso desta conta, pedir a permissão do sistema uma única vez; o macOS só lista o app depois do pedido.
async function offer() {
  savePreference(asked, '1')
  changing.value = true
  try {
    await desktopApi.permit()
    if (disposed || prefs.value.enabled) return
    prefs.value = { enabled: true, sound: false, preview: false, source: 'both' }
    save()
    await configure()
  } catch { alertError.value = 'Permissão negada ou indisponível. Confira os alertas nas configurações do sistema.' }
  finally { changing.value = false }
}
if (firstLogin) void offer()

async function toggle(option: Exclude<keyof AlertPrefs, 'source'>) {
  if (changing.value) return
  changing.value = true
  try {
    if (option === 'enabled' && !prefs.value.enabled) await desktopApi.permit()
    if (disposed) return
    if (option === 'enabled' && prefs.value.enabled) prefs.value = { enabled: false, sound: false, preview: false, source: 'both' }
    else prefs.value[option] = !prefs.value[option]
    save()
    await configure()
  } catch { alertError.value = 'Permissão negada ou indisponível. Confira os alertas nas configurações do sistema.' }
  finally { changing.value = false }
}
async function choose(source: AlertSource) {
  if (changing.value || !prefs.value.enabled || prefs.value.source === source) return
  changing.value = true
  try {
    prefs.value.source = source
    save()
    await configure()
  } finally { changing.value = false }
}
void listen<{ generation: number; conversationId: number }>('desktop-open', ({ payload }) => {
  if (!disposed && prefs.value.enabled && payload.generation === generation && Number.isSafeInteger(payload.conversationId) && payload.conversationId > 0) emit('open', payload.conversationId)
}).then(register).catch(() => { warning.value = 'Não foi possível habilitar a abertura pelo alerta.' })
void listen<{ generation: number }>('desktop-session', ({ payload }) => {
  if (!disposed && payload.generation === generation) emit('expired')
}).then(register).catch(() => { warning.value = 'Não foi possível acompanhar a validade da sessão.' })
void listen<{ generation: number; conversationId: number }>('desktop-forbidden', ({ payload }) => {
  if (!disposed && payload.generation === generation && Number.isSafeInteger(payload.conversationId) && payload.conversationId > 0) emit('forbidden', payload.conversationId)
}).then(register).catch(() => { warning.value = 'Não foi possível acompanhar as permissões das conversas.' })
void desktopApi.settings().then(settings => {
  autostart.value = settings.autostart
  tray.value = settings.tray
}).catch(() => { warning.value = 'Configurações do sistema indisponíveis.' })
async function startup() {
  if (autostart.value === null || changing.value) return
  changing.value = true
  const enabled = !autostart.value
  try {
    await desktopApi.autostart(enabled)
    autostart.value = enabled
  } catch { warning.value = 'Não foi possível alterar o início automático.' }
  finally { changing.value = false }
}

const labels = {
  disabled: 'Atualização automática não configurada.', managed: 'Atualizações pelo gerenciador de pacotes do sistema.',
  checking: 'Verificando atualizações…', current: 'Aplicativo atualizado.', available: 'Atualização disponível',
  error: 'Não foi possível verificar a atualização.', installing: 'Instalando atualização…', installed: 'Atualização instalada. Para concluir, saia do aplicativo e abra novamente.',
}
const status = ref<UpdateStatus>({ state: 'checking', version: null })
const pending = ref(false)
const installing = computed(() => pending.value || status.value.state === 'installing')
watch(installing, value => emit('installing', value), { flush: 'sync' })
let received = false
void listen<UpdateStatus>('update-status', ({ payload }) => {
  received = true
  status.value = payload
}).then(register).catch(() => { warning.value = 'Não foi possível acompanhar atualizações em tempo real.' }).then(async () => {
  if (disposed) return
  const snapshot = await desktopApi.status()
  if (!received) status.value = snapshot
}).catch(() => { if (!received) status.value = { state: 'error', version: null } })
async function install() {
  if (props.busy || installing.value || changing.value || status.value.state !== 'available') return
  pending.value = true
  try {
    await desktopApi.install(props.busy)
    status.value = { ...status.value, state: 'installed' }
  } catch (reason) {
    if (status.value.state === 'installing') status.value = { state: 'error', version: null }
    warning.value = typeof reason === 'string' ? reason : 'Não foi possível instalar a atualização.'
  } finally { pending.value = false }
}
async function quit() {
  if (props.busy || installing.value) return
  try { await desktopApi.quit() } catch { warning.value = 'Não foi possível sair do aplicativo.' }
}
</script>

<template>
  <div class="preferences">
    <section>
      <h3>Alertas desta conta</h3>
      <label><input type="checkbox" :checked="prefs.enabled" :disabled="changing || installing" @change="($event.target as HTMLInputElement).checked = prefs.enabled; toggle('enabled')">Avisar neste computador</label>
      <fieldset>
        <legend>Origem dos alertas</legend>
        <label v-for="(text, source) in sources" :key="source">
          <input type="radio" name="alert-source" :value="source" :checked="prefs.source === source" :disabled="changing || installing || !prefs.enabled" @change="choose(source)">{{ text }}
        </label>
      </fieldset>
      <label v-for="(text, option) in { sound: 'Tocar som', preview: 'Mostrar prévia do conteúdo na tela' }" :key="option">
        <input type="checkbox" :checked="prefs[option]" :disabled="changing || installing || !prefs.enabled" @change="($event.target as HTMLInputElement).checked = prefs[option]; toggle(option)">{{ text }}
      </label>
      <p v-if="alertError" role="alert">{{ alertError }}</p>
    </section>
    <section>
      <h3>Neste computador</h3>
      <label v-if="autostart !== null"><input type="checkbox" :checked="autostart" :disabled="changing || installing" @change="($event.target as HTMLInputElement).checked = !!autostart; startup()">Iniciar com o sistema</label>
      <p v-else>Início automático indisponível.</p>
      <p>Fechar a janela mantém o aplicativo ativo. {{ tray ? 'Use Mostrar no menu do aplicativo para voltar.' : 'Volte pela barra de tarefas.' }}</p>
      <p role="status">{{ pending ? labels.installing : labels[status.state] }} {{ status.state === 'available' && !pending ? status.version : '' }}</p>
      <p v-if="busy">Conclua rascunhos, mídia e envios pendentes antes de atualizar ou sair.</p>
      <button v-if="status.state === 'available'" class="sac-button sac-primary" type="button" :disabled="busy || changing || installing" @click="install">Instalar atualização</button>
      <button class="sac-button" type="button" :disabled="busy || changing || installing" @click="quit">Sair do aplicativo</button>
      <p v-if="warning" role="alert">{{ warning }}</p>
    </section>
  </div>
</template>

<style scoped>
section { margin-top: .85rem; padding-top: .75rem; border-top: 1px solid var(--sac-line); display: grid; gap: .5rem; }
h3 { font-size: .95rem; }
fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: .25rem; }
legend { font-size: .875rem; color: var(--sac-muted); }
.preferences label { display: flex; align-items: center; min-height: 1.8rem; }
input { width: 1.1rem; height: 1.1rem; accent-color: var(--sac-accent); }
p { font-size: .875rem; color: var(--sac-muted); }
[role='alert'] { color: var(--sac-error); }
</style>
