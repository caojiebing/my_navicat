<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef } from 'vue'
import { desktop } from '../desktop'
import { failure } from '../model'
import type { Scope } from '../data-tools'
import { useWorkspace } from '../workspace'
import ScopePicker from './ScopePicker.vue'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ mode: string; initial?: string; database?: string }>()
const emit = defineEmits<{ close: [] }>()
const store = useWorkspace()
const accounts = props.mode === '用户与角色'
const search = props.mode === '跨库对象搜索'
const scope = ref<Scope>()
const rows = shallowRef<(string | null)[][]>([])
const keyword = ref('')
const action = ref('SELECT')
const account = ref(-1)
const role = ref('')
const principalType = ref('role')
const accountHost = ref('localhost')
const revoke = ref(false)
const busy = ref(false)
const error = ref('')
const sql = ref('')
const preview = ref<Scope>()
const index = ref(-1)
const profileId = ref(store.profiles.find(p => p.id === props.initial && store.states[p.id] === 'online')?.id || store.profiles.find(p => store.states[p.id] === 'online')?.id || '')
const profiles = computed(() => store.profiles.filter(p => store.states[p.id] === 'online'))
const matches = computed(() => rows.value.map((row,i) => ({ row,i })).filter(({row}) =>
  row.slice(0,2).join(' ').toLowerCase().includes(keyword.value.trim().toLowerCase())))
let generation = 0
async function choose(s?: Scope) {
  const token = ++generation
  scope.value = s
  sql.value = error.value = ''
  rows.value = []
  account.value = index.value = -1
  busy.value = !!s
  if (!s) return
  try {
    const list = await desktop.inspect(s.id, s.table, accounts ? 'accounts' : 'routines')
    if (token === generation) rows.value = list
  } catch (e) { if (token === generation) error.value = failure(e).message }
  finally { if (token === generation) busy.value = false }
}
async function find() {
  const token = ++generation
  const id = profileId.value
  const term = keyword.value.trim().toLowerCase()
  rows.value = []
  error.value = ''
  busy.value = true
  try {
    const names = await desktop.catalog(id, { level: 'databases' })
    const skipped: string[] = []
    for (const db of names) {
      if (token !== generation) return
      try {
        const list = await desktop.queryObjects(id, db)
        if (token !== generation) return
        rows.value = rows.value.concat(list.filter(o => [db,o.schema,o.name].join('.').toLowerCase().includes(term))
          .map(o => [[o.schema,o.name].filter(Boolean).join('.'), db, o.name, o.schema, o.view ? '视图' : '表']))
      } catch { skipped.push(db) }
    }
    if (skipped.length) error.value = '读取失败 · ' + skipped.join('、')
  } catch (e) { error.value = failure(e).message }
  finally { if (token === generation) busy.value = false }
}
async function generate(s: Scope, change: Record<string,unknown>) {
  busy.value = true
  error.value = ''
  try {
    const text = await desktop.designSql(s.id,s.table,change)
    preview.value = s
    sql.value = text
  } catch (e) { error.value = failure(e).message }
  finally { busy.value = false }
}
function build(createRole = false) {
  const principal = rows.value[account.value]
  if (!scope.value) return
  void generate(scope.value, createRole ? { kind: principalType.value, name: role.value.trim(), value: accountHost.value.trim() }
    : { kind: revoke.value ? 'revoke' : 'grant', name: principal[0], value: principal[1] || '', action: action.value })
}
async function inspect(i: number) {
  const row = rows.value[i]
  if (search) {
    void generate({ id: profileId.value, table: { database: row[1]!, name: row[2]!, schema: row[3] } }, { kind: 'select', name: '100' })
  } else {
    preview.value = scope.value
    index.value = i
    const s = scope.value!
    busy.value = true
    try {
      if (store.profileIndex.get(s.id)?.engine === 'mysql') {
        const definition = await desktop.inspect(s.id,{ ...s.table, name: row[0]! }, row[1]!)
        const body = definition[0]?.[2]
        const delimiter = body?.includes('$$') ? '//DP_END//' : '$$'
        if (body?.includes(delimiter)) throw Error('例程包含分隔符，请检查定义')
        sql.value = body ? 'DELIMITER ' + delimiter + '\n' + body + delimiter + '\nDELIMITER ;' : ''
      } else sql.value = row[2] || ''
      error.value = sql.value ? '' : '定义不可见，请检查权限'
    } catch (e) { error.value = failure(e).message }
    finally { busy.value = false }
  }
}
function open() {
  const s = preview.value!
  store.openQuery({ profileId: s.id, database: s.table.database, sql: sql.value })
  emit('close')
}
onBeforeUnmount(() => { generation++ })
function close() { generation++; emit('close') }
</script>

