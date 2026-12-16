<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, useTemplateRef, watch } from 'vue'
import { closeVideo, download, maxBufferedBytes, maxUploadBytes, openVideo, saveAttachment, transferMiB } from './mediaApi'
import type { Attachment } from './model'

defineOptions({ name: 'ChatAttachments' })
const emit = defineEmits<{ accessError: [reason: unknown] }>()
const props = defineProps<{ file?: File; remote?: Attachment; generation?: number; conversationId: number; messageId?: number }>()
const preview = ref('')
const video = computed(() => props.remote?.kind === 'video')
const oversized = computed(() => (props.remote?.size ?? 0) > maxBufferedBytes)
let stream: number | undefined
const visual = computed(() => props.file?.type.startsWith('image/') || props.remote?.kind === 'image' || video.value)
const tile = useTemplateRef('tile')
const viewer = useTemplateRef('viewer')
const poster = useTemplateRef('poster')
const captured = ref(false)
function capture(event: Event) {
  const player = event.target as HTMLVideoElement
  const canvas = poster.value
  const context = canvas?.getContext('2d')
  if (!canvas || !context || !player.videoWidth) return
  const scale = Math.min(1, 576 / player.videoWidth, 352 / player.videoHeight)
  canvas.width = Math.round(player.videoWidth * scale)
  canvas.height = Math.round(player.videoHeight * scale)
  context.drawImage(player, 0, 0, canvas.width, canvas.height)
  captured.value = true
  player.removeAttribute('src')
  player.load()
}
const zoom = ref(1)
const stage = useTemplateRef<HTMLElement>('stage')
async function setZoom(next: number) {
  const box = stage.value
  const x = box ? (box.scrollLeft + box.clientWidth / 2) / (box.scrollWidth || 1) : .5
  const y = box ? (box.scrollTop + box.clientHeight / 2) / (box.scrollHeight || 1) : .5
  zoom.value = next
  await nextTick()
  if (!box) return
  box.scrollLeft = x * box.scrollWidth - box.clientWidth / 2
  box.scrollTop = y * box.scrollHeight - box.clientHeight / 2
}
const expanded = ref(false)
async function open() {
  expanded.value = true
  await nextTick()
  viewer.value?.showModal()
}
function failed() {
  clear()
  error.value = video.value ? 'Vídeo incompatível com este sistema.' : 'Não foi possível mostrar a imagem.'
}
const busy = ref<'save' | 'preview'>()
const saved = ref('')
const error = ref('')
let request = 0
function clear() {
  request++
  if (stream !== undefined) {
    void closeVideo(stream)
    stream = undefined
  } else if (preview.value) URL.revokeObjectURL(preview.value)
  if (viewer.value?.open) viewer.value.close()
  preview.value = error.value = saved.value = ''
  captured.value = false
  busy.value = undefined
}
onBeforeUnmount(clear)
watch([() => props.generation, () => props.conversationId, () => props.messageId, () => props.remote?.id, () => props.file], () => {
  clear()
  if (props.file && props.file.type !== 'application/pdf') {
    preview.value = URL.createObjectURL(props.file)
  }
}, { immediate: true })
watch([tile, () => props.generation, () => props.conversationId, () => props.messageId, () => props.remote?.id], ([target], _, cleanup) => {
  if (!target || !props.remote) return
  if (typeof IntersectionObserver === 'undefined') return void load(false)
  const observer = new IntersectionObserver(entries => {
    if (!entries.some(entry => entry.isIntersecting)) return
    observer.disconnect()
    void load(false)
  })
  observer.observe(target)
  cleanup(() => observer.disconnect())
}, { flush: 'post' })
async function load(save: boolean) {
  const { generation, conversationId, messageId, remote } = props
  if (generation === undefined || !messageId || !remote || busy.value) return
  error.value = saved.value = ''
  const id = ++request
  busy.value = save ? 'save' : 'preview'
  try {
    if (save) {
      const name = await saveAttachment(generation, conversationId, messageId, remote.id)
      if (id === request) saved.value = name
      return
    }
    if (remote.kind === 'video') {
      try {
        const [rid, url] = await openVideo(generation, conversationId, messageId, remote.id)
        if (id !== request) return void closeVideo(rid)
        stream = rid
        preview.value = url
        return
      } catch (reason) {
        if (id !== request || reason !== 'range' || oversized.value) throw reason
      }
    }
    const file = await download(generation, conversationId, messageId, remote.id, remote.kind)
    if (id === request) preview.value = URL.createObjectURL(file)
  } catch (reason) {
    if (id === request && (reason === 'session' || reason === 'forbidden')) emit('accessError', reason)
    if (id === request) error.value = save ? 'Não foi possível salvar o anexo em Downloads.'
      : reason === 'range' ? 'Servidor sem suporte a reprodução por trechos para este vídeo.'
        : video.value ? 'Vídeo indisponível. Confira o acesso e o formato.' : 'Anexo indisponível. Confira acesso, formato e limite de 5 MiB.'
  } finally {
    if (id === request) busy.value = undefined
  }
}
</script>

