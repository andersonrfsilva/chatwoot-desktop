<script setup lang="ts">
const paths = {
  bold: 'M6 4h8a4 4 0 0 1 0 8H6zm0 8h9a4 4 0 0 1 0 8H6z',
  italic: 'M10 4h10M4 20h10M15 4 9 20',
  strike: 'M18 6c-2-4-12-3-12 1 0 2 2 3 4 4m5 2c7 3 1 10-9 5M3 12h18',
  code: 'm8 6-6 6 6 6m8-12 6 6-6 6',
  mono: 'M4 8V5h16v3M12 5v14M8 19h8',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.5M3 12h.5M3 18h.5',
  number: 'M10 7h11M10 17h11M3 5l2-1v6m-2 0h4m-4 5c0-2 4-2 4 0 0 1-4 4-4 5h4',
  quote: 'M4 6h6v7l-4 5H4l3-6H4zm11 0h6v7l-4 5h-2l3-6h-3z',
  clip: 'M21 11 12 20a6 6 0 0 1-8.5-8.5L12 3a4 4 0 0 1 5.7 5.7L9 17.4a2 2 0 0 1-2.8-2.8l8-8',
  smile: 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0M8 14q4 6 8 0M9 9h.1M15 9h.1',
  mic: 'M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0zM5 10v2a7 7 0 0 0 14 0v-2M12 19v3',
  bolt: 'M14 2 3 14h8l-1 8 11-13h-8z',
}
defineProps<{ icon: keyof typeof paths; label: string }>()
</script>

<template>
  <button type="button" :title="label" @mousedown.prevent>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path :d="paths[icon]" /></svg>
    <span class="sac-sr">{{ label }}</span>
  </button>
</template>

<style scoped>
button { display: inline-grid; place-items: center; width: 2rem; height: 2rem; border: 0; border-radius: .45rem; background: transparent; color: var(--sac-muted); padding: 0; }
button:enabled:hover, button[aria-expanded=true] { background: var(--sac-bg); color: var(--sac-accent); }
svg { width: 1.125rem; height: 1.125rem; }
</style>
