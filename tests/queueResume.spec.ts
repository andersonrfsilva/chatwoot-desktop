import { expect, test } from 'vitest'
import { createApp, h, nextTick, ref } from 'vue'
import ConversationList from '../src/chat/ConversationList.vue'
import type { LoadState } from '../src/chat/model'

test('preserva rolagem durante erro e restauração, mas zera ao trocar a busca', async () => {
  const resume = { queueTop: 240 }
  const state = ref<LoadState>('loading')
  const search = ref('teste')
  const host = document.createElement('div')
  const app = createApp(() => h(ConversationList, {
    generation: 1, resume, onQueueTop: value => { resume.queueTop = value },
    state: state.value, unreadKey: 'queueResume', rows: [], inboxes: [], selected: null,
    query: { search: search.value, filter: 'all', inboxId: null },
    page: { next: true, loading: state.value === 'loading' },
  }))
  app.mount(host)
  try {
    const list = host.querySelector<HTMLElement>('.sac-list')!
    state.value = 'error'
    await nextTick()
    list.dispatchEvent(new Event('scroll'))
    state.value = 'loading'
    await nextTick()
    state.value = 'ready'
    await nextTick()
    expect(list.scrollTop).toBe(240)
    list.scrollTop = 100
    list.dispatchEvent(new Event('scroll'))
    expect(resume.queueTop).toBe(100)
    search.value = 'outra'
    await nextTick()
    expect(list.scrollTop).toBe(0)
    expect(resume.queueTop).toBe(0)
  } finally {
    app.unmount()
  }
})
