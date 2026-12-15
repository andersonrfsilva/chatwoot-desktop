import { createApp, h, nextTick, reactive, type App } from 'vue'
import { afterEach, expect, it, vi } from 'vitest'
import Composer from '../src/chat/Composer.vue'
import WhatsAppText from '../src/chat/WhatsAppText.vue'

let app: App
afterEach(() => {
  app.unmount()
  document.body.replaceChildren()
})

it('renderiza estilos aninhados, listas e citação sem interpretar HTML ou conteúdo de código', () => {
  const text = '- *_um_*\n* ~dois~\n3. `*três*`\n> <img src=x>\n```a\n- _b_```'
  app = createApp(WhatsAppText, { text })
  app.mount(document.body)
  expect(document.body.textContent).toBe('• um\n• dois\n3. *três*\n<img src=x>\na\n- _b_')
  expect(document.querySelector('img')).toBeNull()
  expect(document.querySelector('strong em')?.textContent).toBe('um')
  expect(document.querySelector('s')?.textContent).toBe('dois')
  expect(document.querySelector('.wa-quote')?.textContent).toBe('<img src=x>')
  expect(Array.from(document.querySelectorAll('code'), node => node.textContent)).toEqual(['*três*', 'a\n- _b_'])
})

it('mantém nomes, operações e delimitadores incompletos literais', () => {
  const text = 'campo_de_teste 2 * 5 * 7 ~aberto `fim'
  app = createApp(WhatsAppText, { text })
  app.mount(document.body)
  expect(document.body.textContent).toBe(text)
})

it('formata a seleção sem enviar e mantém Enter e Shift+Enter na nota privada', async () => {
  const submit = vi.fn(() => true)
  const props = reactive({ mode: 'note' as const, conversationId: 3, text: 'um\ndois\nfim', canReply: false,
    busy: false, blocked: '', error: '', submit, onDraft: (value: string) => { props.text = value } })
  app = createApp({ render: () => h(Composer, props) })
  app.mount(document.body)
  const area = document.querySelector('textarea')!
  area.setSelectionRange(0, 8)
  document.querySelector<HTMLButtonElement>('[title="Lista numerada"]')!.click()
  await nextTick()
  expect(props.text).toBe('1. um\n2. dois\nfim')
  area.setSelectionRange(3, 5)
  document.querySelector<HTMLButtonElement>('[title="Negrito"]')!.click()
  await nextTick()
  expect(props.text).toBe('1. *um*\n2. dois\nfim')
  expect(area.value.slice(area.selectionStart, area.selectionEnd)).toBe('um')
  area.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: true }))
  expect(submit).not.toHaveBeenCalled()
  area.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))
  expect(submit).toHaveBeenCalledWith(3, 'note', undefined, undefined)
})
