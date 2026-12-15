<script setup lang="ts">
defineOptions({ name: 'SacIcon' })
const paths = {
  accounts: 'M3 20V5h12v15M8 20v-4h3v4m4-11h6v11H3M7 9h1m3 0h1m-5 3h1m3 0h1',
  chat: 'M21 11.5a8.4 8.4 0 0 1-8.5 8.5H4l1.3-4A8.5 8.5 0 1 1 21 11.5Z M8 10h8m-8 4h5',
  bell: 'M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9m-8 12a2 2 0 0 0 4 0',
  settings: 'M4 7h16M4 12h16M4 17h16M8 5v4m8 1v4m-6 1v4',
  search: 'M15.2 15.2 20 20M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0Z',
  inbox: 'M3 13 6 5h12l3 8v6H3zm0 0h5l2 3h4l2-3h5',
  check: 'm5 12 4 4L19 6',
  edit: 'm15 5 4 4M4 20l4-1L21 6l-3-3L5 16z',
  trash: 'M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7',
  swap: 'M4 8h16l-4-4M20 16H4l4 4',
  panel: 'M3 5h18v14H3zM15 5v14',
  arrow: 'M20 12H4m6-6-6 6 6 6',
  reply: 'M10 5 3 11l7 6v-4c5 0 8 1 11 6-1-8-4-10-11-10Z',
  read: 'm2 12 4 4L16 6m-6 8 2 2L22 6',
  down: 'M12 4v16m-6-6 6 6 6-6',
  send: 'm3 4 18 8-18 8 4-8zm4 8h14',
  lock: 'M6 10h12v11H6zm2 0V7a4 4 0 0 1 8 0v3m-4 4v3',
  close: 'm6 6 12 12M18 6 6 18',
  mail: 'M3 6h18v12H3zm0 0 9 7 9-7',
  phone: 'M6 3H3c0 10 8 18 18 18v-4l-5-2-2 2c-3-1-6-4-7-7l2-2z',
  clock: 'M22 12A10 10 0 1 1 2 12a10 10 0 0 1 20 0Zm-10-5v6l4 2',
  logout: 'M12 4H4v16h8m-2-8h11m-4-4 4 4-4 4',
  refresh: 'M20 7v5h-5M4 17v-5h5m-5 0a8 8 0 0 1 14-5l2 5M4 12l2 5a8 8 0 0 0 14-5',
}
defineProps<{ name: keyof typeof paths }>()
</script>

<template>
  <svg class="sac-icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path :d="paths[name]" />
  </svg>
</template>
