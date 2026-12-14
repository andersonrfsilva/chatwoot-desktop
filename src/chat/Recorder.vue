<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'
import { maxBytes } from './mediaApi'

defineOptions({ name: 'ChatRecorder' })
defineProps<{ disabled: boolean }>()
const emit = defineEmits<{ busy: [boolean]; clip: [File]; error: [string] }>()
const state = ref<'idle' | 'waiting' | 'recording' | 'finishing'>('idle')
let current: MediaRecorder | undefined
let request = 0
let timer: ReturnType<typeof setTimeout> | undefined

function cancel() {
  request++
  clearTimeout(timer)
  if (current) {
    current.ondataavailable = current.onstop = current.onerror = null
    if (current.state !== 'inactive') current.stop()
    current.stream.getTracks().forEach(track => track.stop())
    current = undefined
  }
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
  let stream: MediaStream | undefined
  try {
    // WebKitGTK anuncia Ogg/Opus, mas pode produzir MP4/Opus em vez de Ogg.
    const mimeType = typeof MediaRecorder !== 'undefined' &&
      ['audio/mp4', 'audio/webm; codecs=opus', 'audio/webm;codecs=opus', 'audio/ogg;codecs=opus'].find(type => MediaRecorder.isTypeSupported(type))
    if (!mimeType || !navigator.mediaDevices?.getUserMedia) {
      cancel()
      emit('error', 'Gravação em formato compatível indisponível neste sistema.')
      return
    }
    stream = await navigator.mediaDevices.getUserMedia({ audio: true })
    if (id !== request) {
      stream.getTracks().forEach(track => track.stop())
      return
    }
    const recorder = new MediaRecorder(stream, { mimeType })
    current = recorder
    const parts: Blob[] = []
    let size = 0
    recorder.ondataavailable = ({ data }) => {
      size += data.size
      if (size > maxBytes) {
        cancel()
        emit('error', 'O áudio excedeu 5 MiB. Grave um trecho menor.')
      } else if (data.size) parts.push(data)
    }
    recorder.onerror = () => {
      cancel()
      emit('error', 'Falha ao gravar áudio.')
    }
    recorder.onstop = () => {
      cancel()
      const reported = (parts[0]?.type || recorder.mimeType).toLowerCase().replaceAll(' ', '')
      const type = /^audio\/mp4;codecs=mp4a(?:\.40\.2)?$/.test(reported) ? 'audio/mp4' : reported
      const extension = type.startsWith('audio/webm') ? 'webm' : type.startsWith('audio/ogg') ? 'ogg' : 'm4a'
      emit('clip', new File(parts, `gravacao.${extension}`, { type }))
    }
    recorder.start(1000)
    state.value = 'recording'
    timer = setTimeout(finish, 120000)
  } catch (error) {
    if (id !== request) return
    if (!current) stream?.getTracks().forEach(track => track.stop())
    cancel()
    emit('error', error instanceof DOMException && error.name === 'NotAllowedError'
      ? 'Acesso ao microfone negado. Confira as permissões do sistema.' : 'Não foi possível gravar. Verifique o microfone.')
  }
}
</script>

<template>
  <button v-if="state === 'idle'" type="button" :disabled="disabled" @click="record">Gravar áudio</button>
  <template v-else>
    <span role="status">{{ state === 'waiting' ? 'Aguardando microfone…' : state === 'recording' ? 'Gravando (até 2 min)…' : 'Finalizando…' }}</span>
    <button v-if="state === 'recording'" type="button" @click="finish">Parar e revisar</button>
    <button type="button" @click="cancel">Cancelar gravação</button>
  </template>
</template>
