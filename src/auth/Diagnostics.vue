<script setup lang="ts">
import { invoke, isTauri } from '@tauri-apps/api/core'
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { edition } from '../preferences'

defineOptions({ name: 'LocalDiagnostics' })
defineEmits<{ back: [] }>()

const heading = ref<HTMLElement>()
const diagnostics = ref<HTMLElement>()
const desktop = isTauri()
const trayVisible = ref(false)
const trayBusy = ref(false)
const trayStatus = ref(desktop ? 'Ícone de teste ainda não solicitado.' : 'Disponível somente no aplicativo desktop.')
const audioBusy = ref(false)
const audioStatus = ref('Microfone não solicitado.')
const playbackStatus = ref('')
const clip = ref('')
const format = ref('')
let stream: MediaStream | undefined
let timer: ReturnType<typeof setTimeout> | undefined
let mounted = true

onMounted(() => heading.value?.focus())
onBeforeUnmount(() => {
  mounted = false
  clearTimeout(timer)
  releaseMicrophone()
  clearClip()
  if (trayVisible.value) void invoke('diagnosticar_bandeja', { mostrar: false }).catch(() => undefined)
})

function releaseMicrophone() {
  stream?.getTracks().forEach(track => track.stop())
  stream = undefined
}

function clearClip() {
  if (clip.value) URL.revokeObjectURL(clip.value)
  clip.value = ''
  format.value = ''
  playbackStatus.value = ''
}

async function testAudio() {
  if (audioBusy.value) return
  if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') {
    audioStatus.value = 'Este ambiente não oferece captura e gravação de áudio.'
    return
  }
  clearClip()
  audioBusy.value = true
  audioStatus.value = 'Aguardando acesso ao microfone…'
  try {
    const input = await navigator.mediaDevices.getUserMedia({ audio: true })
    if (!mounted) {
      input.getTracks().forEach(track => track.stop())
      return
    }
    stream = input
    const recorder = new MediaRecorder(input)
    const parts: Blob[] = []
    recorder.ondataavailable = event => {
      if (event.data.size) parts.push(event.data)
    }
    recorder.onerror = () => {
      clearTimeout(timer)
      releaseMicrophone()
      audioStatus.value = 'A gravação falhou neste ambiente.'
      audioBusy.value = false
    }
    recorder.onstop = () => {
      if (!mounted || !audioBusy.value) return
      clearTimeout(timer)
      releaseMicrophone()
      audioBusy.value = false
      const type = parts[0]?.type || recorder.mimeType
      const recording = new Blob(parts, { type })
      if (!recording.size) {
        audioStatus.value = 'Nenhum áudio foi capturado. Confira o microfone e repita.'
        return
      }
      clip.value = URL.createObjectURL(recording)
      format.value = type || 'não informado pelo sistema'
      audioStatus.value = 'Gravação pronta. Reproduza para conferir se o som ficou audível.'
    }
    recorder.start()
    audioStatus.value = 'Gravando por até três segundos…'
    timer = setTimeout(() => {
      if (recorder.state !== 'inactive') recorder.stop()
      releaseMicrophone()
    }, 3000)
  } catch (error) {
    if (!mounted) return
    releaseMicrophone()
    audioBusy.value = false
    audioStatus.value = error instanceof DOMException && error.name === 'NotAllowedError'
      ? 'Acesso ao microfone negado. Confira as permissões do sistema e repita.'
      : 'Não foi possível gravar. Confira se há um microfone disponível e repita.'
  }
}

async function testTray() {
  if (!desktop || trayBusy.value) return
  trayBusy.value = true
  const mostrar = !trayVisible.value
  try {
    await invoke('diagnosticar_bandeja', { mostrar })
    if (!mounted) {
      if (mostrar) void invoke('diagnosticar_bandeja', { mostrar: false }).catch(() => undefined)
      return
    }
    trayVisible.value = mostrar
    trayStatus.value = mostrar
      ? 'Ícone criado. Confira se aparece na área de status do sistema.'
      : 'Ícone de teste removido.'
  } catch (error) {
    trayStatus.value = typeof error === 'string' ? error : 'Não foi possível testar a bandeja.'
  } finally {
    trayBusy.value = false
  }
}
</script>

<template>
  <div class="diagnostics">
    <a class="skip" href="#diagnostico" @click.prevent="diagnostics?.focus()">Ir para os testes</a>
    <header>
      <div class="frame">
        <p class="eyebrow">{{ edition.name }}</p>
        <h1 ref="heading" tabindex="-1">Diagnóstico do aplicativo</h1>
        <p class="intro">Confira os recursos deste computador. Os testes são locais e não conectam ao servidor de atendimento.</p>
        <p class="badge">{{ desktop ? 'Aplicativo desktop' : 'Prévia web' }}</p>
      </div>
    </header>
    <main id="diagnostico" ref="diagnostics" class="frame" tabindex="-1" aria-labelledby="testes">
      <h2 id="testes">Testes locais</h2>
      <section aria-labelledby="audio">
        <h3 id="audio">Microfone e reprodução</h3>
        <p>A gravação dura até três segundos e fica só na memória desta janela. Use uma frase sem dados pessoais.</p>
        <button type="button" :aria-disabled="audioBusy" @click="testAudio">Gravar teste de áudio</button>
        <p role="status">{{ audioStatus }}</p>
        <div v-if="clip">
          <p>Formato gravado: <code>{{ format }}</code></p>
          <audio :src="clip" controls aria-label="Reproduzir gravação de teste"
            @playing="playbackStatus = 'Reproduzindo a gravação…'"
            @ended="playbackStatus = 'Reprodução concluída.'"
            @error="playbackStatus = 'Este ambiente não conseguiu reproduzir a gravação.'"
          />
          <p role="status">{{ playbackStatus }}</p>
        </div>
      </section>
      <section aria-labelledby="tray">
        <h3 id="tray">Bandeja do sistema</h3>
        <p>Confira se o ícone aparece na bandeja do Windows, no painel do Linux ou na barra de menus do macOS.</p>
        <button v-if="desktop" type="button" :aria-disabled="trayBusy" @click="testTray">
          {{ trayVisible ? 'Remover ícone de teste' : 'Mostrar ícone de teste' }}
        </button>
        <p role="status">{{ trayStatus }}</p>
      </section>
      <section aria-labelledby="vault">
        <h3 id="vault">Cofre do sistema</h3>
        <p>Confira o Gerenciador de Credenciais no Windows, o Secret Service no Linux ou o Acesso às Chaves no macOS. O teste não lê nem modifica credenciais.</p>
      </section>
      <button type="button" @click="$emit('back')">Voltar</button>
    </main>
  </div>
</template>