<template>
  <AppDialog :title="mode" wide @dismiss="close">
    <div class="prompt-body">
      <fieldset :disabled="busy" v-show="!sql">
        <ScopePicker v-if="!search" label="" :database-only="!accounts" :initial="initial" :database="database" @change="choose" />
        <div v-if="accounts && scope" class="form-grid">
          <label>用户或角色<select v-model="account"><option disabled :value="-1">选择账户</option><option v-for="(r,i) in rows" :key="i" :value="i">{{ r.join(' · ') }}</option></select></label>
          <label>表权限<select v-model="action"><option v-for="a in ['SELECT','INSERT','UPDATE','DELETE','REFERENCES']" :key="a">{{ a }}</option></select></label>
          <label class="index-unique"><input v-model="revoke" type="checkbox" />撤销权限</label><span></span>
          <label>新建类型<select v-model="principalType"><option value="role">角色</option><option value="user">用户（禁用登录）</option></select></label>
          <label>名称<input v-model.trim="role" /></label>
          <label v-if="principalType === 'user' && store.profileIndex.get(scope.id)?.engine === 'mysql'">来源主机<input v-model="accountHost" /></label>
          <button class="button" :disabled="!role" @click="build(true)">预览新建 SQL</button>
        </div>
        <template v-if="!accounts">
          <form class="form-grid" @submit.prevent="search && keyword.trim() && find()">
            <label v-if="search">连接<select v-model="profileId" @change="rows = []"><option v-for="p in profiles" :key="p.id" :value="p.id">{{ p.name }}</option></select></label>
            <label>名称<input v-model="keyword" type="search" :placeholder="search ? '表或视图名称，回车搜索' : '筛选过程或函数'" @input="search && (rows = [])" /></label>
          </form>
          <div class="object-scroll list">
            <button v-for="{row,i} in matches" :key="i" class="toolbar-button" @click="inspect(i)"><AppIcon :name="search ? 'Table2' : 'Code2'" />{{ row[0] }}<span class="spacer"></span>{{ row[1] }} {{ row[4] }}</button>
          </div>
        </template>
      </fieldset>
      <template v-if="sql">
        <p>{{ preview?.table.database }} · {{ index >= 0 ? rows[index][0] : mode }}</p>
        <pre class="ddl-preview design-preview">{{ sql }}</pre>
        <p v-if="index >= 0" class="muted">请核对对象声明、所属架构和执行权限后再运行。</p>
      </template>
      <p v-if="error" class="error-text" role="alert">{{ error }}</p>
      <footer class="dialog-actions">
        <span role="status">{{ busy ? '正在读取…' : search ? rows.length + ' 个对象' : '' }}</span>
        <span class="spacer"></span>
        <template v-if="sql">
          <button class="button" @click="sql = ''">返回</button>
          <button class="button primary" @click="open">在查询中打开</button>
        </template>
        <button v-else-if="search" class="button primary" :disabled="busy || !keyword.trim()" @click="find">搜索</button>
        <button v-else-if="accounts" class="button primary" :disabled="busy || !scope || (accounts && account < 0)" @click="build()">预览 SQL</button>
      </footer>
    </div>
  </AppDialog>
</template>
<style scoped>
.prompt-body > fieldset { margin: 0; padding: 0; border: 0; min-width: 0; }
.list { max-height: 38vh; }
.list button { display: flex; width: 100%; }
</style>
