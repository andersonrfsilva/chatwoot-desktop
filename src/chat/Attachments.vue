<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import { download, maxBytes, saveAttachment } from './mediaApi'
import type { Attachment } from './model'

defineOptions({ name: 'ChatAttachments' })
const emit = defineEmits<{ accessError: [reason: unknown] }>()
const props = defineProps<{ file?: File; remote?: Attachment; generation?: number; conversationId: number; messageId?: number }>()
const preview = ref('')
const mime = ref('')
const busy = ref<'save' | 'preview'>()
const saved = ref('')
const error = ref('')
let request = 0
function clear() {
  request++
  if (preview.value) URL.revokeObjectURL(preview.value)
  preview.value = error.value = mime.value = saved.value = ''
  busy.value = undefined
}
onBeforeUnmount(clear)
watch(() => [props.generation, props.conversationId, props.messageId, props.remote?.id, props.file], () => {
  clear()
  if (props.file && props.file.type !== 'application/pdf') {
    mime.value = props.file.type
    preview.value = URL.createObjectURL(props.file)
  }
}, { immediate: true })
async function load(save: boolean) {
  const { generation, conversationId, messageId, remote } = props
  if (generation === undefined || !messageId || !remote || busy.value) return
  clear()
  const id = request
  busy.value = save ? 'save' : 'preview'
  try {
    if (save) {
      const name = await saveAttachment(generation, conversationId, messageId, remote.id)
      if (id === request) saved.value = name
      return
    }
    const file = await download(generation, conversationId, messageId, remote.id)
    if (id !== request) return
    if (file.type === 'application/pdf') {
      error.value = 'Use Baixar para consultar o PDF.'
    } else {
      mime.value = file.type
      preview.value = URL.createObjectURL(file)
    }
  } catch (reason) {
    if (id === request && (reason === 'session' || reason === 'forbidden')) emit('accessError', reason)
    if (id === request) error.value = save ? 'Não foi possível salvar o anexo em Downloads.' : 'Anexo indisponível. Confira acesso, formato e limite de 5 MiB.'
  } finally {
    if (id === request) busy.value = undefined
  }
}
</script>

<template>
  <div class="media">
    <span>{{ file?.name ?? remote?.name }} <template v-if="file?.size || remote?.size">· {{ Math.ceil((file?.size ?? remote?.size ?? 0) / 1024) }} KiB</template></span>
    <template v-if="remote">
      <span v-if="(remote.size ?? 0) > maxBytes">Acima de 5 MiB</span>
      <span v-else-if="busy === 'save'" role="status">Salvando em Downloads…</span>
      <button v-else-if="busy || preview" type="button" @click="clear">{{ busy ? 'Cancelar carregamento' : 'Fechar prévia' }}</button>
      <template v-else>
        <button v-if="remote.kind === 'image' || remote.kind === 'audio'" type="button" @click="load(false)">{{ remote.kind === 'audio' ? 'Carregar áudio' : 'Ver imagem' }}</button>
        <button type="button" @click="load(true)">Baixar</button>
      </template>
      <span v-if="saved" role="status">Salvo em Downloads: {{ saved }}</span>
    </template>
    <img v-if="preview && mime.startsWith('image/')" :src="preview" :alt="`Prévia de ${file?.name ?? remote?.name}`" @error="error = 'Não foi possível mostrar a imagem.'" />
    <audio v-else-if="preview" :src="preview" controls preload="metadata" @error="error = 'Áudio incompatível com este sistema.'" />
    <span v-if="error" role="alert">{{ error }}</span>
  </div>
</template>

<style scoped>
.media { display: flex; align-items: center; flex-wrap: wrap; gap: .5rem; font-size: .8rem; overflow-wrap: anywhere; min-width: 0; }
img, audio { max-width: 100%; max-height: 10rem; }
button { background: transparent; color: inherit; text-decoration: underline; border: none; min-height: 2rem; }
</style>
