<script setup lang="ts">
import { engines, type Engine } from '../model'

defineProps<{ engine: Engine; size?: 'normal' | 'small' | 'compact'; labeled?: boolean }>()
</script>

<template>
  <img class="engine-logo" :class="[engine, size ?? 'normal']"
    :src="engines[engine].logo" :alt="labeled ? engines[engine].name : ''"
    :title="labeled ? engines[engine].name : undefined" draggable="false" />
</template>
