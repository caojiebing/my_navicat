<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { desktop } from '../desktop'
import type { Scope } from '../data-tools'
import { failure, type QueryObject, type Relation } from '../model'
import { condition, emptyQuery, joinFields, removeOutput, removeTable, type Condition, type VisualQuery } from '../visual-query'
import { useWorkspace } from '../workspace'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'
import ScopePicker from './ScopePicker.vue'

const props = defineProps<{ initial?: string; database?: string; startId?: string }>()
let startId = props.startId
const emit = defineEmits<{ close: [] }>()
const store = useWorkspace()
const scope = ref<Scope>()
const objects = ref<QueryObject[]>([])
const columns = ref<string[][]>([])
const q = ref(emptyQuery())
const section = ref('表与关联')
const drag = ref('')
const id = ref('')
const name = ref('')
const sql = ref('')
const error = ref('')
const loadError = ref('')
const notice = ref('')
const compiling = ref(false)
const loading = ref(false)
const saving = ref(false)
let generation = 0
const designs = computed(() => store.savedQueries.filter(item => item.design &&
  item.profileId === scope.value?.id && item.database === scope.value.table.database))
const sources = computed(() => designs.value.filter(d => d.id !== id.value && d.design?.outputs.length &&
  !d.design.unions?.length && ![...d.design.filters,...d.design.having].some(c => c.source)))
function snapshot(key: string) {
  const item = sources.value.find(d => d.id === key)
  if (!item?.design) return
  const design: VisualQuery = JSON.parse(JSON.stringify(item.design))
  design.orders = []
  return { name:item.name, design }
}
function addUnion(select: HTMLSelectElement) {
  const item = snapshot(select.value)
  select.value = ''
  if (item) (q.value.unions ??= []).push({ ...item, all:true })
}
function setSource(c: Condition, key: string) {
  const item = snapshot(key)
  c.source = item?.design
  c.sourceName = item?.name
}
const label = (t: QueryObject | Relation) => [t.schema,t.name].filter(Boolean).join('.')
const fields = computed(() => columns.value.flatMap((list,i) => list.map(n =>
  ({ key: i + '.' + n, label: 't' + (i+1) + '.' + n, table: i }))))
const fieldNames = computed(() => new Map(fields.value.map(f => [f.key,f.label])))
const outputs = computed(() => q.value.outputs.map((o,i) => {
  const text = fieldNames.value.get(o.field) || '字段不存在'
  return { key: String(i), label: o.aggregate ? o.aggregate + '(' + text + ')' : text }
}))
const grouped = computed(() => q.value.grouped || q.value.outputs.some(o => o.aggregate))
const orderOptions = computed(() => outputs.value.length ? outputs.value : fields.value)
const rules = computed(() => section.value === '筛选' ? q.value.filters : q.value.having)
const ruleOptions = computed(() => section.value === '筛选' ? fields.value : outputs.value)
const ready = computed(() => !!sql.value && !loadError.value && !saving.value && !loading.value && !compiling.value)

