<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, useTemplateRef, watch } from 'vue'
import Attachments from './Attachments.vue'
import EditorAction from './EditorAction.vue'
import Recorder from './Recorder.vue'
import { cannedResponses, checkFile, upload, type Canned } from './mediaApi'
import Icon from './Icon.vue'
import type { DraftMode, Message } from './model'
defineOptions({ name: 'ChatComposer' })
const props = defineProps<{
  mode: DraftMode; text: string; canReply: boolean; blocked: string; busy: boolean; error: string
  generation?: number; conversationId: number; quote?: Message; missingQuote?: boolean
  submit: (conversationId: number, mode: DraftMode, uploadId?: string, replyTo?: number) => boolean
}>()
const emit = defineEmits<{ mode: [DraftMode]; draft: [string]; cancelQuote: []; accessError: [number, unknown] }>()
const picker = useTemplateRef('picker')
const editor = useTemplateRef('editor')
const file = shallowRef<File>()
const checking = ref(false)
const recording = ref(false)
const sending = shallowRef<AbortController>()
const mediaError = ref('')
const restricted = computed(() => props.mode === 'reply' && !props.canReply)
const locked = computed(() => props.busy || Boolean(props.blocked) || restricted.value)
const disabled = computed(() => locked.value || !!sending.value || checking.value || recording.value)
const quote = computed(() => props.mode === 'reply' && props.canReply && props.quote?.kind !== 'note' ? props.quote : undefined)
defineExpose({
  hasMedia: computed(() => Boolean(file.value || checking.value || recording.value || sending.value)),
  focus: () => editor.value?.focus({ preventScroll: true }),
})
const search = ref('')
const results = shallowRef<Canned[]>()
const searching = ref(false)
const quick = ref(false)
const emoji = ref(false)
const epoch = ref(0)
let disposed = false

function reset() {
  epoch.value++
  sending.value?.abort()
  sending.value = file.value = results.value = undefined
  checking.value = recording.value = quick.value = searching.value = emoji.value = false
  search.value = mediaError.value = ''
}
watch([() => props.generation, () => props.conversationId, () => props.mode, restricted, locked], reset)
onBeforeUnmount(() => { disposed = true; reset() })

function failed(reason: unknown, message: string) {
  if (reason === 'session' || reason === 'forbidden') emit('accessError', props.conversationId, reason)
  mediaError.value = message
}
async function select(files: FileList | File[], recorded = false) {
  if (disposed || disabled.value || !files.length) return
  if (file.value || files.length !== 1) {
    mediaError.value = 'Envie um anexo por vez. Remova a seleção anterior antes de substituir.'
    return
  }
  const selected = files[0]
  const id = epoch.value
  checking.value = true
  try {
    const issue = await checkFile(selected, recorded)
    if (id !== epoch.value) return
    mediaError.value = issue ?? ''
    if (!issue) file.value = selected
  } catch {
    if (id === epoch.value) mediaError.value = 'Não foi possível ler o arquivo.'
  } finally {
    if (id === epoch.value) checking.value = false
  }
}
function picked(event: Event) {
  const source = event.target as HTMLInputElement
  if (source === picker.value && source.files) void select(source.files)
  source.value = ''
}
function paste(event: ClipboardEvent) {
  if (!event.clipboardData?.files.length) return
  event.preventDefault()
  void select(event.clipboardData.files)
}
async function lookup() {
  if (props.generation === undefined || searching.value || disabled.value) return
  const id = epoch.value
  searching.value = true
  mediaError.value = ''
  results.value = undefined
  try {
    const found = await cannedResponses(props.generation, search.value.trim())
    if (id === epoch.value) results.value = found
  } catch (reason) {
    if (id === epoch.value) failed(reason, 'Não foi possível buscar respostas rápidas.')
  } finally {
    if (id === epoch.value) searching.value = false
  }
}
const formats = [
  ['bold', 'Negrito', '*'], ['italic', 'Itálico', '_'], ['strike', 'Tachado', '~'],
  ['code', 'Código inline', '`'], ['mono', 'Monoespaçado', '```'],
  ['list', 'Lista com marcadores', '- '], ['number', 'Lista numerada', '1. '], ['quote', 'Citação', '> '],
] as const

