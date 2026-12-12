<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { errorLabel, failure, type Engine, type Failure, type Field, type IndexColumn, type Relation } from '../model'
import { columnChangeSql, columnTypes, columnTypeWithSize, createIndexSql, supportsTypeSize } from '../table-design'
import TableRules from './TableRules.vue'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profileId: string; table: Relation; refreshKey: number; engine: Engine }>()
const fields = ref<Field[]>([])
const error = ref<Failure>()
const loading = ref(false)
const mode = ref<'columns' | 'indexes' | 'ddl' | 'rules' | 'properties'>('columns')
const indexRows = ref<IndexColumn[]>()
const indexError = ref<Failure>()
const indexLoading = ref(false)
const indexFields = ref<string[]>([])
const drag = ref<number>()
const descending = ref<string[]>([])
const include = ref<string[]>([])
const properties = ref<import('../model').TableInfo>()
async function showProperties() {
  mode.value = 'properties'
  properties.value = undefined
  try {
    const data = await desktop.tableInfo(props.profileId, props.table.database, props.table.schema)
    properties.value = data.find(t => t.name === props.table.name)
  } catch (cause) { error.value = failure(cause) }
}
function move(index: number) {
  const from = drag.value
  if (from === undefined || from === index || props.engine !== 'mysql' || loading.value) return
  openDesign('move', fields.value[from], fields.value[from < index ? index : index - 1])
}
const indexUnique = ref(false)
const indexes = computed(() => {
  const grouped = new Map<string, { info: IndexColumn; keys: string[]; includes: string[] }>()
  for (const row of indexRows.value ?? []) {
    const index = grouped.get(row.name) ?? { info: row, keys: [], includes: [] }
    grouped.set(row.name, index)
    const list = row.included ? index.includes : index.keys
    list.push(row.column ?? '表达式')
  }
  return [...grouped.values()]
})
const ddl = ref('')
const ddlLoading = ref(false)
const ddlError = ref<Failure>()
const copied = ref(false)
const design = ref<{ kind: 'add' | 'edit' | 'drop' | 'move' | 'index' | 'options'; field?: Field; after?: Field }>()
const columnName = ref('')
const dataType = ref('')
const dimensions = ref('')
const nullable = ref(true)
const previewSql = ref('')
const designError = ref('')
const generating = ref(false)
const applying = ref(false)
const applied = ref(false)
const dimensioned = computed(() => supportsTypeSize(props.engine, dataType.value))
const advanced = computed(() => ({
  mysql: { title: '行格式', values: ['DEFAULT','DYNAMIC','COMPACT'] },
  sqlServer: { title: '锁升级', values: ['AUTO','TABLE'] },
  postgres: { title: '填充因子', values: ['70','80','90','100'] },
})[props.engine])
const designTitle = computed(() => {
  if (design.value?.kind === 'options') return '高级表选项'
  if (design.value?.kind === 'index') return '新增索引'
  if (design.value?.kind === 'add') return '新增字段'
  if (design.value?.kind === 'edit') return '编辑字段'
  if (design.value?.kind === 'drop') return '删除字段'
  return '调整字段顺序'
})
let request = 0
let ddlRequest = 0
let indexRequest = 0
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
async function loadIndexes() {
  const token = ++indexRequest
  indexLoading.value = true
  indexError.value = undefined
  try {
    const data = await desktop.loadIndexes(props.profileId, props.table)
    if (token === indexRequest) indexRows.value = data
  } catch (cause) {
    if (token === indexRequest) indexError.value = failure(cause)
  } finally {
    if (token === indexRequest) indexLoading.value = false
  }
}

