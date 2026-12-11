<script setup lang="ts">
import { ref, watch } from 'vue'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type Field, type Relation } from '../model'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profileId: string; table: Relation; refreshKey: number }>()
const fields = ref<Field[]>([])
const error = ref<Failure>()
const loading = ref(false)
const mode = ref<'columns' | 'ddl'>('columns')
const ddl = ref('')
const ddlLoading = ref(false)
const ddlError = ref<Failure>()
const copied = ref(false)
let request = 0
let ddlRequest = 0
async function refresh() {
  const token = ++request
  loading.value = true
  error.value = undefined
  try {
    const data = await desktop.loadStructure(props.profileId, props.table)
    if (token === request) fields.value = data
  } catch (cause) {
    if (token === request) error.value = failure(cause)
  } finally {
    if (token === request) loading.value = false
  }
}
async function loadDdl() {
  const token = ++ddlRequest
  ddlLoading.value = true
  ddlError.value = undefined
  try {
    const text = await desktop.tableDdl(props.profileId, props.table)
    if (token === ddlRequest) ddl.value = text
  } catch (cause) {
    if (token === ddlRequest) ddlError.value = failure(cause)
  } finally {
    if (token === ddlRequest) ddlLoading.value = false
  }
}
function showDdl() {
  mode.value = 'ddl'
  if (!ddl.value && !ddlLoading.value) void loadDdl()
}
async function copyDdl() {
  try {
    await navigator.clipboard.writeText(ddl.value)
    copied.value = true
  } catch (cause) {
    ddlError.value = failure(cause)
  }
}
function refreshStructure() {
  ddlRequest++
  ddlLoading.value = false
  copied.value = false
  ddl.value = ''
  ddlError.value = undefined
  if (mode.value === 'ddl') void loadDdl()
  void refresh()
}
watch(() => props.refreshKey, refreshStructure, { immediate: true })
</script>

<template>
  <div class="table-data">
    <div class="object-actions">
      <button class="icon-button" type="button" title="刷新结构" aria-label="刷新结构" :disabled="loading || ddlLoading"
        @click="refreshStructure"><AppIcon name="RefreshCw" /></button>
      <button class="toolbar-button" type="button" :aria-pressed="mode === 'columns'" @click="mode = 'columns'">字段</button>
      <button class="toolbar-button" type="button" :aria-pressed="mode === 'ddl'" @click="showDdl">建表 SQL</button>
      <button v-if="mode === 'ddl' && ddl" class="icon-button" type="button" title="复制建表 SQL" aria-label="复制建表 SQL"
        @click="copyDdl"><AppIcon :name="copied ? 'Check' : 'Copy'" /></button>
      <span v-if="mode === 'columns' ? loading : ddlLoading" class="muted" role="status">正在读取表结构</span>
      <span class="spacer"></span>
      <span v-if="fields.length && mode === 'columns'" class="muted row-count">{{ fields.length }} 个字段</span>
    </div>
    <div v-if="mode === 'columns' && error" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" /><span>{{ errorLabel(error) }} · {{ error.message }}</span>
    </div>
    <div v-if="mode === 'ddl' && ddlError" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" /><span>{{ errorLabel(ddlError) }} · {{ ddlError.message }}</span>
    </div>
    <pre v-if="mode === 'ddl'" class="object-scroll ddl-preview" aria-label="建表 SQL" tabindex="0">{{ ddl }}</pre>
    <div v-else class="object-scroll">
      <table v-if="fields.length" class="object-table structure-table" aria-label="表结构">
        <thead><tr><th scope="col">字段</th><th scope="col">字段定义</th><th scope="col">主键顺序</th></tr></thead>
        <tbody>
          <tr v-for="field in fields" :key="field.name">
            <td :title="field.name">{{ field.name }}</td>
            <td :title="field.definition">{{ field.definition }}</td>
            <td>{{ field.primary ?? '—' }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