async function format(marker: string) {
  const area = editor.value
  if (!area || disabled.value || composing.value) return
  const { value, selectionStart: start, selectionEnd: end } = area
  let from = start
  let to = end
  if (marker.endsWith(' ')) {
    from = value.slice(0, start).lastIndexOf('\n') + 1
    const limit = end > start && value[end - 1] === '\n' ? end - 1 : end
    const lines = value.slice(from, limit).split('\n')
    const block = lines.map((line, index) => (marker === '1. ' ? `${index + 1}. ` : marker) + line).join('\n')
    area.setRangeText(block, from, limit, 'end')
    to = from + block.length
    if (start === end) from = to
  } else {
    const selected = value.slice(start, end)
    if (selected && marker !== '```') {
      const formatted = selected.replace(/^([ \t]*)(\S(?:.*\S)?)([ \t]*)$/gm, `$1${marker}$2${marker}$3`)
      area.setRangeText(formatted, start, end, 'select')
      from = start + formatted.indexOf(marker) + marker.length
      to = start + formatted.lastIndexOf(marker)
      if (formatted === selected) return
    } else {
      area.setRangeText(marker + selected + marker, start, end, 'select')
      from += marker.length
      to += marker.length
    }
  }
  emit('draft', area.value)
  await nextTick()
  area.focus()
  area.setSelectionRange(from, to)
}
async function insert(value: string) {
  const area = editor.value
  if (!area || disabled.value) return
  const start = area.selectionStart
  emit('draft', props.text.slice(0, start) + value + props.text.slice(area.selectionEnd))
  quick.value = emoji.value = false
  await nextTick()
  area.focus()
  area.setSelectionRange(start + value.length, start + value.length)
}
const composing = ref(false)
const input = computed({ get: () => props.text, set: (value: string) => emit('draft', value) })
async function send() {
  if (composing.value || disabled.value || (!props.text.trim() && !file.value)) return
  const { conversationId, generation, mode, text } = props
  const replyTo = quote.value?.id
  if (!file.value) {
    props.submit(conversationId, mode, undefined, replyTo)
    return
  }
  if (generation === undefined) return
  const controller = new AbortController()
  sending.value = controller
  mediaError.value = ''
  try {
    const accepted = await upload(file.value, generation, conversationId, mode === 'note', controller.signal,
      id => !locked.value && props.text === text && quote.value?.id === replyTo && props.submit(conversationId, mode, id, replyTo))
    if (controller.signal.aborted) return
    if (accepted) reset()
    else mediaError.value = 'Envio interrompido. Confira a mensagem e o destino.'
  } catch (reason) {
    if (!controller.signal.aborted) failed(reason, 'Falha ao preparar o anexo. Revise antes de tentar novamente.')
  } finally {
    if (sending.value === controller) sending.value = undefined
  }
}
function keydown(event: KeyboardEvent) {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing || composing.value || event.keyCode === 229) return
  event.preventDefault()
  if (!event.repeat) void send()
}
</script>

