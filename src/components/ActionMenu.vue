<script lang="ts">
import type { Engine } from '../model'

export interface MenuItem {
  label: string
  icon?: string
  engine?: Engine
  shortcut?: string
  disabled?: boolean
  divider?: boolean
  danger?: boolean
  action: () => void
}
</script>

<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from './AppIcon.vue'
import EngineLogo from './EngineLogo.vue'

const props = defineProps<{ items: MenuItem[]; x: number; y: number }>()
const emit = defineEmits<{ close: [] }>()
const el = ref<HTMLElement>()
const position = ref({ left: props.x + 'px', top: props.y + 'px' })
let opener: HTMLElement | null = null

function buttons() {
  return Array.from(el.value?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])
}

function outside(event: PointerEvent) {
  if (event.target instanceof Element && !el.value?.contains(event.target) &&
      !event.target.closest('[data-menu-trigger]')) emit('close')
}

function key(event: KeyboardEvent) {
  if (event.key === 'Escape' || event.key === 'Tab') {
    event.preventDefault()
    emit('close')
  } else if (['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) {
    event.preventDefault()
    const options = buttons()
    if (!options.length) return
    const current = options.indexOf(document.activeElement as HTMLButtonElement)
    const index = event.key === 'Home' ? 0 : event.key === 'End' ? options.length - 1
      : (current + (event.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length
    options[index]?.focus()
  }
}

async function positionMenu() {
  await nextTick()
  const bounds = el.value?.getBoundingClientRect()
  if (bounds) {
    position.value = {
      left: Math.max(4, Math.min(props.x, window.innerWidth - bounds.width - 4)) + 'px',
      top: Math.max(4, Math.min(props.y, window.innerHeight - bounds.height - 4)) + 'px',
    }
  }
  if (!el.value?.contains(document.activeElement) || document.activeElement === el.value) {
    (buttons()[0] ?? el.value)?.focus()
  }
}

onMounted(() => {
  opener = document.activeElement as HTMLElement
  document.addEventListener('pointerdown', outside)
  void positionMenu()
})
watch(() => props.items, positionMenu)

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', outside)
  if (opener?.isConnected && el.value?.contains(document.activeElement)) opener.focus()
})

function run(item: MenuItem) {
  emit('close')
  item.action()
}
</script>

<template>
  <div ref="el" role="menu" tabindex="-1" class="action-menu" :style="position" @keydown="key">
    <template v-for="(item, index) in items" :key="index">
      <div v-if="item.divider" class="menu-divider" role="separator"></div>
      <button role="menuitem" type="button" :disabled="item.disabled" :class="{ danger: item.danger }" @click="run(item)">
        <span><EngineLogo v-if="item.engine" :engine="item.engine" size="compact" /><AppIcon v-else-if="item.icon" :name="item.icon" /></span>
        <span>{{ item.label }}</span><span v-if="item.shortcut" class="shortcut">{{ item.shortcut }}</span>
      </button>
    </template>
  </div>
</template>
