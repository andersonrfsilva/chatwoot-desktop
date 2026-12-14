<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { edition } from '../preferences'
import { serverAddress } from './server'

defineOptions({ name: 'SessionLogin' })

const props = defineProps<{
  step: 'login' | 'app' | 'email' | 'setup'
  busy: boolean
  error: string
  notice: string
}>()
const emit = defineEmits<{
  login: [email: string, password: string, remember: boolean]
  verify: [code: string, backup: boolean]
  cancel: []
  diagnostics: []
  changeServer: []
}>()
const email = ref('')
const password = ref('')
const remember = ref(false)
const code = ref('')
const backup = ref(false)
const heading = ref<HTMLElement>()
const codeInput = ref<HTMLInputElement>()
const passwordInput = ref<HTMLInputElement>()
const showPassword = ref(false)

watch(() => props.step, async () => {
  code.value = ''
  backup.value = false
  remember.value = false
  await nextTick()
  if (codeInput.value) codeInput.value.focus()
  else heading.value?.focus()
}, { immediate: true })

watch(() => props.error, async error => {
  if (!error) return
  await nextTick()
  const target = codeInput.value ?? passwordInput.value ?? heading.value
  target?.focus()
})

async function toggleBackup() {
  backup.value = !backup.value
  code.value = ''
  await nextTick()
  codeInput.value?.focus()
}

function submit() {
  if (props.busy) return
  if (props.step === 'login') {
    emit('login', email.value.trim(), password.value, remember.value)
    password.value = ''
    showPassword.value = false
  } else if (props.step !== 'setup' && code.value.trim()) {
    emit('verify', code.value.trim(), backup.value)
    code.value = ''
  }
}
</script>

<template>
  <main class="auth-page">
    <div class="auth-card">
      <div class="auth-brand">{{ edition.name }}</div>
      <p v-if="edition.origin" class="destination">Servidor: <strong>{{ serverAddress(edition.origin) }}</strong></p>
      <h1 ref="heading" tabindex="-1">{{ step === 'login' ? 'Entrar na estação' : step === 'setup' ? 'Configure a autenticação' : 'Verificação em duas etapas' }}</h1>
      <p v-if="step === 'login'" class="intro">Use sua conta de atendimento para acessar a estação.</p>
      <p v-else-if="step === 'setup'" class="intro">Abra <strong>{{ edition.origin }}</strong> no navegador. Configure a autenticação em duas etapas e depois entre novamente no aplicativo.</p>
      <p v-else id="code-help" class="intro">
        {{ backup ? 'Use um dos códigos de recuperação da sua conta.' : step === 'email' ? 'Informe o código enviado ao seu e-mail.' : 'Informe o código exibido no seu aplicativo autenticador.' }}
      </p>
      <p v-if="notice" role="status" class="message">{{ notice }}</p>
      <form v-if="step !== 'setup'" :aria-busy="busy" @submit.prevent="submit">
        <template v-if="step === 'login'">
          <label for="login-email">E-mail</label>
          <input id="login-email" v-model="email" type="email" autocomplete="username" required :readonly="busy"
            :aria-describedby="error ? 'auth-error' : undefined">
          <label for="login-password">Senha</label>
          <div class="password-row">
            <input id="login-password" ref="passwordInput" v-model="password" :type="showPassword ? 'text' : 'password'"
              autocomplete="current-password" required :readonly="busy" :aria-describedby="error ? 'auth-error' : undefined">
            <button class="secondary" type="button" :disabled="busy" @click="showPassword = !showPassword">{{ showPassword ? 'Ocultar' : 'Mostrar' }} senha</button>
          </div>
          <label class="remember"><input v-model="remember" type="checkbox" :disabled="busy" aria-describedby="remember-help"> Manter sessão neste computador</label>
          <p id="remember-help" class="hint">Só em um computador de confiança. O aplicativo usa o cofre do sistema; se estiver indisponível, a sessão termina ao fechar o aplicativo.</p>
        </template>
        <template v-else>
          <label for="login-code">{{ backup ? 'Código de recuperação' : 'Código de verificação' }}</label>
          <input id="login-code" ref="codeInput" v-model="code" type="text" :inputmode="backup ? 'text' : 'numeric'"
            :autocomplete="backup ? 'off' : 'one-time-code'" autocapitalize="none" spellcheck="false" required :readonly="busy"
            :aria-describedby="error ? 'code-help auth-error' : 'code-help'">
        </template>
        <p v-if="error" id="auth-error" role="alert" class="message error">{{ error }}</p>
        <button class="primary" type="submit" :aria-disabled="busy">
          {{ busy ? (step === 'login' ? 'Entrando…' : 'Verificando…') : (step === 'login' ? 'Entrar' : 'Verificar') }}
        </button>
      </form>
      <p v-else-if="error" role="alert" class="message error">{{ error }}</p>
      <div class="auth-actions">
        <button v-if="step === 'app'" type="button" class="secondary" :disabled="busy" @click="toggleBackup">
          {{ backup ? 'Usar código de verificação' : 'Usar código de recuperação' }}
        </button>
        <button v-if="step !== 'login'" type="button" class="secondary" @click="$emit('cancel')">Voltar ao login</button>
        <button v-else type="button" class="secondary" :disabled="busy" @click="$emit('diagnostics')">Diagnóstico do aplicativo</button>
        <button v-if="step === 'login' && edition.origin && !edition.fixed" type="button" class="secondary" :disabled="busy" @click="$emit('changeServer')">Trocar servidor</button>
      </div>
    </div>
  </main>