<template>
  <form class="sac-compose" :data-mode="mode" @submit.prevent="send" @dragover.prevent @drop.prevent="select($event.dataTransfer?.files ?? [])" @paste="paste">
    <div class="sac-compose-card">
      <div class="sac-compose-modes" role="group" aria-label="Modo de mensagem">
        <button type="button" :aria-pressed="mode === 'reply'" @click="emit('mode', 'reply')"><Icon name="chat" /> Resposta</button>
        <button type="button" :aria-pressed="mode === 'note'" @click="emit('mode', 'note')"><Icon name="lock" /> Nota privada</button>
      </div>
      <div class="formats" role="group" aria-label="Formatação WhatsApp">
        <template v-for="[icon, label, marker] in formats" :key="icon">
          <span v-if="icon === 'list'" class="divider" />
          <EditorAction :icon="icon" :label="label" :disabled="disabled" @click="format(marker)" />
        </template>
      </div>
      <label class="sac-sr" for="sac-draft">{{ mode === 'note' ? 'Texto da nota privada' : 'Texto da resposta' }}</label>
      <div v-if="quote || missingQuote" class="tools">
        <span v-if="quote">Citando {{ quote.author }}: {{ quote.text.slice(0, 100) || `#${quote.id}` }}</span>
        <span v-else role="status">Citação fora do histórico carregado</span>
        <button type="button" :disabled="!!sending" @click="emit('cancelQuote')">Remover citação</button>
      </div>
      <textarea id="sac-draft" ref="editor" v-model="input" rows="2" :readonly="busy || restricted || !!sending" :placeholder="mode === 'note' ? 'Escreva uma nota para a equipe…' : 'Escreva sua resposta…'" aria-describedby="sac-compose-help" @keydown="keydown" @compositionstart="composing = true" @compositionend="composing = false" @change="composing = false" />
      <div class="sac-compose-foot">
        <div v-if="generation !== undefined" :key="epoch" class="media">
        <input ref="picker" hidden multiple type="file" accept="image/jpeg,image/png,application/pdf" aria-label="Selecionar arquivo" @change="picked" />
        <EditorAction v-if="!file" icon="clip" label="Anexar" :disabled="disabled" @click="picker?.click()" />
        <EditorAction icon="smile" label="Emoji" :disabled="disabled" :aria-expanded="emoji" @click="emoji = !emoji" />
        <Recorder v-if="!file" :disabled="disabled" @busy="recording = $event" @error="mediaError = $event" @clip="select([$event], true)" />
        <Attachments v-if="file" :file="file" :conversation-id="conversationId" />
        <button v-if="file || checking" type="button" @click="reset">{{ sending || checking ? 'Cancelar preparação' : 'Remover anexo' }}</button>
        <EditorAction icon="bolt" label="Respostas rápidas" :disabled="disabled" :aria-expanded="quick" @click="quick = !quick" />
        <div v-if="emoji" class="options">
          <button v-for="symbol in ['🙂', '👍', '🙏', '✅', '❤️']" :key="symbol" type="button" :disabled="disabled" @click="insert(symbol)">{{ symbol }}</button>
        </div>
        <div v-if="quick" class="options">
          <input v-model="search" type="search" aria-label="Buscar respostas rápidas" :disabled="searching || disabled" @keydown.enter.prevent="lookup" />
          <button type="button" :disabled="searching || disabled" @click="lookup">{{ searching ? 'Buscando…' : 'Buscar' }}</button>
          <span v-if="results" role="status">{{ results.length ? 'Insira e revise antes de enviar.' : 'Nenhuma resposta encontrada.' }}</span>
          <button v-for="result in results" :key="result.id" class="option" type="button" :disabled="disabled" @click="insert(result.content)">{{ result.shortCode }} · {{ result.content }}</button>
        </div>
        <span v-if="mediaError" role="alert" class="sac-action-error">{{ mediaError }}</span>
        </div>
        <div id="sac-compose-help" class="sac-compose-help">
          <p v-if="mode === 'note'" class="sac-note-label"><Icon name="lock" /> Visível apenas para a equipe.</p>
          <p v-if="!canReply && mode === 'reply'">Canal fechado para respostas públicas.</p>
          <p v-if="blocked">{{ blocked }}</p>
          <p v-else-if="canReply || mode === 'note'">Enter para enviar<span class="sac-sr"> · Shift + Enter quebra linha</span></p>
        </div>
        <button type="submit" class="sac-button sac-primary" :disabled="disabled || (!text.trim() && !file)">{{ sending ? 'Preparando…' : busy ? 'Enviando…' : mode === 'note' ? 'Salvar nota' : 'Enviar' }}<Icon :name="mode === 'note' ? 'lock' : 'send'" /></button>
      </div>
      <p v-if="error" class="sac-action-error" role="alert">{{ error }}</p>
    </div>
  </form>
</template>

<style scoped>
.sac-compose-card { border-radius: 1rem; box-shadow: 0 3px 8px #183c4209; }
.sac-compose-modes { padding-inline: 1rem; gap: 1.5rem; }
.sac-compose-modes button { min-height: 2.65rem; padding-inline: 0; }
.sac-compose textarea { font-size: .9375rem; padding: .25rem .55rem; margin-block: 0; }
.formats, .media, .tools, .options { display: flex; flex-wrap: wrap; align-items: center; gap: .25rem .5rem; font-size: .8rem; overflow-wrap: anywhere; }
.media, .formats { gap: .2rem; max-width: 100%; }
.formats { padding: .2rem .55rem 0; }
.formats :deep(svg) { width: 1rem; height: 1rem; }
.divider { height: 1rem; width: 1px; background: var(--sac-line); margin-inline: .25rem; }
.sac-compose-help { flex-basis: 7rem; text-align: right; margin-right: .5rem; }
.sac-compose-foot { padding: 0 .75rem .65rem .55rem; }
.tools { padding: 0 .65rem .3rem; }
.tools :deep(button) { min-height: 2rem; background: transparent; border: 1px solid var(--sac-line); color: inherit; border-radius: .4rem; }
.options, .option { flex-basis: 100%; text-align: left; }
.options { max-height: 10rem; overflow: auto; }
.options input { max-width: 100%; }
</style>
