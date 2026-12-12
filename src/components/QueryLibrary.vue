<script setup lang="ts">
import { computed, defineAsyncComponent, ref } from 'vue'
import { useWorkspace } from '../workspace'
import type { QueryTabState, QueryHistoryItem, SavedQuery } from '../model'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const QueryDesigner = defineAsyncComponent(() => import('./QueryDesigner.vue'))
const designer = ref<SavedQuery>()
const props = defineProps<{ mode: 'history' | 'saved'; state: QueryTabState; selection?: string }>()
const emit = defineEmits<{ close: []; insert:[text:string]; open: [state: QueryTabState] }>()
const store = useWorkspace()
const saved = props.mode === 'saved'
const filter = ref('')
const group = ref('')
const rename = ref<string>()
async function renameGroup() {
  const next = rename.value?.trim()
  if (!group.value || !next || groups.value.includes(next)) return
  for (const item of store.savedQueries) if (item.group===group.value) item.group=next
  group.value=next
  rename.value=undefined
  await store.flushLibrary()
}
const editing = ref<SavedQuery>()
const removing = ref<QueryHistoryItem | 'all'>()
const groups = computed(() => [...new Set(store.savedQueries.map(q => q.group).filter(Boolean))].sort())
const time = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
const slowest = ref(false)
function durations({ timings }: QueryHistoryItem) {
  if (!timings?.length) return ''
  const avg = Math.round(timings.reduce((sum,ms) => sum + ms,0) / timings.length)
  return timings.length === 1 ? '最近成功 ' + timings[0] + ' ms' :
    '最近成功 ' + timings[0] + ' ms · 近 ' + timings.length + ' 次平均 ' + avg + ' ms · 最慢 ' + Math.max(...timings) + ' ms'
}
const items = computed(() => {
  const keyword = filter.value.trim().toLocaleLowerCase()
  const list = (saved ? store.savedQueries : store.queryHistory).filter(item => {
    const named = item as Partial<SavedQuery>
    return (!group.value || named.group === group.value) &&
      [named.name, named.group, item.sql, item.database, store.profileIndex.get(item.profileId)?.name]
        .some(text => text?.toLocaleLowerCase().includes(keyword))
  })
  return slowest.value ? list.sort((a,b) => Math.max(-1,...b.timings ?? []) - Math.max(-1,...a.timings ?? [])) : list
})
function reopen({ sql, database, profileId }: QueryHistoryItem) {
  emit('close')
  emit('open', { sql, database, profileId })
}
function edit(item?: QueryHistoryItem, snippet = false) {
  editing.value = item ? { ...item as SavedQuery }
    : { ...props.state, sql:snippet ? props.selection! : props.state.sql, name: '', group: snippet ? '代码片段' : group.value, date: Date.now(), id: crypto.randomUUID() }
}
async function save() {
  if (!editing.value?.name.trim()) return
  const value = { ...editing.value, date: Date.now() }
  store.savedQueries = [value, ...store.savedQueries.filter(q => q.id !== value.id)]
  await store.flushLibrary()
  if (!store.libraryError) {
    group.value = value.group
    filter.value = ''
    editing.value = undefined
  }
}
function remove() {
  const target = removing.value
  if (!target) return
  if (target === 'all') store.queryHistory = []
  else if (saved) store.savedQueries = store.savedQueries.filter(q => q.id !== target.id)
  else store.queryHistory = store.queryHistory.filter(q => q.id !== target.id)
  removing.value = undefined
  group.value = ''
  void store.flushLibrary()
}
</script>

