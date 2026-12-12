<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { useWorkspace } from '../workspace'
import { desktop } from '../desktop'
import { failure } from '../model'
import { batchSize, compareRows, differences, inserts, project, readImport, readTable, type Scope, type Source } from '../data-tools'
import ScopePicker from './ScopePicker.vue'
import AppIcon from './AppIcon.vue'
import AppDialog from './AppDialog.vue'
import DataGrid from './DataGrid.vue'

const props = defineProps<{ mode: string; initial?: string; database?: string }>()
const emit = defineEmits<{ close: []; writing: [active: boolean] }>()
const store = useWorkspace()
const fileMode = props.mode.startsWith('导入')
const compare = props.mode === '表结构与数据比对'
const from = ref<Scope>()
const to = ref<Scope>()
const file = shallowRef<File>()
const error = ref('')
const status = ref('')
const busy = ref(false)
const data = shallowRef<Source>()
const diff = shallowRef<string[][]>()
const rowDiff = shallowRef<string[][]>()
const showData = ref(false)
const mapping = ref<string[]>([])
const mappingKey = computed(()=>JSON.stringify([to.value?.id,to.value?.table,data.value?.columns]))
async function saveMapping() {
  store.preferences.mappings[mappingKey.value] = {columns:[...mapping.value],emptyNull:emptyNull.value}
  await store.flushLibrary()
  status.value = store.libraryError || '映射已保存'
}
const writable = ref<string[]>([])
const emptyNull = ref(false)
const preview = shallowRef<Source>()
const committed = ref(0)
const offset = ref(0)
const shown = computed(() => preview.value && ({
  columns: preview.value.columns,
  rows: preview.value.rows.slice(offset.value, offset.value + batchSize),
}))
const paused = ref(false)
const uncertain = ref(false)
const verified = ref(false)
const writing = ref(false)
const closing = ref(false)
function dismiss() {
  if (busy.value) return
  if (committed.value || uncertain.value) closing.value = true
  else emit('close')
}
function progress(label: string, rows: number) {
  if (paused.value) throw Error('读取已停止，未写入数据')
  status.value = label + ' · ' + rows.toLocaleString() + ' 行'
}
function reset() {
  data.value = diff.value = rowDiff.value = preview.value = undefined
  paused.value = uncertain.value = verified.value = closing.value = false
  committed.value = offset.value = 0
  status.value = error.value = ''
  showData.value = false
}
const page = (s: Scope, label: string) => readTable(
  n => desktop.tablePage(s.id, s.table, n, batchSize), rows => progress(label, rows))