function showIndexes() {
  mode.value = 'indexes'
  if (!indexRows.value && !indexLoading.value) void loadIndexes()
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
  if (applying.value) return
  design.value = undefined
  ddlRequest++
  ddlLoading.value = false
  copied.value = false
  ddl.value = ''
  ddlError.value = undefined
  indexRequest++
  indexRows.value = undefined
  indexLoading.value = false
  indexError.value = undefined
  if (mode.value === 'ddl') void loadDdl()
  if (mode.value === 'indexes') void loadIndexes()
  void refresh()
  if (mode.value === 'properties') void showProperties()
}
watch(() => props.refreshKey, refreshStructure, { immediate: true })

function openDesign(kind: 'add' | 'edit' | 'drop' | 'move' | 'index' | 'options', field?: Field, after?: Field) {
  applied.value = false
  columnName.value = field?.name ?? ''
  dataType.value = field?.dataType ?? columnTypes[props.engine][0]
  dimensions.value = ''
  nullable.value = field?.nullable ?? true
  descending.value = []
  include.value = []
  indexFields.value = []
  indexUnique.value = false
  previewSql.value = ''
  designError.value = ''
  generating.value = false
  design.value = { kind, field, after }
  if (kind === 'move' || kind === 'drop') void generateSql()
}

function reuseIndex(keys: string[], includes: string[], unique: boolean) {
  openDesign('index')
  indexFields.value = [...keys]
  include.value = [...includes]
  indexUnique.value = unique
}

async function generateSql() {
  const change = design.value
  if (!change || generating.value) return
  designError.value = ''
  generating.value = true
  try {
    const type = columnTypeWithSize(props.engine, dataType.value, dimensions.value)
    const { kind, field, after } = change
    const engine = props.engine
    const table = props.table
    if (kind === 'options') {
      const sql = await desktop.designSql(props.profileId, table, { kind, name: table.name, action: columnName.value })
      if (design.value === change) previewSql.value = sql
    } else if (kind === 'index') {
      previewSql.value = createIndexSql(engine, table, columnName.value, indexFields.value, indexUnique.value, descending.value, include.value)
    } else if (kind === 'add') {
      const name = columnName.value.trim()
      if (!name || name.includes('\0')) throw new Error('请输入有效的字段名称。')
      const sameName = (value: string) => engine === 'postgres' ? value : value.toLowerCase()
      if (fields.value.some(item => sameName(item.name) === sameName(name))) throw new Error('字段名称已存在。')
      previewSql.value = columnChangeSql(engine, table, { kind, name, dataType: type, nullable: nullable.value })
    } else if (field) {
      if (kind === 'edit' && type === field.dataType && nullable.value === field.nullable) {
        throw new Error('请选择新的数据类型或修改 NULL 设置。')
      }
      const allowsNull = nullable.value
      const nativeDdl = engine === 'mysql' && kind !== 'drop'
        ? await desktop.tableDdl(props.profileId, table) : ''
      if (design.value !== change) return
      const operation = kind === 'edit' ? { kind, field, dataType: type, nullable: allowsNull } as const
        : kind === 'move' ? { kind, field, after } as const : { kind, field } as const
      previewSql.value = columnChangeSql(engine, table, operation, nativeDdl)
    }
  } catch (cause) {
    if (design.value === change) designError.value = failure(cause).message
  } finally {
    if (design.value === change) generating.value = false
  }
}

async function applyChange() {
  if (!previewSql.value || applying.value) return
  applying.value = true
  applied.value = false
  designError.value = ''
  try {
    const result = await desktop.query(props.profileId, crypto.randomUUID(), props.table.database, previewSql.value)
    if (result.error) throw result.error
    applied.value = true
  } catch (cause) {
    designError.value = failure(cause).message
  } finally {
    applying.value = false
    if (applied.value) refreshStructure()
  }
}
</script>

