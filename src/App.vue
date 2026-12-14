<script setup lang="ts">
import { isTauri } from '@tauri-apps/api/core'
import { nextTick, onMounted, onUnmounted, ref, shallowRef, watch, watchEffect } from 'vue'
import { auth, desktopApi, serverApi, type AuthResult, type Session } from './api'
import ServerChoice from './auth/ServerChoice.vue'
import { serverOrigin } from './auth/server'
import { hasPendingSend } from './chat/composer'
import { provideResume } from './chat/resume'
import Diagnostics from './auth/Diagnostics.vue'
import Login from './auth/Login.vue'
import DesktopDesk from './chat/DesktopDesk.vue'
import { configureEdition, edition, fontSize, readPreference, savePreference } from './preferences'

type Theme = 'light' | 'dark' | 'system'
type View = 'server' | 'unavailable' | 'restoring' | 'login' | 'app' | 'email' | 'setup' | 'station' | 'switching' | 'blocked' | 'leaving' | 'logoutFailed'

const themeKey = ref('')
const theme = ref<Theme>('system')
watchEffect(() => {
  document.documentElement.dataset.theme = theme.value
  if (themeKey.value) savePreference(themeKey.value, theme.value)
})

function fontShortcut(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing || event.altKey || !(event.ctrlKey || event.metaKey)) return
  const key = event.key
  if (!['+', '=', '-', '0'].includes(key)) return
  event.preventDefault()
  fontSize.value = key === '0' ? 100 : Math.max(80, Math.min(150, fontSize.value + (key === '-' ? -5 : 5)))
}

const fontKey = ref('')
watch(fontSize, value => {
  document.documentElement.style.fontSize = `${value}%`
  if (fontKey.value) savePreference(fontKey.value, String(value))
}, { immediate: true })
onMounted(() => window.addEventListener('keydown', fontShortcut))
onUnmounted(() => window.removeEventListener('keydown', fontShortcut))

const desktop = isTauri()
const view = ref<View>(desktop ? 'restoring' : 'login')
const session = shallowRef<Session>()
const retainAccounts = provideResume()
const diagnostics = ref(false)
const busy = ref(false)
const error = ref('')
const notice = ref(desktop ? '' : 'Prévia web: para entrar, abra o aplicativo desktop.')
const statusHeading = ref<HTMLElement>()
const station = ref<HTMLElement>()
let diagnosticTrigger: HTMLElement | undefined
let request = 0
let remember = false

function focusPage() {
  void nextTick(() => (statusHeading.value ?? station.value)?.focus())
}

function showDiagnostics() {
  diagnosticTrigger = document.activeElement instanceof HTMLElement ? document.activeElement : undefined
  diagnostics.value = true
}

async function closeDiagnostics() {
  diagnostics.value = false
  await nextTick()
  diagnosticTrigger?.focus()
  diagnosticTrigger = undefined
}

async function run(operation: () => Promise<AuthResult>, fallback: string, onError?: (message: string) => void, requestedAccount?: number) {
  const current = ++request
  busy.value = true
  error.value = ''
  try {
    const result = await operation()
    if (current !== request) return
    retainAccounts(result.kind === 'signedIn' ? result.session : undefined)
    switch (result.kind) {
      case 'signedOut':
        session.value = undefined
        notice.value = result.warning ?? ''
        view.value = 'login'
        break
      case 'signedIn':
        session.value = result.session
        notice.value = result.warning ?? ''
        if (remember && !result.session.persistent && !result.warning) {
          notice.value = 'O cofre do sistema está indisponível. Esta sessão termina ao fechar o aplicativo.'
        }
        remember ||= result.session.persistent
        if (requestedAccount !== undefined && result.session.accountId !== requestedAccount) {
          notice.value = [notice.value, 'A troca não foi confirmada. A estação exibe apenas a conta confirmada pelo servidor.'].filter(Boolean).join(' ')
        }
        view.value = 'station'
        break
      case 'mfa':
        view.value = result.channel
        break
      case 'setup':
        view.value = 'setup'
        break
    }
    focusPage()
  } catch (reason) {
    if (current !== request) return
    // O contrato IPC só devolve strings de erro já sanitizadas no Rust.
    const message = typeof reason === 'string' && reason ? reason : fallback
    if (onError) onError(message)
    else error.value = message
  } finally {
    if (current === request) busy.value = false
  }
}