const fields = (s: Scope) => desktop.loadStructure(s.id, s.table)
async function load() {
  const target = to.value, source = from.value
  if (!target || busy.value) return
  reset()
  status.value = '正在读取字段…'
  busy.value = true
  try {
    if (source && JSON.stringify(source) === JSON.stringify(target)) throw Error('源表和目标表相同')
    if (compare && source) {
      diff.value = differences(await fields(source), await fields(target))
      progress('源表', 0)
      const left = await page(source, '源表')
      const right = await page(target, '目标表')
      rowDiff.value = compareRows(left, right)
      status.value = '源表 ' + left.rows.length + ' 行 · 目标表 ' + right.rows.length + ' 行'
      return
    }
    const dest = await desktop.tablePage(target.id, target.table, 1, 100)
    if (!dest.insertable || !dest.editableColumns?.length) throw Error('目标表不支持事务新增')
    writable.value = dest.editableColumns
    let input: Source
    progress('正在读取', 0)
    if (fileMode && file.value) input = await readImport(file.value, rows => progress('文件', rows))
    else if (source) {
      input = await page(source, '源表')
      if (!input.rows.length) throw Error('源表没有记录')
    } else return
    status.value = ''
    mapping.value = input.columns.map(n => writable.value.includes(n) ? n : '')
    data.value = input
    emptyNull.value = false
    const saved = store.preferences.mappings[mappingKey.value]
    if (saved && saved.columns.length===mapping.value.length && saved.columns.every(n=>!n || writable.value.includes(n))) {
      mapping.value = [...saved.columns]
      emptyNull.value = saved.emptyNull
      status.value = '已恢复映射'
    }
  } catch (e) { status.value = ''; error.value = failure(e).message }
  finally { busy.value = paused.value = false }
}
function prepare() {
  offset.value = 0
  error.value = ''
  try { preview.value = project(data.value!, mapping.value, emptyNull.value) }
  catch (e) { error.value = failure(e).message }
}
async function submit() {
  const source = preview.value, target = to.value
  if (busy.value || !source || !target || (uncertain.value && !verified.value)) return
  busy.value = writing.value = true
  paused.value = uncertain.value = verified.value = false
  error.value = ''
  emit('writing', true)
  try {
    while (committed.value < source.rows.length) {
      const start = committed.value
      offset.value = start
      const batch = { columns: source.columns, rows: source.rows.slice(start, start + batchSize) }
      status.value = '已提交 ' + start + ' / ' + source.rows.length + ' 行'
      await desktop.saveRows(target.id, target.table, inserts(batch, source.columns, false))
      committed.value += batch.rows.length
      if (paused.value && committed.value < source.rows.length) {
        offset.value = committed.value
        status.value = '已暂停 · 已提交 ' + committed.value + ' 行'
        return
      }
    }
    reset()
    status.value = '已新增 ' + source.rows.length + ' 行'
  } catch (e) {
    const issue = failure(e)
    uncertain.value = issue.kind !== 'validation'
    const end = Math.min(committed.value + batchSize, source.rows.length)
    status.value = '已确认提交 ' + committed.value + ' 行'
    error.value = '数据行 ' + (committed.value + 1) + '–' + end + ' · ' + issue.message
  } finally {
    busy.value = writing.value = paused.value = false
    emit('writing', false)
  }
}
</script>
<template>
  <AppDialog :title="mode" wide :busy="busy" @dismiss="dismiss">
    <div class="prompt-body">
      <fieldset class="scopes" :disabled="busy || !!preview">
        <label v-if="fileMode">文件（UTF-8 CSV、JSON 或 XLSX 首个工作表）
          <input type="file" accept=".csv,.xlsx,.json" @change="file = ($event.target as HTMLInputElement).files?.[0]; reset()" />
        </label>
        <ScopePicker v-else label="源" :initial="initial" :database="database" @change="from = $event; reset()" />
        <ScopePicker label="目标" :initial="initial" :database="database" @change="to = $event; reset()" />
      </fieldset>
      <template v-if="diff">
        <div class="object-actions">
          <button class="toolbar-button" :aria-pressed="!showData" @click="showData = false">字段差异 {{ diff.length }}</button>
          <button v-if="rowDiff" class="toolbar-button" :aria-pressed="showData" @click="showData = true">记录差异 {{ rowDiff.length }}</button>
        </div>
        <div class="review"><DataGrid :key="String(showData)" label="差异" :data="showData ? { columns: ['主键','差异','字段'], rows: rowDiff! } : { columns: ['字段','源表','目标表'], rows: diff }" /></div>
      </template>
      <template v-if="preview">
        <p>将向 {{ to?.table.name }} 新增 {{ preview.rows.length }} 行，未映射字段使用数据库默认值。</p>
        <div v-if="preview.rows.length > batchSize" class="batch-nav">
          <span class="muted">每批独立提交，暂停或失败不会回滚已提交的批次。</span>
          <span class="spacer"></span>
          <button class="icon-button" aria-label="上一批" title="上一批" :disabled="busy || offset === 0" @click="offset -= batchSize"><AppIcon name="ArrowLeft" /></button>
          <span>第 {{ offset / batchSize + 1 }} / {{ Math.ceil(preview.rows.length / batchSize) }} 批</span>
          <button class="icon-button" aria-label="下一批" title="下一批" :disabled="busy || offset + batchSize >= preview.rows.length" @click="offset += batchSize"><AppIcon name="ArrowRight" /></button>
        </div>
        <div class="review"><DataGrid v-if="shown" label="新增预览" :data="shown" :offset="offset" /></div>
      </template>
      <template v-else-if="data">
        <div class="form-grid mapping">
          <label v-for="(n,i) in data.columns" :key="n">{{ n }} → 目标字段
            <select v-model="mapping[i]"><option value="">忽略</option><option v-for="w in writable" :key="w">{{ w }}</option></select>
          </label>
        </div>
        <label class="index-unique"><input v-model="emptyNull" type="checkbox" />将空字符串转为 NULL</label>
      </template>
      <p role="alert" v-if="error" class="error-text">{{ error }}</p>
      <label v-if="uncertain && !closing" class="index-unique">
        <input v-model="verified" type="checkbox" />已核对目标表，确认失败批次未写入，可以重试
      </label>
      <p v-if="closing" class="error-text">关闭后将丢失续传进度，已写入的数据仍会保留。</p>
      <footer class="dialog-actions">
        <span role="status">{{ status }}</span><span class="spacer"></span>
        <template v-if="closing">
          <button class="button" @click="closing = false">返回</button>
          <button class="button danger" @click="emit('close')">结束任务</button>
        </template>
        <button v-else-if="busy && (!writing || committed + batchSize < (preview?.rows.length ?? 0))" class="button" :disabled="paused" @click="paused = true">
          {{ paused ? '正在停止…' : writing ? '本批完成后暂停' : '停止读取' }}
        </button>
        <template v-else-if="busy"><span>正在提交…</span></template>
        <template v-else-if="preview">
          <button v-if="!committed && !uncertain" class="button" @click="preview = undefined; error = status = ''">返回映射</button>
          <button class="button primary" :disabled="uncertain && !verified" @click="submit">
            {{ uncertain || committed ? '从第 ' + (committed + 1) + ' 行继续' : '确认新增' }}
          </button>
        </template>
        <template v-else-if="data">
          <button class="button" :disabled="!mapping.some(Boolean)" @click="saveMapping"><AppIcon name="Save" />保存映射</button>
          <button class="button primary" @click="prepare">预览 {{ data.rows.length }} 行</button>
        </template>
        <button v-else class="button primary" :disabled="busy || !to || !(fileMode ? file : from)" @click="load">{{ compare ? '开始比对' : '读取字段' }}</button>
      </footer>
    </div>
  </AppDialog>
</template>
<style scoped>
.scopes { border: 0; margin: 0; padding: 0; min-width: 0; }
.scopes > label { margin-bottom: 10px; }
.mapping { max-height: 33vh; overflow: auto; overflow-wrap: anywhere; }
.batch-nav { display: flex; gap: 6px; align-items: center; margin-bottom: 6px; }
.review { height: 32vh; display: flex; flex-direction: column; }
</style>