<template>
  <div class="table-data" tabindex="-1" @keydown.insert.prevent="!design && !loading && fields.length && (mode === 'columns' || mode === 'indexes') && openDesign(mode === 'columns' ? 'add' : 'index')">
    <div class="object-actions table-page-tools">
      <button class="icon-button" type="button" title="刷新结构" aria-label="刷新结构" :disabled="loading || ddlLoading || indexLoading"
        @click="refreshStructure"><AppIcon name="RefreshCw" /></button>
      <button class="toolbar-button" type="button" :aria-pressed="mode === 'columns'" @click="mode = 'columns'">字段</button>
      <button class="toolbar-button" type="button" :aria-pressed="mode === 'indexes'" @click="showIndexes">索引</button>
      <button class="toolbar-button" :aria-pressed="mode === 'rules'" @click="mode = 'rules'">约束</button>
      <button class="toolbar-button" :aria-pressed="mode === 'properties'" @click="showProperties">表属性</button>
      <button class="toolbar-button" type="button" :aria-pressed="mode === 'ddl'" @click="showDdl">建表 SQL</button>
      <button v-if="mode === 'columns'" class="toolbar-button" type="button" :disabled="loading || !!error || !fields.length"
        @click="openDesign('add')"><AppIcon name="Plus" />新增字段</button>
      <button v-if="mode === 'indexes'" class="toolbar-button" type="button" :disabled="loading || !!error || indexLoading || !fields.length"
        @click="openDesign('index')"><AppIcon name="Plus" />新增索引</button>
      <button v-if="mode === 'ddl' && ddl" class="icon-button" type="button" title="复制建表 SQL" aria-label="复制建表 SQL"
        @click="copyDdl"><AppIcon :name="copied ? 'Check' : 'Copy'" /></button>
      <span v-if="mode === 'columns' ? loading : mode === 'indexes' ? indexLoading : ddlLoading" class="muted" role="status">正在读取表结构</span>
      <span v-else-if="applied" class="success-text" role="status">表结构已更新</span>
      <span class="spacer"></span>
      <span v-if="fields.length && mode === 'columns'" class="muted row-count">{{ fields.length }} 个字段</span>
      <span v-if="mode === 'indexes' && indexRows" class="muted row-count">{{ indexes.length }} 个索引</span>
    </div>
    <div v-if="mode !== 'ddl' && error" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" /><span>{{ errorLabel(error) }} · {{ error.message }}</span>
    </div>
    <div v-if="mode === 'ddl' && ddlError" class="inline-error" role="alert">
      <AppIcon name="CircleAlert" /><span>{{ errorLabel(ddlError) }} · {{ ddlError.message }}</span>
    </div>
    <TableRules v-if="mode === 'rules' && !loading && !error" v-bind="props" :fields="fields" @changed="refreshStructure" />
    <div v-else-if="mode === 'properties'" class="object-scroll">
      <div class="object-actions"><button class="toolbar-button" @click="openDesign('options')"><AppIcon name="Settings2" />高级表选项</button></div>
      <table class="object-table"><tbody>
        <tr v-for="(value, key) in { 数据库: table.database, 架构: table.schema, 表名: table.name, 字段数: fields.length, 估算行数: properties?.rows, 空间字节: properties?.bytes, 创建时间: properties?.created, 备注: properties?.comment }" :key="key">
          <td>{{ key }}</td><td>{{ value ?? '—' }}</td>
        </tr>
      </tbody></table>
    </div>
    <pre v-else-if="mode === 'ddl'" class="object-scroll ddl-preview" aria-label="建表 SQL" tabindex="0">{{ ddl }}</pre>
    <div v-else-if="mode === 'indexes'" class="object-scroll">
      <div v-if="indexError" class="inline-error" role="alert">
        <AppIcon name="CircleAlert" />{{ indexError.message }}
        <button class="button" type="button" @click="loadIndexes">重试</button>
      </div>
      <table v-else-if="indexes.length" class="object-table index-table" aria-label="表索引">
        <thead><tr><th scope="col">索引名</th><th scope="col">类型</th><th scope="col">属性</th><th scope="col">键字段</th><th scope="col">包含字段</th><th scope="col">操作</th></tr></thead>
        <tbody><tr v-for="{ info, keys, includes } in indexes" :key="info.name">
          <td :title="info.name">{{ info.name }}</td><td :title="info.method">{{ info.method }}</td>
          <td>{{ info.primary ? '主键' : info.unique ? '唯一' : '—' }}</td>
          <td :title="keys.join(', ')">{{ keys.join(', ') || '—' }}</td>
          <td :title="includes.join(', ')">{{ includes.join(', ') || '—' }}</td>
          <td><button class="icon-button" aria-label="复用索引字段" title="复用索引字段和唯一性，新索引默认升序"
            :disabled="loading || !keys.length || [...keys,...includes].some(n => !fields.some(f => f.name === n))"
            @click="reuseIndex(keys,includes,info.unique)"><AppIcon name="Copy" /></button></td>
        </tr></tbody>
      </table>
      <p v-else-if="!indexLoading" class="empty-rows">没有可见索引</p>
    </div>
    <div v-else-if="mode === 'columns'" class="object-scroll">
      <table v-if="fields.length" class="object-table structure-table" aria-label="表结构">
        <thead><tr>
          <th scope="col">字段</th><th scope="col">数据类型</th><th scope="col">允许 NULL</th><th scope="col">默认值</th>
          <th scope="col">主键顺序</th><th scope="col">属性</th><th scope="col">备注</th><th scope="col">操作</th>
        </tr></thead>
        <tbody>
          <tr v-for="(field, index) in fields" :key="field.name" :draggable="engine === 'mysql' && !loading && !error" @dragstart="drag = index" @dragend="drag = undefined" @dragover.prevent @drop.prevent="move(index)">
            <td :title="field.definition">{{ field.name }}</td>
            <td :title="field.dataType">{{ field.dataType }}</td>
            <td>{{ field.nullable ? '是' : '否' }}</td>
            <td :title="field.defaultValue ?? undefined">{{ field.defaultValue === '' ? "''" : field.defaultValue ?? '—' }}</td>
            <td>{{ field.primary ?? '—' }}</td>
            <td>{{ field.identity ? '自增 / 标识' : field.generated ? '生成列' : '—' }}</td>
            <td :title="field.comment ?? undefined">{{ field.comment || '—' }}</td>
            <td class="structure-actions">
              <button class="icon-button" type="button" title="编辑字段" :aria-label="'编辑 ' + field.name"
                :disabled="loading || !!error || field.generated || field.identity || field.unsupported" @click="openDesign('edit', field)"><AppIcon name="Pencil" /></button>
              <button class="icon-button" type="button" :title="engine === 'mysql' ? '上移' : '当前数据库不支持直接调整列顺序'"
                :aria-label="'上移 ' + field.name" :disabled="loading || !!error || engine !== 'mysql' || index === 0"
                @click="openDesign('move', field, fields[index - 2])"><AppIcon name="ArrowUp" /></button>
              <button class="icon-button" type="button" :title="engine === 'mysql' ? '下移' : '当前数据库不支持直接调整列顺序'"
                :aria-label="'下移 ' + field.name" :disabled="loading || !!error || engine !== 'mysql' || index === fields.length - 1"
                @click="openDesign('move', field, fields[index + 1])"><AppIcon name="ArrowDown" /></button>
              <button class="icon-button" type="button" title="删除字段" :aria-label="'删除 ' + field.name"
                :disabled="loading || !!error || fields.length <= 1" @click="openDesign('drop', field)"><AppIcon name="Trash2" /></button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <AppDialog v-if="design" :title="designTitle" compact :busy="generating || applying" @dismiss="!generating && !applying && (design = undefined)">
      <form class="prompt-body" @submit.prevent="!previewSql && generateSql()" @keydown.ctrl.s.prevent.stop="!previewSql && generateSql()">
        <p v-if="design.kind === 'drop'" class="error-text">删除字段 {{ design.field?.name }} 将移除该字段中的数据。</p>
        <p v-if="previewSql && design.kind === 'edit'" class="muted">{{ design.field?.definition }} → {{ columnTypeWithSize(engine, dataType, dimensions) }} {{ nullable ? 'NULL' : 'NOT NULL' }}。变更可能影响数据。</p>
        <p v-if="previewSql && design.kind === 'options'" class="error-text">修改表选项可能锁表或重建数据，请核对影响范围。</p>
        <pre v-if="previewSql" class="ddl-preview design-preview" aria-label="变更 SQL">{{ previewSql }}</pre>
        <div v-else-if="design.kind === 'options'" class="form-grid">
          <label>{{ advanced.title }}<select v-model="columnName" required><option value="" disabled>选择新值</option><option v-for="n in advanced.values" :key="n">{{ n }}</option></select></label>
        </div>
        <template v-else-if="design.kind === 'index'">
          <label>索引名<input v-model="columnName" required /></label>
          <fieldset class="index-fields">
            <legend>索引字段</legend>
            <div v-for="field in fields" :key="field.name" style="display:flex;gap:12px"><label>
              <input v-model="indexFields" :disabled="include.includes(field.name)" type="checkbox" :value="field.name" />
              <span>{{ field.name }}</span><span v-if="indexFields.includes(field.name)" class="muted">{{ indexFields.indexOf(field.name) + 1 }}</span>
            </label>
            <label v-if="indexFields.includes(field.name)"><input v-model="descending" type="checkbox" :value="field.name" />降序</label>
            <label v-else-if="engine !== 'mysql'"><input v-model="include" type="checkbox" :value="field.name" />包含</label>
            </div>
          </fieldset>
          <div v-for="(key,i) in indexFields" :key="key" class="object-actions">
            <span>{{ i+1 }} · {{ key }}</span><span class="spacer"></span>
            <button type="button" class="icon-button" aria-label="上移索引字段" :disabled="!i" @click="indexFields.splice(i-1,2,key,indexFields[i-1])"><AppIcon name="ArrowUp" /></button>
            <button type="button" class="icon-button" aria-label="下移索引字段" :disabled="i+1 === indexFields.length" @click="indexFields.splice(i,2,indexFields[i+1],key)"><AppIcon name="ArrowDown" /></button>
          </div>
          <label class="index-unique"><input v-model="indexUnique" type="checkbox" />唯一索引</label>
        </template>
        <div v-else-if="design.kind === 'add' || design.kind === 'edit'" class="form-grid">
          <label>字段名<input v-model="columnName" required :readonly="design.kind === 'edit'" /></label>
          <label>数据类型
            <select v-model="dataType" @change="dimensions = ''">
              <option v-if="design.field && !columnTypes[engine].includes(design.field.dataType)">{{ design.field.dataType }}</option>
              <option v-for="type in columnTypes[engine]" :key="type">{{ type }}</option>
            </select>
          </label>
          <label v-if="dimensioned">长度 / 精度<input v-model="dimensions" :placeholder="dataType.split('(')[1]?.split(')')[0]" /></label>
          <label>允许 NULL<select v-model="nullable"><option :value="true">是</option><option :value="false">否</option></select></label>
        </div>
        <p v-if="generating" role="status">正在读取字段定义…</p>
        <p v-if="designError" class="error-text" role="alert">{{ designError }}</p>
        <footer class="dialog-actions">
          <button v-if="previewSql && !['move','drop'].includes(design.kind)" class="button" type="button" :disabled="applying" @click="previewSql = ''">返回编辑</button>
          <span class="spacer"></span>
          <button class="button" type="button" :disabled="generating || applying" @click="design = undefined">取消</button>
          <button v-if="previewSql" class="button" :class="design.kind === 'drop' ? 'danger' : 'primary'"
            type="button" :disabled="applying" @click="applyChange">{{ applying ? '正在应用…' : '应用变更' }}</button>
          <button v-else class="button primary" type="submit" :disabled="generating">预览 SQL</button>
        </footer>
      </form>
    </AppDialog>
  </div>
</template>
