<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'
import EditorAction from './EditorAction.vue'
import { maxUploadBytes, transferMiB } from './mediaApi'

defineOptions({ name: 'ChatRecorder' })
defineProps<{ disabled: boolean }>()
const emit = defineEmits<{ busy: [boolean]; clip: [File]; error: [string] }>()
const state = ref<'idle' | 'waiting' | 'recording' | 'finishing'>('idle')
let current: MediaRecorder | undefined
let request = 0
let timer: ReturnType<typeof setTimeout> | undefined
let tick: ReturnType<typeof setInterval> | undefined
const seconds = ref(0)
let microphone: MediaStream | undefined
let context: AudioContext | undefined

function cancel() {
  request++
  clearTimeout(timer)
  clearInterval(tick)
  seconds.value = 0
  if (current) {
    current.ondataavailable = current.onstop = current.onerror = null
    if (current.state !== 'inactive') current.stop()
    if (current.stream !== microphone) current.stream.getTracks().forEach(track => track.stop())
    current = undefined
  }
  microphone?.getTracks().forEach(track => track.stop())
  microphone = undefined
  void context?.close()
  context = undefined
  state.value = 'idle'
  emit('busy', false)
}
onBeforeUnmount(cancel)

function finish() {
  if (current?.state === 'recording') {
    state.value = 'finishing'
    current.stop()
  }
}
async function record() {
  const id = ++request
  state.value = 'waiting'
  emit('busy', true)
  emit('error', '')
  try {
    // WebKitGTK anuncia Ogg/Opus, mas pode produzir MP4/Opus em vez de Ogg.
    const mimeType = typeof MediaRecorder !== 'undefined' &&
      ['audio/mp4', 'audio/webm; codecs=opus', 'audio/webm;codecs=opus', 'audio/ogg;codecs=opus'].find(type => MediaRecorder.isTypeSupported(type))
    if (!mimeType || !navigator.mediaDevices?.getUserMedia) {
      cancel()
      emit('error', 'Gravação em formato compatível indisponível neste sistema.')
      return
    }
    let stream = await navigator.mediaDevices.getUserMedia({ audio: true })
    if (id !== request) {
      stream.getTracks().forEach(track => track.stop())
      return
    }
    microphone = stream
    if (navigator.platform?.startsWith('Linux') && mimeType === 'audio/mp4') {
      // WebKitGTK can encode zero bytes from a direct PipeWire track.
      context = new AudioContext({ sampleRate: 44100 })
      const output = context.createMediaStreamDestination()
      context.createMediaStreamSource(stream).connect(output)
      await context.resume()
      if (id !== request) return
      stream = output.stream
    }
    const recorder = new MediaRecorder(stream, { mimeType })
    current = recorder
    const parts: Blob[] = []
    let size = 0
    recorder.ondataavailable = ({ data }) => {
      size += data.size
      if (size > maxUploadBytes) {
        cancel()
        emit('error', `O áudio excedeu ${transferMiB} MiB. Grave um trecho menor.`)
      } else if (data.size) parts.push(data)
    }
    recorder.onerror = () => {
      cancel()
      emit('error', 'Falha ao gravar áudio.')
    }
    recorder.onstop = () => {
      cancel()
      if (!size) {
        emit('error', 'O microfone não capturou áudio. Confira a entrada de som e grave novamente.')
        return
      }
      const reported = (parts[0]?.type || recorder.mimeType).toLowerCase().replaceAll(' ', '')
      const type = /^audio\/mp4;codecs=mp4a(?:\.40\.2)?$/.test(reported) ? 'audio/mp4' : reported
      const extension = type.startsWith('audio/webm') ? 'webm' : type.startsWith('audio/ogg') ? 'ogg' : 'm4a'
      emit('clip', new File(parts, `gravacao.${extension}`, { type }))
    }
    recorder.start(1000)
    state.value = 'recording'
    const started = performance.now()
    tick = setInterval(() => { seconds.value = Math.floor((performance.now() - started) / 1000) }, 1000)
    timer = setTimeout(finish, 120000)
  } catch (error) {
    if (id !== request) return
    cancel()
    emit('error', error instanceof DOMException && error.name === 'NotAllowedError'
      ? 'Acesso ao microfone negado. Confira as permissões do sistema.' : 'Não foi possível gravar. Verifique o microfone.')
  }
}
</script>

<template>
  <EditorAction v-if="state === 'idle'" icon="mic" label="Gravar áudio" :disabled="disabled" @click="record" />
  <template v-else>
    <span role="status">{{ state === 'waiting' ? 'Aguardando microfone…' : state === 'recording' ? 'Gravando' : 'Finalizando…' }}</span>
    <template v-if="state === 'recording'">
      <span role="timer">{{ String(Math.floor(seconds / 60)).padStart(2, '0') }}:{{ String(seconds % 60).padStart(2, '0') }} / 02:00</span>
      <button type="button" :disabled="!seconds" @click="finish">Parar e revisar</button>
    </template>
    <button type="button" @click="cancel">Cancelar gravação</button>
  </template>
</template>

<style scoped>
[role="timer"] { font-variant-numeric: tabular-nums; white-space: nowrap; }
</style>
