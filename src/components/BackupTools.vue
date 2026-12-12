<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useWorkspace } from '../workspace'
import { failure } from '../model'
import { desktop } from '../desktop'
import { tasks, runningBackup, backup, nativeCommand } from '../backup'
import type { Scope } from '../data-tools'
import AppDialog from './AppDialog.vue'
import ScopePicker from './ScopePicker.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ initial?: string; database?: string }>()
const emit = defineEmits<{ close: [] }>()
const store = useWorkspace()
const scope = ref<Scope>()
const profile = computed(() => store.profileIndex.get(scope.value?.id ?? ''))
const time = ref('18:00')
const mode = ref('daily')
const path = ref('')
const command = ref('')
const error = ref('')
const note = ref('')
const busy = ref(false)
watch([scope, mode, path], () => { command.value = error.value = note.value = '' })
async function prepare() {
  const current = scope.value, p = profile.value
  if (!current || !p) return
  busy.value = true
  error.value = ''
  try {
    const database = current.table.database
    if (mode.value === 'daily') {
      if (tasks.value.some(t => t.id === current.id && t.database === database && t.time === time.value)) throw Error('已有相同时间的任务')
      tasks.value.push({ id: current.id, database, time: time.value })
      await store.flushLibrary()
      note.value = store.libraryError ? '计划仅在当前会话有效' : '已添加计划'
    } else if (p.engine === 'sqlServer') {
      command.value = await desktop.designSql(current.id,current.table,{ kind: mode.value,name: database,value: path.value })
    } else command.value = nativeCommand(p,database,path.value,mode.value === 'restore')
  } catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
}
async function useCommand() {
  if (profile.value?.engine === 'sqlServer') {
    store.openQuery({ profileId: scope.value!.id, database: 'master', sql: command.value })
    emit('close')
  } else {
    try { await navigator.clipboard.writeText(command.value); note.value = '已复制 PowerShell 命令' }
    catch (e) { error.value = failure(e).message }
  }
}
</script>
<template>
  <AppDialog title="备份与恢复" wide :busy="busy" @dismiss="!busy && emit('close')">
    <form class="prompt-body" @submit.prevent="prepare">
      <fieldset :disabled="busy">
        <ScopePicker label="" database-only :initial="props.initial" :database="props.database" @change="scope = $event" />
        <div class="form-grid">
          <label>操作<select v-model="mode"><option value="daily">每日逻辑备份</option><option value="backup">原生备份命令</option><option value="restore">原生恢复命令</option></select></label>
          <label v-if="mode === 'daily'">本地时间<input type="time" v-model="time" required /></label>
          <label v-else>{{ profile?.engine === 'sqlServer' ? '数据库服务器路径' : '本地文件路径' }}<input v-model="path" required /></label>
        </div>
      </fieldset>
      <template v-if="mode === 'daily'">
        <p>仅在程序运行且连接在线时执行。SQL 文件保存在工作区 backups 目录，包含明文数据。</p>
        <button v-if="runningBackup" type="button" class="button" @click="desktop.cancel(runningBackup).catch(e => error = failure(e).message)">停止备份</button>
        <div v-if="tasks.length" class="object-scroll">
          <table class="object-table"><thead><tr><th>连接 / 数据库</th><th>每日</th><th>上次结果</th><th>操作</th></tr></thead>
            <tbody><tr v-for="(task,i) in tasks" :key="i">
              <td>{{ store.profileIndex.get(task.id)?.name }} / {{ task.database }}</td><td>{{ task.time }}</td>
              <td :title="task.status || task.last" style="max-width:260px">{{ task.status || (task.last ? '上次尝试 · ' + task.last : '待执行') }}</td>
              <td><button class="icon-button" type="button" title="立即备份" :disabled="!!runningBackup" @click="backup(task)"><AppIcon name="Play" /></button>
              <button class="icon-button" type="button" title="取消计划" :disabled="!!runningBackup" @click="tasks.splice(i,1)"><AppIcon name="X" /></button></td>
            </tr></tbody>
          </table>
        </div>
      </template>
      <p v-else-if="mode === 'restore'" class="error-text">恢复可能修改已有数据。仅使用可信文件，并核对目标库及已有备份。</p>
      <pre v-if="command" class="ddl-preview design-preview">{{ command }}</pre>
      <p v-if="error" role="alert" class="error-text">{{ error }}</p>
      <footer class="dialog-actions"><span role="status">{{ note }}</span><span class="spacer"></span>
        <button v-if="command" class="button primary" type="button" @click="useCommand">{{ profile?.engine === 'sqlServer' ? '在查询中打开' : '复制 PowerShell 命令' }}</button>
        <button v-else class="button primary" :disabled="busy || !scope">{{ mode === 'daily' ? '添加计划' : '预览命令' }}</button>
      </footer>
    </form>
  </AppDialog>
</template>
<style scoped>
fieldset { border: 0; padding: 0; margin: 0; min-width: 0; }
.object-scroll { max-height: 32vh; }
</style>