function blockAccount(message: string) {
  error.value = message
  view.value = 'blocked'
  focusPage()
}

function restore() {
  view.value = 'restoring'
  focusPage()
  return run(auth.restore, 'Não foi possível restaurar a sessão.', blockAccount)
}

function revalidate(generation: number) {
  if (view.value !== 'station' || session.value?.generation !== generation) return
  retainAccounts()
  session.value = undefined
  void restore()
}

async function bootstrap() {
  error.value = ''
  view.value = 'restoring'
  if (desktop) {
    try {
      const metadata = await serverApi.edition()
      if (typeof metadata.fixed !== 'boolean' || !metadata.name ||
          (metadata.origin === null ? metadata.fixed : !metadata.origin || serverOrigin(metadata.origin) !== metadata.origin)) {
        throw new Error('Servidor inválido')
      }
      configureEdition(metadata)
      document.title = metadata.name
    } catch {
      view.value = 'unavailable'
      error.value = 'Não foi possível verificar o servidor do aplicativo.'
      focusPage()
      return
    }
  }
  themeKey.value = edition.fixed ? 'sac.theme' : 'chatwoot.theme'
  fontKey.value = edition.fixed ? 'sac.fontSize' : 'chatwoot.fontSize'
  const size = Number(readPreference(fontKey.value))
  fontSize.value = size >= 80 && size <= 150 && size % 5 === 0 ? size : 100
  const savedTheme = readPreference(themeKey.value)
  theme.value = savedTheme === 'light' || savedTheme === 'dark' ? savedTheme : 'system'
  if (!desktop) view.value = 'login'
  else if (!edition.origin) view.value = 'server'
  else await restore()
}

onMounted(bootstrap)

function changeServer() {
  if (busy.value || view.value !== 'login' || !desktop || edition.fixed) return
  if (hasPendingSend()) {
    error.value = 'Troca bloqueada. Entre novamente e confira os envios pendentes ou verifique o armazenamento local.'
    return
  }
  error.value = ''
  view.value = 'server'
}

function login(email: string, password: string, persist: boolean) {
  if (busy.value || view.value !== 'login' || (desktop && !edition.origin)) return
  if (!desktop) {
    error.value = 'Para entrar, abra o aplicativo desktop.'
    return
  }
  remember = persist
  notice.value = ''
  return run(() => auth.login(email, password, persist), 'Não foi possível entrar. Tente novamente.')
}

function verify(code: string, backup: boolean) {
  if (busy.value) return
  return run(() => auth.verify(code, backup), 'Não foi possível verificar o código. Tente novamente.')
}

function switchAccount(accountId: number) {
  const previous = session.value
  if (busy.value || view.value !== 'station' || !previous || previous.accountId === accountId || !previous.accounts.some(account => account.id === accountId)) return
  session.value = undefined
  notice.value = ''
  view.value = 'switching'
  focusPage()
  return run(() => auth.switchAccount(accountId, previous.generation), 'Não foi possível confirmar a conta.', blockAccount, accountId)
}

function logout() {
  if (view.value === 'leaving') return
  retainAccounts()
  session.value = undefined
  notice.value = ''
  remember = false
  view.value = 'leaving'
  focusPage()
  return run(auth.logout, 'Não foi possível confirmar o encerramento da sessão.', message => {
    error.value = message
    view.value = 'logoutFailed'
    focusPage()
  })
}

async function quit() {
  try { await desktopApi.quit() }
  catch { error.value = 'Não foi possível sair do aplicativo.' }
}
</script>

