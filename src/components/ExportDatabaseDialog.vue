<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { failure, type ExportTarget, type Profile } from '../model'
import AppDialog from './AppDialog.vue'

const props = defineProps<{ backup: boolean; profiles: Profile[]; initialId?: string; initialDatabase?: string }>()
const emit = defineEmits<{ close: []; export: [scope: { id: string; target: ExportTarget }] }>()
const profileId = ref(props.profiles.find(item => item.id === props.initialId)?.id || props.profiles[0]?.id || '')
const database = ref(props.initialDatabase || '')
const names = ref<string[]>([])
const busy = ref(false)
const error = ref('')
const current = computed(() => props.profiles.find(item => item.id === profileId.value))
let generation = 0

watch(profileId, async id => {
  const token = ++generation
  names.value = []
  busy.value = !!id
  error.value = ''
  if (!id) return
  try {
    const options = await desktop.catalog(id, { level: 'databases' })
    if (generation !== token) return
    names.value = options
    const preferred = current.value?.database
    if (!options.includes(database.value)) database.value = preferred && options.includes(preferred) ? preferred : ''
  } catch (cause) {
    if (generation === token) error.value = failure(cause).message
  } finally {
    if (generation === token) busy.value = false
  }
}, { immediate: true })

function confirm() {
  if (busy.value || !names.value.includes(database.value)) return
  emit('export', { id: profileId.value, target: { database: database.value, table: null } })
}
</script>

<template>
  <AppDialog :title="backup ? '备份数据库' : '导出数据库'" compact @dismiss="emit('close')">
    <form class="prompt-body" @submit.prevent="confirm">
      <p v-if="!profiles.length">请先打开一个数据库连接。</p>
      <div v-else class="form-grid">
        <label>连接
          <select v-model="profileId" @change="database = ''">
            <option v-for="item in profiles" :key="item.id" :value="item.id">{{ item.name }}</option>
          </select>
        </label>
        <label>数据库
          <select v-model="database" :disabled="busy" required>
            <option value="" disabled>{{ busy ? '正在加载…' : '选择数据库' }}</option>
            <option v-for="name in names" :key="name">{{ name }}</option>
          </select>
        </label>
      </div>
      <p v-if="backup && profiles.length" class="muted">保存用户表结构和数据为 SQL 文件。</p>
      <p v-if="error" class="error-text" role="alert">{{ error }}</p>
      <footer class="dialog-actions">
        <span class="spacer"></span>
        <button class="button" type="button" @click="emit('close')">关闭</button>
        <button class="button primary" type="submit" :disabled="busy || !names.includes(database)">选择保存位置</button>
      </footer>
    </form>
  </AppDialog>
</template>
