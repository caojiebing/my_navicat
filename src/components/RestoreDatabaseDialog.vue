<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { desktop, type RestoreProgress } from '../desktop'
import { failure, type Profile } from '../model'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profile: Profile; database?: string }>()
const emit = defineEmits<{ close: []; busy: [boolean]; refresh: [Profile, string] }>()
const databases = ref<string[]>([])
const existing = ref(props.database || '')
const create = ref(!props.database)
const newName = ref('')
const target = computed(() => create.value ? newName.value.trim() : existing.value)
const file = ref<[string, string]>()
const picking = ref(false)
const loading = ref(true)
const request = ref('')
const stopping = ref(false)
const error = ref('')
const progress = ref<RestoreProgress>()
const done = ref(false)
const busy = computed(() => !!request.value || picking.value)
const conflict = computed(() => create.value && databases.value.includes(target.value))

onMounted(async () => {
  try {
    databases.value = (await desktop.catalog(props.profile.id, { level: 'databases' }))
      .filter(name => !/^(mysql|sys|information_schema|performance_schema)$/i.test(name))
    if (!databases.value.includes(existing.value)) {
      existing.value = databases.value[0] || ''
      create.value = true
    }
  } catch (cause) {
    create.value = true
    error.value = failure(cause).message
  } finally { loading.value = false }
})

async function pick() {
  picking.value = true
  try {
    const selected = await desktop.pickRestoreFile()
    if (selected) {
      file.value = selected
      error.value = ''
    }
  } catch (cause) { error.value = failure(cause).message }
  finally { picking.value = false }
}

async function start() {
  if (loading.value || busy.value || done.value || !file.value || !target.value || conflict.value) return
  const id = crypto.randomUUID()
  request.value = id
  emit('busy', true)
  stopping.value = false
  error.value = ''
  progress.value = undefined
  try {
    progress.value = await desktop.restoreDatabase(props.profile.id, id, file.value[0], target.value, create.value, update => {
      if (request.value === id) progress.value = update
    })
    done.value = true
  } catch (cause) {
    const reason = failure(cause)
    error.value = reason.kind === 'cancelled' ? '已停止导入' : reason.message
  } finally {
    request.value = ''
    emit('busy', false)
    if (progress.value && !progress.value.checking) emit('refresh', props.profile, target.value)
  }
}

async function stop() {
  stopping.value = true
  try { await desktop.cancel(request.value) }
  catch (cause) { stopping.value = false; error.value = failure(cause).message }
}
</script>

<template>
  <AppDialog title="导入数据库" compact :busy="busy" @dismiss="!busy && emit('close')">
    <form class="prompt-body" @submit.prevent="start">
      <p>{{ profile.name }} · MySQL</p>
      <template v-if="!request && !done">
        <div class="form-grid name-row" @input="error = ''">
          <label>目标数据库
            <input v-if="create" v-model="newName" maxlength="64" placeholder="新数据库名称" required />
            <select v-else v-model="existing" :disabled="loading" required>
              <option v-for="name in databases" :key="name" :value="name">{{ name }}</option>
            </select>
          </label>
          <label class="copy-option"><input v-model="create" type="checkbox" :disabled="!databases.length" />新建数据库</label>
        </div>
        <button type="button" class="button file-picker" :disabled="picking" :title="file?.[1]" @click="pick">
          <AppIcon name="FolderOpen" /><span>{{ file?.[1].split(/[\\/]/).pop() || '选择 DataPilot 整库 SQL 文件' }}</span>
        </button>
        <p class="muted">仅导入可信文件。同名表会阻止导入，停止或失败后可能保留已写入的数据。</p>
        <p v-if="conflict" class="error-text" role="alert">数据库已存在，请换一个名称。</p>
      </template>
      <template v-else>
        <p role="status">{{ done ? '导入完成' : stopping ? '正在停止' : !progress || progress.checking ? '正在检查文件和目标库' : '正在导入' }} · {{ target }}</p>
        <progress class="export-progress" aria-label="导入进度" :value="progress?.percent" max="100" />
        <p v-if="progress && !progress.checking">{{ progress.tables }} 张表 · {{ progress.rows.toLocaleString() }} 行 {{ done ? '' : progress.table }}</p>
        <p v-if="!done" class="muted">停止后可能保留已写入的数据。</p>
      </template>
      <p v-if="error" class="error-text" role="alert">{{ error }}</p>
      <footer class="dialog-actions">
        <span class="spacer"></span>
        <button v-if="request" type="button" class="button" :disabled="stopping" @click="stop">停止导入</button>
        <template v-else>
          <button type="button" class="button" :disabled="busy" @click="emit('close')">关闭</button>
          <button v-if="!done" type="submit" class="button primary" :disabled="loading || busy || !file || !target || conflict">开始导入</button>
        </template>
      </footer>
    </form>
  </AppDialog>
</template>

<style scoped>
.file-picker { max-width: 100%; margin: 12px 0; }
.file-picker span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
