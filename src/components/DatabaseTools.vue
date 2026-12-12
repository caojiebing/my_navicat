<script setup lang="ts">
import { watch, computed, ref, shallowRef } from 'vue'
import { desktop } from '../desktop'
import { failure } from '../model'
import type { Scope } from '../data-tools'
import { keyDiff, schemaDiff, type Rows } from '../schema-tools'
import { useWorkspace } from '../workspace'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'
import ScopePicker from './ScopePicker.vue'
import DataGrid from './DataGrid.vue'
import RelationMap from './RelationMap.vue'

const props = defineProps<{ mode:string; initial?:string; database?:string }>()
const emit = defineEmits<{ close:[] }>()
const store = useWorkspace()
const compare = props.mode === '数据库结构比对'
const map = props.mode === 'ER 关系图'
const source = ref<Scope>(), target = ref<Scope>()
const rows = shallowRef<Rows>(), links = shallowRef<Rows>([])
const sql = ref(''), error = ref(''), search = ref('')
const waiting = ref(false), busy = ref(false), preview = ref(false)
const engine = (s:Scope) => store.profileIndex.get(s.id)?.engine
const keys = ref(false)
const headings = computed(() => compare ? ['表',keys.value ? '索引 / 约束' : '字段','源定义','目标定义','处理方式'] :
  waiting.value ? ['等待会话','阻塞会话','数据库','等待对象 / 类别','锁模式 / 事件'] :
  ['会话','用户','客户端','数据库','状态','等待 / 活动','持续秒数'])