</template>

<style scoped>
.auth-page { display: grid; align-items: center; min-height: 100vh; padding: 4.5rem 1rem 2rem; background: linear-gradient(145deg, var(--sac-wash), var(--sac-page) 70%); }
.auth-card { width: min(100%, 30rem); justify-self: center; padding: clamp(1rem, 5vw, 2.25rem); border: 1px solid var(--sac-border); border-radius: 1rem; background: var(--sac-panel); box-shadow: 0 1rem 3rem #08242224; }
.auth-brand { display: flex; align-items: center; gap: .65rem; font-weight: 750; margin-bottom: 1.5rem; }
.destination { overflow-wrap: anywhere; margin: 0 0 .75rem; }
h1 { margin: 0; font-size: clamp(1.5rem, 4vw, 2rem); line-height: 1.2; }
.intro, .hint { color: var(--sac-muted); }
.intro { margin: .65rem 0 0; }
.hint { margin: 0 0 .5rem; font-size: .875rem; }
form { display: grid; gap: .4rem; margin-top: 1.25rem; }
label { font-weight: 650; }
input:not([type='checkbox']) { width: 100%; min-width: 0; min-height: 2.75rem; margin-bottom: .5rem; padding: .55rem .7rem; font: inherit; color: var(--sac-fg); background: var(--sac-page); border: 1px solid var(--sac-border); border-radius: .4rem; }
.password-row { display: flex; flex-wrap: wrap; align-items: start; gap: 0 .5rem; }
.password-row input { flex: 1 1 10rem; }
.remember { display: flex; align-items: center; min-height: 2.75rem; gap: .55rem; width: fit-content; }
.remember input { inline-size: 1.1rem; block-size: 1.1rem; accent-color: #127368; }
button { min-height: 2.75rem; padding: .45rem .75rem; font: inherit; font-weight: 650; border: 1px solid; border-radius: .4rem; cursor: pointer; }
.primary { background: #12514a; border-color: #12514a; color: #fff; }
.primary:hover { background: #17695f; }
.primary[aria-disabled='true'] { cursor: wait; opacity: .8; }
.secondary { color: var(--sac-fg); border-color: var(--sac-border); background: transparent; font-size: .9rem; }
.secondary:hover { background: var(--sac-wash); }
.secondary:disabled { cursor: not-allowed; opacity: .65; }
.message { margin: .65rem 0; border-inline-start: 3px solid currentColor; padding: .5rem .75rem; background: var(--sac-wash); }
.error { color: var(--sac-error); }
.auth-actions { display: flex; gap: .5rem; flex-wrap: wrap; margin-top: 1rem; }
.auth-card :focus-visible { outline-color: var(--sac-focus); }
</style>