<template>
  <div class="sac-app">
    <label v-if="diagnostics || view !== 'station'" class="theme">
      Tema
      <select v-model="theme">
        <option value="system">Sistema</option>
        <option value="light">Claro</option>
        <option value="dark">Escuro</option>
      </select>
    </label>
    <button v-if="desktop && !diagnostics && view !== 'station'" class="theme quit" type="button" @click="quit">Sair do aplicativo</button>
    <Diagnostics v-if="diagnostics" @back="closeDiagnostics" />
    <ServerChoice v-if="view === 'server'" @cancel="view = 'login'" />
    <Login v-else-if="view === 'login' || view === 'app' || view === 'email' || view === 'setup'"
      @change-server="changeServer"
      v-show="!diagnostics" :step="view" :busy="busy" :error="error" :notice="notice"
      @login="login" @verify="verify" @cancel="logout" @diagnostics="showDiagnostics" />
    <div v-else-if="view === 'station' && session" v-show="!diagnostics" ref="station" class="station" tabindex="-1">
      <p v-if="notice" class="station-notice" role="status">{{ notice }}</p>
      <DesktopDesk :key="session.generation" class="station-workspace" v-model:theme="theme" :session="session"
        :visible="!diagnostics" :revalidate="revalidate"
        @switch-account="switchAccount" @logout="logout" @diagnostics="showDiagnostics" @resume-desk="closeDiagnostics" />
    </div>
    <main v-else v-show="!diagnostics" class="session-status">
      <div>
        <template v-if="view === 'unavailable'">
          <h1 ref="statusHeading" tabindex="-1">Servidor não confirmado</h1>
          <button type="button" @click="bootstrap">Tentar novamente</button>
        </template>
        <h1 v-else ref="statusHeading" tabindex="-1">{{ view === 'restoring' ? 'Verificando sessão…' : view === 'switching' ? 'Confirmando a conta…' : view === 'leaving' ? 'Encerrando sessão…' : view === 'blocked' ? 'Conta não confirmada' : 'Encerramento não confirmado' }}</h1>
        <p v-if="error" role="alert">{{ error }}</p>
        <p v-if="view === 'blocked'">Repita a verificação ou saia para entrar novamente.</p>
        <button v-if="view === 'blocked'" type="button" @click="restore">Repetir verificação</button>
        <button v-if="view === 'switching' || view === 'blocked' || view === 'logoutFailed'" type="button" @click="logout">
          {{ view === 'logoutFailed' ? 'Tentar sair novamente' : 'Sair' }}
        </button>
      </div>
    </main>
  </div>
</template>

<style scoped>
.sac-app {
  --sac-page: var(--sac-bg);
  --sac-panel: var(--sac-surface);
  --sac-wash: var(--sac-soft);
  --sac-fg: var(--sac-ink);
  --sac-border: var(--sac-control-line);
  min-height: 100vh;
  color: var(--sac-fg);
  background: var(--sac-page);
}
.theme { position: absolute; z-index: 1; inset: .65rem .75rem auto auto; display: flex; align-items: center; font-size: .875rem; gap: .45rem; padding: .1rem .45rem; border: 1px solid var(--sac-border); border-radius: .5rem; background: var(--sac-panel); }
.theme select { min-height: 2rem; font: inherit; color: inherit; background: transparent; border: none; }
.theme.quit { inset-inline: .75rem auto; min-height: 2.3rem; color: inherit; cursor: pointer; }
.session-status { display: grid; min-height: 100vh; place-items: center; padding: 4.5rem 1rem 2rem; }
.session-status > :deep(div) { width: min(100%, 30rem); min-width: 0; padding: 1.5rem; border-radius: .75rem; background: var(--sac-panel); border: 1px solid var(--sac-border); }
.session-status :deep(p) { margin-top: .75rem; }
.session-status :deep(h1), .station-notice { margin: 0; }
.session-status :deep(button) { min-height: 2.75rem; margin: .35rem .5rem .35rem 0; padding: .45rem .7rem; border: 1px solid var(--sac-border); border-radius: .4rem; font: inherit; font-weight: 650; color: var(--sac-fg); background: var(--sac-wash); cursor: pointer; }
.station-notice { padding: .5rem 1rem; background: var(--sac-wash); border-bottom: 1px solid var(--sac-border); }
.station { display: grid; grid-template-rows: auto minmax(0, 1fr); height: 100vh; height: 100dvh; }
.station-workspace.sac-workspace { grid-row: 2; height: 100%; }
.theme select:focus-visible, .session-status button:focus-visible { outline-color: var(--sac-focus); }
</style>