<template>
  <div class="attachment">
    <template v-if="visual && (video || !oversized)">
      <button ref="tile" class="tile" type="button" :disabled="!preview && (!remote || !error)"
        :aria-label="preview ? (video ? 'Ampliar vídeo' : 'Ampliar imagem') : undefined" @click="preview ? open() : load(false)">
        <template v-if="preview">
          <template v-if="video">
            <canvas v-show="captured" ref="poster" aria-hidden="true" />
            <video v-if="!captured" :src="stream === undefined ? preview : `${preview}?preview`" muted playsinline preload="auto" @loadeddata="capture" @error="failed" />
          </template>
          <img v-else :src="preview" :alt="`Prévia de ${file?.name ?? remote?.name}`" @error="failed" />
          <span v-if="video" class="play" aria-hidden="true">▶</span>
        </template>
        <template v-else>{{ error ? (remote ? 'Tentar novamente' : 'Prévia indisponível') : 'Carregando prévia…' }}</template>
      </button>
      <dialog ref="viewer" :aria-label="video ? 'Vídeo ampliado' : 'Imagem ampliada'" @keydown.esc.stop @close="expanded = false; zoom = 1">
        <template v-if="expanded">
          <div class="tools">
            <template v-if="!video">
              <button class="sac-button" type="button" aria-label="Reduzir" :disabled="zoom <= 1" @click="setZoom(zoom - .5)">−</button>
              <output>{{ zoom * 100 }}%</output>
              <button class="sac-button" type="button" aria-label="Aumentar" :disabled="zoom >= 5" @click="setZoom(zoom + .5)">+</button>
            </template>
            <button class="sac-button" type="button" autofocus @click="viewer?.close()">Fechar</button>
          </div>
          <div ref="stage" class="stage" tabindex="0">
            <video v-if="video" :src="preview" controls playsinline autoplay @error="failed" />
            <img v-else :src="preview" :alt="file?.name ?? remote?.name" :style="{ width: `${zoom * 100}%`, height: `${zoom * 100}%` }" />
          </div>
        </template>
      </dialog>
    </template>
    <audio v-if="preview && !visual" :src="preview" controls preload="metadata" @error="error = 'Áudio incompatível com este sistema.'" />
    <div class="media">
      <span>{{ file?.name ?? remote?.name }} <template v-if="file?.size || remote?.size">· {{ Math.ceil((file?.size ?? remote?.size ?? 0) / 1024) }} KiB</template></span>
      <template v-if="remote">
        <span v-if="(remote.size ?? 0) > maxUploadBytes">Download limitado a {{ transferMiB }} MiB</span>
        <span v-else-if="busy === 'save'" role="status">Salvando em Downloads…</span>
        <button v-else-if="!visual && (busy || preview)" type="button" @click="clear">{{ busy ? 'Cancelar carregamento' : 'Fechar prévia' }}</button>
        <template v-else>
          <span v-if="oversized && (remote.kind === 'audio' || remote.kind === 'image')">Prévia limitada a 5 MiB</span>
          <button v-else-if="remote.kind === 'audio'" type="button" @click="load(false)">Carregar áudio</button>
          <button type="button" :disabled="!!busy" @click="load(true)">Baixar</button>
        </template>
        <span v-if="saved" role="status">Salvo em Downloads: {{ saved }}</span>
      </template>
      <span v-if="error" role="alert">{{ error }}</span>
    </div>
  </div>
</template>

<style scoped>
.attachment { display: flex; flex-direction: column; align-items: flex-start; gap: .25rem; min-width: 0; max-width: 100%; font-size: .8rem; overflow-wrap: anywhere; }
.media { display: flex; align-items: center; flex-wrap: wrap; gap: .5rem; max-width: 100%; }
audio { max-width: 100%; }
.media > button:not(.tile) { background: transparent; color: inherit; text-decoration: underline; border: none; min-height: 2rem; }
.tile { position: relative; padding: 0; border: 0; border-radius: .5rem; overflow: hidden; background: var(--sac-soft); color: inherit; width: 18rem; max-width: 100%; height: 11rem; }
.tile :is(img, video, canvas), .stage :is(img, video) { display: block; width: 100%; height: 100%; object-fit: contain; }
.play { position: absolute; inset: 0; margin: auto; width: 3rem; height: 3rem; line-height: 3rem; border-radius: 50%; background: #000a; color: white; font-size: 1.25rem; }
dialog[open] { display: grid; grid-template-rows: auto minmax(0, 1fr); width: 100vw; height: 100vh; max-width: none; max-height: none; padding: 0; border: 0; background: #101416; color: white; }
.tools { display: flex; align-items: center; justify-content: flex-end; gap: .5rem; padding: .5rem; background: var(--sac-surface); color: var(--sac-ink); }
.tools output { min-width: 4rem; text-align: center; }
.stage { overflow: auto; min-width: 0; }
.stage img { max-width: none; max-height: none; }
</style>