<template>
  <QueryDesigner v-if="designer" :initial="designer.profileId" :database="designer.database" :start-id="designer.id" @close="emit('close')" />
  <AppDialog v-else :title="saved ? '已保存查询' : '查询历史'" wide @dismiss="emit('close')">
    <div class="prompt-body">
      <form v-if="rename!==undefined" @submit.prevent="renameGroup">
        <label>分组名称<input v-model="rename" maxlength="80" required autofocus /></label>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button class="button" type="button" @click="rename=undefined">取消</button>
          <button class="button primary" :disabled="!rename.trim() || groups.includes(rename.trim())">重命名分组</button>
        </footer>
      </form>
      <form v-else-if="editing" @submit.prevent="save">
        <div class="form-grid">
          <label>名称<input v-model.trim="editing.name" autofocus required maxlength="120" /></label>
          <label>分组<input v-model.trim="editing.group" list="query-groups" maxlength="80" /></label>
          <datalist id="query-groups"><option v-for="name in groups" :key="name">{{ name }}</option></datalist>
        </div>
        <label>SQL<textarea v-model="editing.sql" :readonly="!!editing.design" spellcheck="false" required /></label>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button type="button" class="button" @click="editing = undefined">取消</button>
          <button class="button primary" :disabled="!editing.name || !editing.sql.trim()">保存</button>
        </footer>
      </form>
      <template v-else-if="removing">
        <p>{{ removing === 'all' ? '清空全部查询历史？' : '移除此条查询？' }}</p>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button class="button" @click="removing = undefined">取消</button>
          <button class="button danger" @click="remove">确认移除</button>
        </footer>
      </template>
      <template v-else>
        <div class="library-tools">
          <input v-model="filter" autofocus type="search" aria-label="搜索查询" placeholder="搜索名称、SQL、连接或数据库" />
          <template v-if="saved">
            <select v-model="group" aria-label="查询分组"><option value="">全部分组</option>
              <option v-for="name in groups" :key="name" :value="name">{{ name }} ({{ store.savedQueries.filter(q=>q.group===name).length }})</option>
            </select>
            <button v-if="group" class="icon-button" title="重命名分组" aria-label="重命名分组" @click="rename=group"><AppIcon name="Pencil" /></button>
            <button v-if="selection?.trim()" class="button" @click="edit(undefined,true)">保存选中片段</button>
            <button class="button primary" :disabled="!state.sql.trim()" @click="edit()">保存当前查询</button>
          </template>
          <template v-else>
            <button class="button" :aria-pressed="slowest" @click="slowest = !slowest">最慢优先</button>
            <button class="button" :aria-pressed="store.recordHistory" @click="store.recordHistory = !store.recordHistory">{{ store.recordHistory ? '暂停记录' : '恢复记录' }}</button>
            <button class="button" :disabled="!store.queryHistory.length" @click="removing = 'all'">清空</button>
          </template>
        </div>
        <ul class="saved-items">
          <li v-for="item in items" :key="item.id">
            <button class="saved-item" :title="item.sql.slice(0, 500)" @click="reopen(item)">
              <span class="query-history-sql">{{ saved ? (item as SavedQuery).name : item.sql.slice(0, 240) }}</span>
              <span class="muted row-count">{{ [(item as SavedQuery).group, store.profileIndex.get(item.profileId)?.name, item.database, time.format(item.date)].filter(Boolean).join(' · ') }}</span>
              <span v-if="!saved && item.timings?.length" class="row-count">{{ durations(item) }}</span>
            </button>
            <button v-if="saved" class="icon-button" title="插入为代码片段" aria-label="插入为代码片段" @click="emit('insert',item.sql)"><AppIcon name="Code2" /></button>
            <button v-if="saved && (item as SavedQuery).design" class="icon-button" title="编辑图形化方案" aria-label="编辑图形化方案"
              :disabled="store.states[item.profileId] !== 'online'" @click="designer = item as SavedQuery"><AppIcon name="ListTree" /></button>
            <button v-if="saved" class="icon-button" :title="(item as SavedQuery).design ? '编辑名称和分组' : '编辑查询'" @click="edit(item)"><AppIcon name="Pencil" /></button>
            <button class="icon-button" title="移除查询" @click="removing = item"><AppIcon name="Trash2" /></button>
          </li>
        </ul>
        <p v-if="!items.length" class="empty-rows">{{ filter ? '没有匹配的查询' : '暂无查询' }}</p>
      </template>
      <p v-if="store.libraryError" class="error-text" role="alert">{{ store.libraryError }}</p>
    </div>
  </AppDialog>
</template>

<style scoped>
.library-tools, li { display: flex; align-items: center; gap: 6px; }
.library-tools button, li button.icon-button { flex: none; }
select, textarea { background: var(--panel); color: var(--text); border: 1px solid var(--line-deep); border-radius: var(--radius); }
select { height: var(--control); max-width: 180px; }
textarea { margin-top: 6px; width: 100%; height: min(38vh, 310px); font: 14px/1.5 Consolas, monospace; padding: 9px; }
</style>
