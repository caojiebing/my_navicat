<script setup lang="ts">
import { ref, watch } from 'vue'
import { desktop } from '../desktop'
import { failure, type Relation } from '../model'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profileId: string; view: Relation; refreshKey: number }>()
const emit = defineEmits<{ query: [] }>()
const definition = ref('')
const loading = ref(false)
const copied = ref(false)
const error = ref('')
let generation = 0

async function refresh() {
  const request = ++generation
  loading.value = true
  copied.value = false
  error.value = ''
  definition.value = ''
  try {
    const text = await desktop.viewDefinition(props.profileId, props.view)
    if (request === generation) definition.value = text
  } catch (cause) {
    if (request === generation) error.value = failure(cause).message
  } finally {
    if (request === generation) loading.value = false
  }
}

async function copy() {
  try {
    await navigator.clipboard.writeText(definition.value)
    copied.value = true
  } catch (cause) {
    error.value = failure(cause).message
  }
}

watch(() => props.refreshKey, refresh, { immediate: true })
</script>

<template>
  <div class="table-data">
    <div class="object-actions">
      <button class="toolbar-button" type="button" @click="emit('query')"><AppIcon name="Terminal" />在查询页打开</button>
      <button class="icon-button" type="button" title="刷新视图定义" aria-label="刷新视图定义"
        :disabled="loading" @click="refresh"><AppIcon name="RefreshCw" /></button>
      <button class="icon-button" type="button" title="复制视图定义" aria-label="复制视图定义"
        :disabled="!definition" @click="copy"><AppIcon :name="copied ? 'Check' : 'Copy'" /></button>
      <span v-if="loading" class="muted" role="status">正在读取视图定义</span>
    </div>
    <div v-if="error" class="inline-error" role="alert"><AppIcon name="CircleAlert" />{{ error }}</div>
    <pre v-if="definition" class="object-scroll ddl-preview" aria-label="视图定义" tabindex="0">{{ definition }}</pre>
  </div>
</template>