const filtered = computed(() => {
  const q = search.value.trim().toLowerCase()
  return q ? rows.value?.filter(r => r.some(c => c?.toLowerCase().includes(q))) : rows.value
})
const interval = ref(0)
const activity = computed(() => {
  const sessions = new Set<string>(), active = new Set<string>()
  for (const [id,,,,state] of rows.value ?? []) {
    if (!id) continue
    sessions.add(id)
    if (/^(active|running|runnable|suspended|query|execute)$/i.test(state ?? '')) active.add(id)
  }
  return '会话 ' + sessions.size + ' · 活跃 ' + active.size
})
watch(interval,(seconds,_,cleanup) => {
  if (!seconds) return
  const timer = setInterval(() => {
    if (!busy.value && source.value && !document.hidden) void load(true)
  },seconds*1000)
  cleanup(() => clearInterval(timer))
})
let version = 0
function reset() {
  version++
  rows.value = undefined
  links.value = []
  error.value = sql.value = ''
  busy.value = preview.value = false
}
function choose(s?: Scope) {
  source.value = s
  search.value = ''
  reset()
  if (!compare && s) void load()
}
async function load(auto=false) {
  const from = source.value, to = target.value
  if (!from || (compare && !to)) return
  if (!auto) reset()
  const current = version
  busy.value = true
  try {
    if (compare && to) {
      if (from.id === to.id && from.table.database === to.table.database) throw Error('请选择不同的源库和目标库')
      const dialect = engine(from)
      if (!dialect || dialect !== engine(to)) throw Error('请选择同类型数据库')
      const inspect = async (s:Scope,kind:string) => {
        if (current !== version) throw Error('比对已切换')
        return desktop.inspect(s.id,s.table,kind)
      }
      const readKeys = async (s:Scope) => ({
        keys:await inspect(s,'keys'), links:await inspect(s,'links'), checks:await inspect(s,'checks'),
      })
      const diff = keys.value
        ? keyDiff(await readKeys(from),await readKeys(to),await inspect(to,'columns'),dialect,to.table.database)
        : schemaDiff(await inspect(from,'columns'),await inspect(to,'columns'),dialect,to.table.database)
      if (current !== version) return
      rows.value = diff.rows
      sql.value = diff.sql
    } else if (map) {
      const columns = await desktop.inspect(from.id,from.table,'columns')
      if (current !== version) return
      const data = await desktop.inspect(from.id,from.table,'links')
      if (current !== version) return
      rows.value = columns
      links.value = data
    } else {
      const data = await desktop.inspect(from.id,from.table,waiting.value ? 'waits' : 'sessions')
      if (current === version) { error.value = ''; rows.value = data }
    }
  } catch(e) { if (current === version) error.value = failure(e).message }
  finally { if (current === version) busy.value = false }
}
function open() {
  if (!target.value || !sql.value) return
  store.openQuery({profileId:target.value.id,database:target.value.table.database,sql:sql.value})
  emit('close')
}
</script>
<template>
  <AppDialog :title="mode" wide @dismiss="emit('close')">
    <div class="prompt-body">
      <ScopePicker :label="compare ? '源' : ''" database-only :initial="initial" :database="database" @change="choose" />
      <ScopePicker v-if="compare" label="目标" database-only @change="target=$event; reset()" />
      <div class="object-actions">
        <template v-if="!map && !compare">
          <button v-for="(tab,i) in ['会话','锁等待']" :key="tab" class="toolbar-button" :aria-pressed="waiting === !!i" @click="waiting=!!i; load()">{{ tab }}</button>
        </template>
        <template v-if="compare">
          <button v-for="(label,i) in ['比对字段','比对索引与约束']" :key="label" class="toolbar-button"
            :aria-pressed="!!rows && keys===!!i" :disabled="!source || !target || busy" @click="keys=!!i;load()">{{ label }}</button>
        </template>
        <button v-else class="icon-button" aria-label="刷新" title="刷新" :disabled="busy || !source" @click="load()"><AppIcon name="RefreshCw" /></button>
        <button v-if="compare" class="toolbar-button" :disabled="!sql" :aria-pressed="preview" @click="preview=!preview">{{ preview ? '返回差异' : '预览全部新增 SQL' }}</button>
        <span class="spacer"></span>
        <input v-if="!preview" v-model="search" type="search" :placeholder="map ? '搜索表及相邻表' : '搜索'" aria-label="筛选结果" />
      </div>
      <div class="results">
        <p v-if="error" role="alert" class="error-text">{{ error }}</p>
        <p v-else-if="busy && !rows" role="status">正在读取…</p>
        <template v-else-if="rows">
          <RelationMap v-if="map && source" :scope="JSON.stringify([source.id,source.table.database])" :columns="rows" :links="links" :search="search" />
          <pre v-else-if="preview" class="ddl-preview" tabindex="0">{{ sql }}</pre>
          <DataGrid v-else-if="filtered?.length" :key="String(waiting)" :label="mode" :data="{columns:headings,rows:filtered}" />
          <p v-else class="empty-rows">{{ search ? '没有匹配项' : compare ? '未发现可见差异' : waiting ? '没有可见的锁等待' : '没有其他可见会话' }}</p>
        </template>
      </div>
      <footer v-if="!map && !compare" class="dialog-actions">
        <span v-if="rows && !error">{{ waiting ? '等待关系 ' + rows.length : activity }}</span><span class="spacer"></span>
        <select aria-label="自动刷新" v-model="interval"><option :value="0">手动刷新</option>
          <option v-for="n in [5,15,30,60]" :key="n" :value="n">每 {{ n }} 秒刷新</option></select>
      </footer>
      <footer v-if="preview" class="dialog-actions">
        <span>{{ keys ? '仅新增索引和约束，请核对唯一性与级联规则' : '仅新增可空普通字段' }} · {{ target?.table.database }}</span>
        <span class="spacer"></span><button class="button primary" @click="open">在目标库查询中打开</button>
      </footer>
    </div>
  </AppDialog>
</template>
<style scoped>
.results { display:flex; flex-direction:column; height:44vh; gap:6px; min-width:0; }
.results pre { white-space:pre-wrap; overflow-wrap:anywhere; overflow:auto; margin:0; }
.object-actions input { max-width:200px; }
</style>