function reset() {
  id.value = name.value = sql.value = error.value = loadError.value = notice.value = ''
  q.value = emptyQuery()
  columns.value = []
  section.value = '表与关联'
}
async function choose(value?: Scope) {
  const token = ++generation
  reset()
  objects.value = []
  scope.value = value
  loading.value = !!value
  if (!value) return
  try {
    const list = await desktop.queryObjects(value.id,value.table.database)
    if (token !== generation) return
    objects.value = list
    if (startId) {
      const key = startId
      startId = undefined
      if (designs.value.some(d => d.id === key)) await restore(key)
      else loadError.value = '原数据库不可用，未加载方案'
    }
  } catch (e) { if (token === generation) loadError.value = failure(e).message }
  finally { if (token === generation) loading.value = false }
}
async function add(event: Event) {
  const select = event.target as HTMLSelectElement
  const item = objects.value[Number(select.value)]
  select.value = ''
  if (!scope.value || !item || loading.value) return
  const table = { database: scope.value.table.database, name:item.name, schema:item.schema }
  const token = ++generation
  loading.value = true
  loadError.value = ''
  try {
    const list = await desktop.queryColumns(scope.value.id,table)
    if (token !== generation) return
    if (!list.length) throw Error('没有可见字段')
    if (q.value.tables.length) q.value.joins.push({ kind:'INNER', left:'', right:'' })
    columns.value.push(list)
    q.value.tables.push(table)
    section.value = '表与关联'
  } catch (e) { sql.value = ''; error.value = failure(e).message }
  finally { if (token === generation) loading.value = false }
}
function addOutput(key: string) {
  if (!q.value.outputs.length) q.value.orders = []
  q.value.outputs.push({field:key,aggregate:''})
}
function addOrder() {
  const option = orderOptions.value.find(f => !q.value.orders.some(o => o.field === f.key))
  if (option) q.value.orders.push({ field:option.key, descending:false })
}
function toggle(key: string) {
  const index = q.value.outputs.findIndex(o => o.field === key)
  if (index >= 0) removeOutput(q.value,index)
  else addOutput(key)
}
function drop(key: string) {
  if (drag.value) joinFields(q.value,drag.value,key)
  drag.value = ''
}
watch(grouped, value => { if (!value) q.value.having = [] })
watch(q, (_,__,cleanup) => {
  sql.value = error.value = notice.value = ''
  compiling.value = false
  const s = scope.value
  if (!s || !q.value.tables.length) return
  if (q.value.joins.some(j => !j.left || !j.right)) {
    error.value = '请拖动字段建立关联，或选择两侧字段'
    return
  }
  if (!Number.isInteger(q.value.limit) || q.value.limit < 1 || q.value.limit > 10000) {
    error.value = '返回行数需在 1 到 10000 之间'
    return
  }
  const used = [...q.value.outputs, ...q.value.filters].map(o => o.field)
    .concat(q.value.joins.flatMap(j => [j,...(j.extra ?? [])].flatMap(p => [p.left,p.right])))
  if (!outputs.value.length) used.push(...q.value.orders.map(o => o.field))
  if (used.some(key => !fieldNames.value.has(key))) {
    error.value = '字段已变化，请重新选择'
    return
  }
  compiling.value = true
  let stale = false
  const timer = setTimeout(async () => {
    try {
      const text = await desktop.visualSql(s.id,q.value)
      if (!stale) sql.value = text
    } catch (e) { if (!stale) error.value = failure(e).message }
    finally { if (!stale) compiling.value = false }
  },150)
  cleanup(() => { stale = true; clearTimeout(timer) })
}, { deep:true })
async function restore(key: string) {
  const item = designs.value.find(d => d.id === key)
  if (!item?.design) return reset()
  loading.value = true
  const token = ++generation
  try {
    loadError.value = ''
    const model = JSON.parse(JSON.stringify(item.design)) as typeof q.value
    const lists: string[][] = []
    for (const table of model.tables) {
      if (table.database !== item.database || !objects.value.some(o => o.name === table.name && o.schema === table.schema)) {
        throw Error('无法加载对象 ' + label(table))
      }
      lists.push(await desktop.queryColumns(item.profileId,table))
    }
    if (token !== generation) return
    columns.value = lists
    q.value = model
    id.value = item.id
    name.value = item.name
    section.value = '表与关联'
  } catch (e) { if (token === generation) { reset(); loadError.value = failure(e).message } }
  finally { if (token === generation) loading.value = false }
}
async function save() {
  const s = scope.value
  if (!s || !ready.value || !name.value.trim()) return
  if (designs.value.some(item => item.name === name.value.trim() && item.id !== id.value)) {
    notice.value = '同名方案已存在'
    return
  }
  saving.value = true
  const old = designs.value.find(d => d.id === id.value)
  const key = old && old.name === name.value.trim() ? old.id : crypto.randomUUID()
  const item = { id:key, profileId:s.id, database:s.table.database, sql:sql.value,
    name:name.value.trim(), group:old?.group ?? '图形化查询', date:Date.now(), design:JSON.parse(JSON.stringify(q.value)) }
  store.savedQueries = [item,...store.savedQueries.filter(d => d.id !== key)]
  id.value = key
  await store.flushLibrary()
  notice.value = store.libraryError || '方案已保存'
  saving.value = false
}
function open() {
  if (!scope.value || !ready.value) return
  store.openQuery({ profileId:scope.value.id, database:scope.value.table.database, sql:sql.value })
  emit('close')
}
</script>

