<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { failure, type QueryObject } from '../model'
import type { Scope } from '../data-tools'
import { useWorkspace } from '../workspace'

const props = defineProps<{ label: string; databaseOnly?: boolean; views?: boolean; initial?: string; database?: string }>()
const emit = defineEmits<{ change: [scope?: Scope] }>()
const store = useWorkspace()
const profiles = computed(() => store.profiles.filter(p => store.states[p.id] === 'online'))
const id = ref(profiles.value.find(p => p.id === props.initial)?.id || profiles.value[0]?.id || '')
const names = ref<string[]>([])
const db = ref('')
const objects = ref<QueryObject[]>([])
const index = ref(-1)
const error = ref('')
const loading = ref(false)
let token = 0
watch(id, async value => {
  db.value = ''
  names.value = []
  error.value = ''
  if (!value) return
  const current = ++token
  loading.value = true
  try {
    const list = await desktop.catalog(value, { level: 'databases' })
    if (token !== current) return
    names.value = list
    if (props.initial === value && props.database && list.includes(props.database)) db.value = props.database
    else if (list.length === 1) db.value = list[0]
  } catch (e) { if (current === token) error.value = failure(e).message }
  finally { if (current === token) loading.value = false }
}, { immediate: true })
watch(db, async database => {
  index.value = -1
  objects.value = []
  emit('change')
  if (!database) return
  const current = ++token
  error.value = ''
  if (props.databaseOnly) {
    loading.value = false
    const mysql = store.profileIndex.get(id.value)?.engine === 'mysql'
    emit('change', { id: id.value, table: { database, name: '*', schema: mysql ? null : (store.profileIndex.get(id.value)?.engine === 'postgres' ? 'public' : 'dbo') } })
    return
  }
  loading.value = true
  try {
    const list = await desktop.queryObjects(id.value, database)
    if (current === token) objects.value = list.filter(o => props.views || !o.view)
  } catch (e) { if (current === token) error.value = failure(e).message }
  finally { if (current === token) loading.value = false }
}, { flush: 'sync' })
watch(index, i => {
  const item = objects.value[i]
  if (item) emit('change', { id: id.value, table: { database: db.value, schema: item.schema, name: item.name } })
})
</script>
<template>
  <div class="form-grid" :class="{ triple: !databaseOnly }">
    <label>{{ label }}连接<select v-model="id"><option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option></select></label>
    <label>数据库<select v-model="db"><option disabled value="">{{ loading ? '正在读取…' : '选择数据库' }}</option><option v-for="n in names" :key="n">{{ n }}</option></select></label>
    <label v-if="!databaseOnly">{{ label }}表<select v-model="index"><option :value="-1" disabled>{{ loading ? '正在读取…' : '选择表' }}</option><option v-for="(o,i) in objects" :key="i" :value="i">{{ [o.schema,o.name].filter(Boolean).join('.') }}</option></select></label>
  </div>
  <p v-if="error" class="error-text">{{ error }}</p>
</template>
<style scoped>
.triple { grid-template-columns: repeat(3,minmax(0,1fr)); }
</style>
