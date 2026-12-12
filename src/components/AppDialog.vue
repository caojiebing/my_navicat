<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from './AppIcon.vue'

defineProps<{ title: string; compact?: boolean; wide?: boolean; busy?: boolean }>()
const emit = defineEmits<{ dismiss: [] }>()
const dialog = ref<HTMLDialogElement>()
let previous: HTMLElement | null = null

onMounted(() => {
  previous = document.activeElement as HTMLElement
  if (dialog.value?.showModal) dialog.value.showModal()
  else dialog.value?.setAttribute('open', '')
})
onBeforeUnmount(() => {
  dialog.value?.close?.()
  if (previous?.isConnected) previous.focus()
})
</script>

<template>
  <dialog ref="dialog" class="dialog" :class="{ compact, wide }" :aria-label="title"
    @cancel.prevent="emit('dismiss')">
    <header class="dialog-head">
      <strong>{{ title }}</strong>
      <button class="icon-button" type="button" title="关闭" aria-label="关闭" :disabled="busy"
        @click="emit('dismiss')"><AppIcon name="X" /></button>
    </header>
    <slot />
  </dialog>
</template>