<template>
  <AppDialog title="图形化查询" wide :busy="saving" @dismiss="!saving && emit('close')">
    <div class="prompt-body designer" @keydown.ctrl.s.stop.prevent="save">
      <fieldset class="inputs" :disabled="loading || saving">
        <div class="sources">
          <ScopePicker label="" database-only :initial="initial" :database="database" @change="choose" />
          <label>查询方案<select aria-label="查询方案" :value="id" @change="restore(($event.target as HTMLSelectElement).value)"><option value="">新方案</option>
            <option v-for="d in designs" :key="d.id" :value="d.id">{{ d.name }}</option>
          </select></label>
        </div>
        <div class="object-actions tabs">
          <button v-for="tab in ['表与关联','输出与分组','筛选','HAVING','联合','排序']" :key="tab" class="toolbar-button"
            :aria-pressed="section === tab" :disabled="tab === 'HAVING' ? !grouped : tab !== '表与关联' && !fields.length"
            @click="section = tab">{{ tab }}</button>
          <span class="spacer"></span>
          <label>行数<input v-model.number="q.limit" aria-label="返回行数" type="number" min="1" max="10000" /></label>
        </div>
        <div class="work">
          <template v-if="section === '表与关联'">
            <select aria-label="添加表或视图" :disabled="!scope" value="" @change="add">
              <option value="" disabled>{{ loading ? '正在读取…' : '＋ 添加表或视图' }}</option>
              <option v-for="(o,i) in objects" :key="i" :value="i">{{ label(o) }}</option>
            </select>
            <div v-if="columns.length" class="relations">
              <div v-for="(table,i) in q.tables" :key="i" class="relation">
                <header><strong :title="label(table)">t{{ i+1 }} · {{ label(table) }}</strong>
                  <button class="icon-button" :aria-label="'移除 t'+(i+1)" @click="removeTable(q,i); columns.splice(i,1)"><AppIcon name="X" /></button>
                </header>
                <div class="fields">
                  <label v-for="col in columns[i]" :key="col" draggable="true" :title="'拖动以关联 · '+col"
                    @dragstart="drag = i+'.'+col; $event.dataTransfer?.setData('text/plain',drag)" @dragend="drag = ''"
                    @dragover.prevent @drop.prevent="drop(i+'.'+col)">
                    <input type="checkbox" :checked="q.outputs.some(o => o.field === i+'.'+col)" @change="toggle(i+'.'+col)" />
                    <span>{{ col }}</span>
                  </label>
                </div>
              </div>
            </div>
            <template v-for="(join,i) in q.joins" :key="i">
            <div v-for="(pair,k) in [join,...(join.extra ?? [])]" :key="k" class="line join-line">
              <span v-if="k" class="and">AND</span>
              <select v-else v-model="join.kind" aria-label="关联类型"><option v-for="kind in ['INNER','LEFT','RIGHT']" :key="kind" :value="kind">{{ kind }} JOIN</option></select>
              <select v-model="pair.left" aria-label="左侧字段"><option value="" disabled>左侧字段</option><option v-for="f in fields.filter(f => f.table <= i)" :key="f.key" :value="f.key">{{ f.label }}</option></select>
              =
              <select v-model="pair.right" aria-label="右侧字段"><option value="" disabled>t{{ i+2 }} 字段</option><option v-for="f in fields.filter(f => f.table === i+1)" :key="f.key" :value="f.key">{{ f.label }}</option></select>
              <button v-if="!k" class="icon-button" title="添加关联条件" aria-label="添加关联条件" @click="(join.extra ??= []).push({left:'',right:''})"><AppIcon name="Plus" /></button>
              <button v-else class="icon-button" title="移除关联条件" @click="join.extra?.splice(k-1,1)"><AppIcon name="Trash2" /></button>
            </div>
            </template>
          </template>
          <template v-else-if="section === '联合'">
            <select aria-label="添加联合方案" value="" @change="addUnion($event.target as HTMLSelectElement)">
              <option value="" disabled>＋ 添加同库方案</option>
              <option v-for="d in sources" :key="d.id" :value="d.id" :disabled="d.design?.outputs.length !== outputs.length">{{ d.name }} · {{ d.design?.outputs.length }} 列</option>
            </select>
            <span class="muted"> 主查询 {{ outputs.length }} 列 · 仅使用主查询的排序和行数</span>
            <div v-for="(u,i) in q.unions" :key="i" class="line">
              <select v-model="u.all" aria-label="联合类型"><option :value="true">UNION ALL</option><option :value="false">UNION</option></select>
              <span>{{ u.name }} · {{ u.design.outputs.length }} 列快照</span>
              <button class="icon-button" title="移除联合方案" @click="q.unions?.splice(i,1)"><AppIcon name="Trash2" /></button>
            </div>
          </template>
          <template v-else-if="section === '输出与分组'">
            <div class="line">
              <select aria-label="添加输出字段" value="" @change="addOutput(($event.target as HTMLSelectElement).value); ($event.target as HTMLSelectElement).value = ''">
                <option value="" disabled>＋ 添加输出字段</option><option v-for="f in fields" :key="f.key" :value="f.key">{{ f.label }}</option>
              </select>
              <label><input v-model="q.grouped" type="checkbox" />按普通字段分组</label>
            </div>
            <div v-for="(o,i) in q.outputs" :key="i" class="line">
              <select v-model="o.field" aria-label="输出字段"><option v-for="f in fields" :key="f.key" :value="f.key">{{ f.label }}</option></select>
              <select v-model="o.aggregate" aria-label="聚合函数"><option value="">{{ grouped ? '分组字段' : '普通字段' }}</option>
                <option v-for="fn in ['COUNT','SUM','AVG','MIN','MAX']" :key="fn">{{ fn }}</option>
              </select>
              <button class="icon-button" title="移除输出" @click="removeOutput(q,i)"><AppIcon name="Trash2" /></button>
            </div>
          </template>
          <template v-else-if="section === '排序'">
            <button class="toolbar-button" @click="addOrder" :disabled="q.orders.length >= orderOptions.length"><AppIcon name="Plus" />添加排序</button>
            <div v-for="(o,i) in q.orders" :key="i" class="line">
              {{ i+1 }}<select v-model="o.field" aria-label="排序字段"><option v-for="f in orderOptions" :key="f.key" :value="f.key">{{ f.label }}</option></select>
              <select v-model="o.descending" aria-label="排序方向"><option :value="false">升序</option><option :value="true">降序</option></select>
              <button class="icon-button" title="移除排序" @click="q.orders.splice(i,1)"><AppIcon name="Trash2" /></button>
            </div>
          </template>
          <template v-else>
            <button class="toolbar-button" :disabled="!ruleOptions.length" @click="rules.push(condition(ruleOptions[0].key,section === 'HAVING'))"><AppIcon name="Plus" />添加条件</button>
            <div v-for="(c,i) in rules" :key="i" class="line">
              <select v-if="i" v-model="c.or" aria-label="组合方式" class="short"><option :value="false">且</option><option :value="true">或</option></select>
              <select v-model="c.field" aria-label="条件字段"><option v-for="f in ruleOptions" :key="f.key" :value="f.key">{{ f.label }}</option></select>
              <select v-model="c.op" aria-label="比较方式" @change="setSource(c,'')"><option v-for="op in ['=','<>','>','>=','<','<=','LIKE','IN','NOT IN','IS NULL','IS NOT NULL']" :key="op">{{ op }}</option></select>
              <select v-if="c.op === 'IN' || c.op === 'NOT IN'" aria-label="单列子查询" value="" @change="setSource(c,($event.target as HTMLSelectElement).value); ($event.target as HTMLSelectElement).value = ''">
                <option value="" disabled>{{ c.sourceName ? c.sourceName + ' · 全量快照' : '单列方案 · 不限行数' }}</option>
                <option v-for="d in sources.filter(d => d.design?.outputs.length === 1)" :key="d.id" :value="d.id">{{ d.name }}</option>
              </select>
              <template v-else-if="!c.op.startsWith('IS ')">
                <select v-model="c.numeric" aria-label="值类型" class="short"><option :value="false">文本</option><option :value="true">数字</option></select>
                <input v-model="c.value" aria-label="比较值" placeholder="比较值" />
              </template>
              <button class="icon-button" title="移除条件" @click="rules.splice(i,1)"><AppIcon name="Trash2" /></button>
            </div>
          </template>
        </div>
      </fieldset>
      <pre class="ddl-preview design-preview" :class="{ 'error-text': error || loadError }" aria-label="SQL 预览" tabindex="0">{{ loadError || error || sql || (compiling ? '正在生成…' : 'SQL 预览') }}</pre>
      <footer class="dialog-actions">
        <input v-model="name" aria-label="方案名称" placeholder="方案名称" maxlength="120" :disabled="saving" />
        <button class="button" :disabled="!ready || !name.trim()" @click="save"><AppIcon name="Save" />{{ saving ? '保存中…' : id && designs.find(d => d.id === id)?.name === name.trim() ? '更新方案' : '保存方案' }}</button>
        <span role="status" :class="{ 'error-text': store.libraryError }">{{ notice }}</span>
        <span class="spacer"></span><button class="button primary" :disabled="!ready" @click="open">在查询中打开</button>
      </footer>
    </div>
  </AppDialog>
