<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { failure, type Field, type Relation, type QueryObject } from '../model'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profileId: string; table: Relation; fields: Field[] }>()
const emit = defineEmits<{ changed: [] }>()
const rows = ref<(string | null)[][]>([])
const labels: Record<string, string> = { 'FOREIGN KEY': '外键', UNIQUE: '唯一约束', CHECK: '检查约束' }
const error = ref('')
const busy = ref(false)
const opened = ref(false)
const sql = ref('')
const name = ref('')
const kind = ref('')
const old = ref('')
const drop = ref(false)
const columns = ref<string[]>([])
const updateAction = ref('NO ACTION')
const action = ref('')
const value = ref('')
const objects = ref<QueryObject[]>([])
const selected = ref(-1)
const reference = computed(() => objects.value[selected.value] && { ...objects.value[selected.value], database: props.table.database })
const options = ref<string[]>([])
const targets = ref<string[]>([])
onMounted(async () => {
  busy.value = true
  try { rows.value = await desktop.inspect(props.profileId, props.table, 'constraints') }
  catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
})
watch(reference, async table => {
  options.value = targets.value = []
  if (!table) return
  try {
    const data = await desktop.queryColumns(props.profileId, table)
    if (reference.value === table) options.value = data
  } catch (e) { if (reference.value === table) error.value = failure(e).message }
})
watch(columns, () => { targets.value = [] })
async function reset() {
  updateAction.value = 'NO ACTION'
  action.value = kind.value === 'CHECK' ? '>=' : 'NO ACTION'
  columns.value = []
  selected.value = -1
  if (kind.value !== 'FOREIGN KEY' || drop.value) return
  busy.value = true
  try { objects.value = (await desktop.queryObjects(props.profileId, props.table.database)).filter(o => !o.view) }
  catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
}
function open(row?: (string | null)[], remove = false) {
  opened.value = true
  drop.value = remove
  error.value = sql.value = value.value = ''
  name.value = old.value = row?.[0] ?? ''
  kind.value = row?.[1] ?? 'UNIQUE'
  void reset()
  if (remove) void preview()
}
async function preview() {
  if (busy.value || sql.value) return
  busy.value = true
  error.value = ''
  try {
    if (!drop.value && kind.value === 'FOREIGN KEY' && [action.value, updateAction.value].includes('SET NULL') &&
      props.fields.some(f => columns.value.includes(f.name) && !f.nullable)) throw Error('SET NULL 要求所有外键字段允许为空')
    sql.value = await desktop.designSql(props.profileId, props.table, {
      kind: drop.value ? 'drop' : kind.value, name: name.value.trim(), columns: columns.value,
      replace: old.value || null, reference: reference.value, targets: targets.value,
      updateAction:updateAction.value, action: drop.value ? kind.value : action.value, value: value.value,
    })
  } catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
}
async function apply() {
  if (busy.value || !sql.value) return
  busy.value = true
  try {
    const result = await desktop.query(props.profileId, crypto.randomUUID(), props.table.database, sql.value)
    if (result.error) throw result.error
    opened.value = false
    emit('changed')
  } catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
}
</script>

<template>
  <div class="object-scroll">
    <div class="object-actions">
      <button class="toolbar-button" :disabled="busy" @click="open()"><AppIcon name="Plus" />新增约束</button>
      <span v-if="busy && !opened" role="status">正在读取…</span>
      <span v-if="error && !opened" class="error-text">{{ error }}</span>
    </div>
    <table class="object-table" aria-label="表约束">
      <thead><tr><th>名称</th><th>类型</th><th>定义</th><th>操作</th></tr></thead>
      <tbody><tr v-for="row in rows" :key="row[0] ?? ''">
        <td>{{ row[0] }}</td><td>{{ labels[row[1]!] || row[1] }}</td><td :title="row[2] ?? ''">{{ row[2] || '—' }}</td>
        <td><button class="icon-button" title="重新定义约束" @click="open(row)"><AppIcon name="Pencil" /></button>
          <button class="icon-button" title="删除约束" @click="open(row, true)"><AppIcon name="Trash2" /></button></td>
      </tr></tbody>
    </table>
    <AppDialog v-if="opened" :title="drop ? '删除约束' : old ? '重新定义约束' : '新增约束'" :busy="busy" @dismiss="!busy && (opened = false)">
      <form class="prompt-body" @submit.prevent="preview">
        <p v-if="old" class="error-text">应用后将移除原约束 {{ old }}，请核对依赖关系。</p>
        <p v-if="updateAction === 'CASCADE'" class="error-text">更新被引用键时将同步更新关联字段。</p>
        <p v-if="action === 'CASCADE'" class="error-text">删除被引用记录时将同步删除关联记录。</p>
        <pre v-if="sql" class="ddl-preview design-preview">{{ sql }}</pre>
        <template v-else-if="!drop">
          <div class="form-grid">
            <label>类型<select v-model="kind" :disabled="!!old || busy" @change="reset"><option v-for="(label, key) in labels" :key="key" :value="key">{{ label }}</option></select></label>
            <label>名称<input v-model="name" required /></label>
          </div>
          <fieldset class="index-fields"><legend>字段</legend>
            <label v-for="f in fields" :key="f.name"><input v-model="columns" type="checkbox" :value="f.name" :disabled="kind === 'CHECK' && !!columns.length && !columns.includes(f.name)" />{{ f.name }} <span v-if="columns.includes(f.name)" class="muted">#{{ columns.indexOf(f.name) + 1 }}</span></label>
          </fieldset>
          <div v-if="kind === 'FOREIGN KEY'" class="form-grid">
            <label>引用表<select v-model="selected"><option :value="-1" disabled>选择表</option><option v-for="(o,i) in objects" :key="i" :value="i">{{ [o.schema,o.name].filter(Boolean).join('.') }}</option></select></label>
            <label>更新规则<select v-model="updateAction"><option>NO ACTION</option><option>SET NULL</option><option>CASCADE</option></select></label>
            <label>删除规则<select v-model="action"><option>NO ACTION</option><option>SET NULL</option><option>CASCADE</option></select></label>
            <label v-for="(col,i) in columns" :key="col">{{ col }} → 引用字段<select v-model="targets[i]" required><option v-for="n in options" :key="n">{{ n }}</option></select></label>
          </div>
          <div v-if="kind === 'CHECK'" class="form-grid">
            <label>条件<select v-model="action"><option v-for="op in ['>=','>','=','<>','<','<=']" :key="op">{{ op }}</option></select></label>
            <label>数值<input v-model.trim="value" required /></label>
          </div>
        </template>
        <p v-if="error" role="alert" class="error-text">{{ error }}</p>
        <footer class="dialog-actions">
          <button v-if="sql && !drop" type="button" class="button" :disabled="busy" @click="sql = ''">返回编辑</button>
          <span class="spacer"></span>
          <button v-if="sql" type="button" class="button" :class="old ? 'danger' : 'primary'" :disabled="busy" @click="apply">{{ busy ? '正在应用…' : '应用变更' }}</button>
          <button v-else-if="!drop" class="button primary" :disabled="busy">预览 SQL</button>
        </footer>
      </form>
    </AppDialog>
  </div>
</template>
