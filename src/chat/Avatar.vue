<script lang="ts">
import { invoke } from '@tauri-apps/api/core'

// Share a thumbnail among the queue, header and contact panel while mounted.
const photos = new Map<string, { users: number; photo: Promise<Blob> }>()

async function download(generation: number, avatar: string) {
  const data = await invoke<ArrayBuffer>('download_avatar', { generation, avatar })
  return new Blob([data], { type: new Uint8Array(data)[0] === 0x89 ? 'image/png' : 'image/jpeg' })
}
</script>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { initials } from './model'

defineOptions({ name: 'ChatAvatar' })

const props = defineProps<{ name: string; tone: number; avatar?: string; generation: number }>()
const src = ref('')

watch([() => props.generation, () => props.avatar], async ([generation, avatar], _, cleanup) => {
  src.value = ''
  if (!avatar) return
  const key = `${generation}:${avatar}`
  const entry = photos.get(key) ?? { users: 0, photo: download(generation, avatar) }
  if (entry.users === 0) photos.set(key, entry)
  entry.users++
  let active = true
  let url = ''
  cleanup(() => {
    active = false
    if (--entry.users === 0) photos.delete(key)
    if (url) URL.revokeObjectURL(url)
  })
  try {
    const blob = await entry.photo
    if (active) {
      url = URL.createObjectURL(blob)
      src.value = url
    }
  } catch {
    // A missing or expired photo must not interrupt the conversation.
  }
}, { immediate: true })
</script>

<template>
  <span class="sac-avatar" :data-tone="tone" aria-hidden="true">
    <img v-if="src" :key="src" :src="src" alt="" @error="src = ''" />
    <template v-else>{{ initials(name) }}</template>
  </span>
</template>

<style scoped>
.sac-avatar img { width: 100%; height: 100%; object-fit: cover; border-radius: inherit; }
</style>