</template>

<style scoped>
.inputs { min-width: 0; margin: 0; padding: 0; border: 0; }
.sources { display: grid; grid-template-columns: 2fr 1fr; gap: 12px; }
.designer select { min-width: 0; height: var(--control); border: 1px solid var(--line-deep); border-radius: var(--radius); background: var(--panel); padding: 0 6px; }
.tabs { padding: 0; border-top: 1px solid var(--line); }
.designer :is(.tabs,.line,.fields) label { flex-direction: row; align-items: center; white-space: nowrap; gap: 6px; }
.tabs input { width: 86px; }
.work { height: clamp(150px,35vh,285px); overflow: auto; padding-block: 8px; }
.work > select { width: 230px; }
.relations { display: flex; gap: 10px; overflow-x: auto; padding-block: 8px; }
.relation { border: 1px solid var(--line-deep); border-radius: var(--radius); flex: 1 0 200px; min-width: 0; }
.relation header { display: flex; align-items: center; justify-content: space-between; background: var(--chrome); padding-left: 8px; }
.relation strong,.fields span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.fields { max-height: 104px; overflow: auto; }
.fields label { padding: 4px 8px; cursor: grab; }
.fields label:hover { background: var(--hover); }
.designer input[type=checkbox] { width: auto; height: auto; accent-color: var(--accent); }
.line { display: flex; align-items: center; gap: 8px; margin-top: 6px; }
.line :is(select,input:not([type=checkbox])) { flex: 1; }
.join-line { display: grid; grid-template-columns: minmax(112px, 0.7fr) 1fr auto 1fr auto; }
.and { text-align: center; }
.line .short { max-width: 78px; }
.design-preview { height: clamp(96px,18vh,185px); background: var(--page); border: 1px solid var(--line); }
.dialog-actions input { max-width: 190px; }
</style>
