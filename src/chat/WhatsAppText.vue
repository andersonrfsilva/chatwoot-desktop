<script lang="ts">
import { defineComponent, h, type VNode } from 'vue'

const tags: Record<string, string> = { '*': 'strong', '_': 'em', '~': 's' }
const word = /[\p{L}\p{N}]/u

function renderText(text: string) {
  const nodes: (string | VNode)[] = []
  const open = new Map<string, number>()
  let cursor = 0
  let quote = -1
  function endLine() {
    open.clear()
    if (quote >= 0) nodes.push(h('span', { class: 'wa-quote' }, nodes.splice(quote)))
    quote = -1
  }
  // Consume code before interpreting its contents or any embedded line breaks.
  const tokens = /```([\s\S]+?)```|`([^`\n]+)`|^(?:[-*>]|\d+\.)[ \t]+|[\n*_~]/gm
  for (const match of text.matchAll(tokens)) {
    const [token, mono, code] = match
    const i = match.index
    if (cursor < i) nodes.push(text.slice(cursor, i))
    cursor = i + token.length
    if (mono !== undefined || code !== undefined) {
      nodes.push(h('code', { class: mono === undefined ? 'wa-inline' : 'wa-mono' }, mono ?? code))
    } else if (token === '\n') {
      endLine()
      nodes.push('\n')
    } else if (token.startsWith('>')) {
      quote = nodes.length
    } else if (token.length > 1) {
      nodes.push(h('span', { class: 'wa-marker' }, /^\d/.test(token) ? token : '• '))
    } else {
      const start = open.get(token)
      if (start !== undefined && start + 1 < nodes.length && !/\s/.test(text[i - 1]) && !word.test(text[cursor] ?? '')) {
        const children = nodes.splice(start)
        children.shift()
        nodes.push(h(tags[token], children))
        for (const [marker, pos] of open) if (pos >= start) open.delete(marker)
      } else {
        if (!word.test(text[i - 1] ?? '') && /\S/.test(text[cursor] ?? '')) open.set(token, nodes.length)
        nodes.push(token)
      }
    }
  }
  if (cursor < text.length) nodes.push(text.slice(cursor))
  endLine()
  return h('span', { class: 'wa-text' }, nodes)
}

export default defineComponent({
  name: 'WhatsAppText',
  props: { text: { type: String, required: true } },
  setup(props) { return () => renderText(props.text) },
})
</script>

<style scoped>
.wa-text { white-space: pre-wrap; overflow-wrap: anywhere; }
.wa-inline { padding: .08em .3em; background: #74858b24; border-radius: .25em; }
.wa-mono, .wa-inline { font-family: monospace; }
.wa-quote { border-inline-start: .2em solid var(--sac-muted); padding-inline-start: .55em; }
.wa-marker { font-weight: 650; }
</style>
