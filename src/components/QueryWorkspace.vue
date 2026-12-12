<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { editor } from 'monaco-editor'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type Profile, type QueryResult, type QueryTabState } from '../model'
import { useWorkspace } from '../workspace'
import { createSqlSuggestions } from '../sql-suggestions'
import PlanGraph from './PlanGraph.vue'
import DataGrid from './DataGrid.vue'
import AppIcon from './AppIcon.vue'
import QueryLibrary from './QueryLibrary.vue'
import AppDialog from './AppDialog.vue'
import { currentStatement, errorLocation, parameterQuery } from '../query-range'

const props = defineProps<{ detached?:boolean; state: QueryTabState; active: boolean; theme: 'light' | 'dark'; findKey?: number }>()
const emit = defineEmits<{ saved:[sql:string]; connect: [profile: Profile]; history: [query: QueryTabState] }>()
const store = useWorkspace()
function executionKey(event:KeyboardEvent) {
  const useF8 = store.preferences.shortcut==='F8'
  const matches = useF8 ? event.key==='F8' && !event.ctrlKey : event.key==='Enter' && event.ctrlKey
  if (!matches || event.isComposing || event.altKey || document.querySelector('dialog[open]')) return
  event.preventDefault()
  event.stopPropagation()
  if (!event.repeat) void execute(event.shiftKey ? 'all':'current')
}
const host = ref<HTMLElement>()
const editorBox = ref<HTMLElement>()
const resultsBox = ref<HTMLElement>()
const resultsHeight = ref<number>()
const editorReady = ref(false)
const editorError = ref(false)
const loadingDatabases = ref(false)
const databases = ref<string[]>([])
const databaseError = ref<Failure>()
const queryError = ref<Failure>()
const running = ref('')
const stopping = ref(false)
const formattedError = ref('')
const result = ref<QueryResult>()
const selectedResult = ref(0)
const selectedText = ref('')
const showTabs = ref(false)
const tabFilter = ref('')
const matches = computed(() => store.tabs.filter(t => t.query &&
  [t.title,t.group || '',t.query.database,t.query.sql].some(s => s.toLowerCase().includes(tabFilter.value.trim().toLowerCase()))))
const parameters = ref<{ names:string[]; values:string[]; run:(v:string[])=>void }>()
function insertSnippet(text:string) {
  showHistory.value = false
  const selection = instance?.getSelection()
  if (instance && selection) {
    instance.pushUndoStop()
    instance.executeEdits('snippet',[{range:selection,text}])
    instance.pushUndoStop()
    instance.focus()
  } else if (fallback.value) {
    fallback.value.setRangeText(text)
    props.state.sql = fallback.value.value
  }
}
const showHistory = ref(false)
const libraryMode = ref<'history' | 'saved'>('history')
const fallback = ref<HTMLTextAreaElement>()
const location = ref<ReturnType<typeof errorLocation>>()
const planResult = ref(false)
const graph = ref(false)
const search = ref('')
const searchColumn = ref(-1)
const sort = ref<{ col: number; descending: boolean } | null>(null)
const collator = new Intl.Collator('zh-CN', { numeric: true })
const fileAction = ref(false)
const fileNotice = ref('')
const fileError = ref<Failure>()
function library(mode: 'history' | 'saved') {
  libraryMode.value = mode
  showHistory.value = true
}
let editorApi: typeof import('../monaco')['monaco'] | undefined
let instance: editor.IStandaloneCodeEditor | undefined
let model: editor.ITextModel | undefined
let completionProvider: { dispose(): void } | undefined
let alive = true
let generation = 0
const profile = computed(() => store.profileIndex.get(props.state.profileId))
const connectionState = computed(() => profile.value && store.states[profile.value.id])
const online = computed(() => connectionState.value === 'online')
const connecting = computed(() => connectionState.value === 'connecting')
const suggestions = createSqlSuggestions()
const queryScope = () => ({
  engine: profile.value?.engine ?? 'sqlServer' as const,
  profileId: online.value ? props.state.profileId : '',
  database: online.value ? props.state.database : '',
  databases: online.value ? databases.value : [],
})
const language = computed(() => profile.value?.engine === 'mysql' ? 'mysql' : profile.value?.engine === 'postgres' ? 'pgsql' : 'sql')
const set = computed(() => result.value?.sets[selectedResult.value])

watch(set, () => {
  search.value = ''
  searchColumn.value = -1
  sort.value = null
})
const visible = computed(() => {
  if (!set.value) return
  const { columns, rows } = set.value
  const keyword = search.value.toLocaleLowerCase()
  const filtered = keyword ? rows.filter(row => row.some((cell, i) =>
    (searchColumn.value < 0 || searchColumn.value === i) && (cell ?? 'NULL').toLocaleLowerCase().includes(keyword))) : rows
  if (!sort.value) return { columns, rows: filtered }
  const { col, descending } = sort.value
  return { columns, rows: [...filtered].sort((a, b) => {
    const left = a[col], right = b[col]
    if (left === null || right === null) return Number(left === null) - Number(right === null)
    return collator.compare(left, right) * (descending ? -1 : 1)
  }) }
})
function sortResult(_name: string, _append: boolean, col: number) {
  sort.value = sort.value?.col !== col ? { col, descending: false }
    : sort.value.descending ? null : { col, descending: true }
}
function release(value?: QueryResult) {
  for (const item of value?.sets ?? []) {
    if (item.csvId) void desktop.releaseCsv(item.csvId).catch(() => {})
  }
}
watch(result, (_, previous) => {
  release(previous)
  fileNotice.value = ''
  fileError.value = undefined
}, { flush: 'sync' })
watch(() => props.state.sql, () => { location.value = undefined })
const canRun = computed(() => online.value && databases.value.includes(props.state.database) && !!props.state.sql.trim() && !running.value)

function changeProfile(event: Event) {
  const id = (event.target as HTMLSelectElement).value
  if (id === props.state.profileId) return
  props.state.profileId = id
  props.state.database = ''
  requestConnection()
}

function requestConnection() {
  if (!props.detached && profile.value && !online.value && !connecting.value) emit('connect', profile.value)
}

async function loadDatabases() {
  const token = ++generation
  databases.value = []
  databaseError.value = undefined
  loadingDatabases.value = false
  if (!online.value || !profile.value) return
  loadingDatabases.value = true
  const selected = profile.value
  try {
    const names = await desktop.catalog(selected.id, { level: 'databases' })
    if (token !== generation || !alive) return
    databases.value = names
    if (!props.state.database) {
      const initial = selected.database || ({ sqlServer: 'master', postgres: 'postgres', mysql: '' }[selected.engine])
      props.state.database = names.includes(initial) ? initial : ''
    }
  } catch (error) {
    if (token === generation) databaseError.value = failure(error)
  } finally {
    if (token === generation) loadingDatabases.value = false
  }
}

watch([() => props.state.profileId, online], () => void loadDatabases(), { immediate: true })
watch([() => props.state.profileId, online], () => suggestions.clear())
watch([() => props.state.database, online, () => props.active], () => {
  if (props.active && online.value && editorReady.value) suggestions.preload(queryScope())
})
watch([() => props.state.profileId, () => props.state.database], () => {
  result.value = undefined
  queryError.value = undefined
  selectedResult.value = 0
})
watch(language, value => { if (editorApi && model) editorApi.editor.setModelLanguage(model, value) })
watch(() => props.theme, value => editorApi?.editor.setTheme(value === 'dark' ? 'vs-dark' : 'vs'))
watch(() => props.active, active => { if (active) requestAnimationFrame(() => instance?.layout()) })
watch(() => props.findKey, () => { if (props.active) void instance?.getAction('actions.find')?.run() })
onMounted(async () => {
  try {
    const [{ monaco }, { registerSqlSuggestions }] = await Promise.all([
      import('../monaco'), import('../monaco-sql-suggestions'),
    ])
    if (!alive || !host.value) return
    editorApi = monaco
    model = monaco.editor.createModel(props.state.sql, language.value)
    instance = monaco.editor.create(host.value, {
      model, automaticLayout: true, ariaLabel: 'SQL 编辑器', theme: props.theme === 'dark' ? 'vs-dark' : 'vs',
      fontSize: 14, minimap: { enabled: false }, scrollBeyondLastLine: false, editContext: false,
      wordBasedSuggestions: 'off', quickSuggestions: { other: 'on', comments: 'off', strings: 'off' },
      quickSuggestionsDelay: 130, acceptSuggestionOnCommitCharacter: false,
      suggest: { insertMode: 'replace', matchOnWordStartOnly: false, showIcons: false },
      padding: { top: 9 }, scrollbar: { alwaysConsumeMouseWheel: false },
    })
    completionProvider = registerSqlSuggestions(monaco, model, queryScope, suggestions, () => alive && props.active)
    instance.onDidChangeModelContent(() => {
      props.state.sql = model?.getValue() || ''
      formattedError.value = ''
    })
    instance.onDidChangeCursorSelection(() => {
      const range = instance?.getSelection()
      selectedText.value = range && model ? model.getValueInRange(range) : ''
    })
    if (!props.detached) instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyF, () => { showTabs.value = true })
    instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => void saveSql())
    instance.addCommand(monaco.KeyMod.Shift | monaco.KeyMod.Alt | monaco.KeyCode.KeyF, () => void beautify())
    editorReady.value = true
    if (props.active) {
      if (online.value) suggestions.preload(queryScope())
      instance.focus()
    }
  } catch {
    if (alive) editorError.value = true
  }
})

onBeforeUnmount(() => {
  alive = false
  release(result.value)
  if (running.value) void desktop.cancel(running.value).catch(() => {})
  completionProvider?.dispose()
  instance?.dispose()
  model?.dispose()
})

function showSuggestions() {
  instance?.focus()
  instance?.trigger('datapilot', 'editor.action.triggerSuggest', {})
}

function fallbackSelection(event: Event) {
  const input = event.target as HTMLTextAreaElement
  selectedText.value = input.value.slice(input.selectionStart, input.selectionEnd)
}

const dialects = { mysql: 'mysql', postgres: 'postgresql', sqlServer: 'transactsql' } as const
async function beautify() {
  const text = props.state.sql
  if (!text.trim()) return
  formattedError.value = ''
  try {
    const { format } = await import('sql-formatter')
    if (!alive || text !== props.state.sql) return
    const formatted = format(text, { language: dialects[profile.value?.engine ?? 'sqlServer'], keywordCase: store.preferences.keywordCase, tabWidth:store.preferences.indent })
    if (instance && model) {
      instance.pushUndoStop()
      instance.executeEdits('format-sql', [{ range: model.getFullModelRange(), text: formatted }])
      instance.pushUndoStop()
      instance.focus()
    } else if (formatted !== text) {
      props.state.sql = formatted
      selectedText.value = ''
    }
  } catch {
    formattedError.value = '无法美化当前 SQL，请检查语法。'
  }
}

function jump() {
  if (!location.value) return
  const { offset } = location.value
  if (instance && model) {
    const position = model.getPositionAt(offset)
    instance.setPosition(position)
    instance.revealPositionInCenter(position)
    instance.focus()
  } else {
    fallback.value?.focus()
    fallback.value?.setSelectionRange(offset, offset)
  }
}

async function execute(mode: 'current' | 'all' | 'plan' = 'current') {
  if (!canRun.value || !profile.value) return
  const source = model?.getValue() ?? props.state.sql
  const range = instance?.getSelection()
  const start = range && model ? model.getOffsetAt(range.getStartPosition()) : fallback.value?.selectionStart ?? 0
  const end = range && model ? model.getOffsetAt(range.getEndPosition()) : fallback.value?.selectionEnd ?? start
  let part
  try {
    part = mode === 'all' ? { text: source, start: 0 }
      : end > start ? { text: source.slice(start, end), start }
        : currentStatement(source, start, profile.value.engine)
  } catch (cause) {
    formattedError.value = failure(cause).message
    return
  }
  if (!part.text.trim()) return
  try {
    const parsed = parameterQuery(part.text,profile.value.engine)
    if (parsed.names.length) {
      if (mode === 'plan') throw Error('参数查询暂不支持估算计划')
      const {profileId,database} = props.state
      parameters.value = { names:parsed.names, values:parsed.names.map(()=>''), run(values) {
        parameters.value = undefined
        if (!canRun.value || props.state.profileId !== profileId || props.state.database !== database || props.state.sql !== source) {
          formattedError.value = '查询上下文已变化，请重新执行'
          return
        }
        void submitQuery(mode,source,part,parsed.text,values)
      }}
      return
    }
  } catch(e) { formattedError.value = failure(e).message; return }
  await submitQuery(mode,source,part,part.text)
}
async function submitQuery(mode:string,source:string,part:{text:string;start:number},sql:string,values?:string[]) {
  const request = crypto.randomUUID()
  const target = { profileId: props.state.profileId, database: props.state.database, sql: part.text }
  const historyId = mode !== 'plan' ? store.rememberQuery(target) : undefined
  running.value = request
  queryError.value = location.value = result.value = undefined
  formattedError.value = ''
  selectedResult.value = 0
  graph.value = planResult.value = mode === 'plan'
  try {
    const run = mode === 'plan' ? desktop.plan : desktop.query
    const output = values ? await desktop.query(target.profileId,request,target.database,sql,values)
      : await run(target.profileId, request, target.database, sql)
    if (historyId && !output.error) store.recordDuration(historyId,output.elapsedMs)
    if (!alive || props.state.database !== target.database || props.state.profileId !== target.profileId) {
      release(output)
      return
    }
    result.value = output
    if (source === props.state.sql && mode !== 'plan') location.value = errorLocation(source, part.start, part.text, output)
    if (/\b(?:create|alter|drop|rename)\b/i.test(target.sql)) suggestions.clear()
  } catch (error) {
    if (alive) queryError.value = failure(error)
  } finally {
    running.value = ''
    stopping.value = false
  }
}

async function saveFile(write: () => Promise<boolean>, message: string) {
  if (fileAction.value) return
  fileAction.value = true
  fileError.value = undefined
  fileNotice.value = ''
  try {
    if (await write()) fileNotice.value = message
  } catch (cause) {
    fileError.value = failure(cause)
  } finally {
    fileAction.value = false
  }
}

function saveSql() {
  const sql = props.state.sql
  if (sql.trim()) void saveFile(async () => {
    const ok = await desktop.saveSql(sql)
    if (ok) emit('saved',sql)
    return ok
  }, '已保存 SQL 文件')
}

function exportResult(full = false) {
  const current = set.value
  const preview = visible.value
  if (!current || !preview || (full && result.value?.error)) return
  if (full && current.csvId) {
    const id = current.csvId
    void saveFile(() => desktop.fullCsv(id), '已导出完整结果')
  } else if (!full || !current.truncated) {
    const data = full ? current : preview
    void saveFile(() => desktop.exportQueryCsv(data.columns, data.rows), full ? '已导出完整结果' : '已导出当前显示结果')
  }
}

async function stop() {
  if (stopping.value || !running.value) return
  stopping.value = true
  try { await desktop.cancel(running.value) }
  catch (error) { queryError.value = failure(error); stopping.value = false }
}

const RESULT_MIN = 90
const EDITOR_MIN = 105

function resultLimit(current: number) {
  return Math.max(RESULT_MIN, current + (editorBox.value?.getBoundingClientRect().height ?? 0) - EDITOR_MIN)
}

function resizeResults(event: PointerEvent) {
  if (event.button !== 0) return
  event.preventDefault()
  const separator = event.currentTarget as HTMLElement
  const startY = event.clientY
  const startHeight = resultsBox.value?.getBoundingClientRect().height ?? 0
  const limit = resultLimit(startHeight)
  separator.setPointerCapture(event.pointerId)
  const move = (moveEvent: PointerEvent) => {
    resultsHeight.value = Math.round(Math.min(limit, Math.max(RESULT_MIN, startHeight + startY - moveEvent.clientY)))
  }
  const finish = () => {
    separator.removeEventListener('pointermove', move)
    separator.removeEventListener('lostpointercapture', finish)
  }
  separator.addEventListener('pointermove', move)
  separator.addEventListener('lostpointercapture', finish)
}

function stepResults(delta: number) {
  const current = resultsHeight.value ?? resultsBox.value?.getBoundingClientRect().height ?? 0
  resultsHeight.value = Math.round(Math.min(resultLimit(current), Math.max(RESULT_MIN, current + delta)))
}
</script>

<template>
  <main @keydown.capture="executionKey" class="work-content query-workspace" aria-label="SQL 查询">
    <div class="object-actions query-tools">
      <label>连接
        <select :value="state.profileId" :disabled="detached || !!running" aria-label="查询连接" @change="changeProfile">
          <option value="">选择连接</option>
          <option v-for="item in store.profiles" :key="item.id" :value="item.id">{{ item.name }}</option>
        </select>
      </label>
      <button v-if="!detached && profile && !online" class="icon-button" type="button" :title="connecting ? '正在连接' : '打开连接'"
        aria-label="打开查询连接" :disabled="connecting" @click="requestConnection">
        <AppIcon :name="connecting ? 'LoaderCircle' : 'Plug'" :class="{ spinning: connecting }" />
      </button>
      <label>数据库
        <select v-model="state.database" :disabled="!online || loadingDatabases || !!running" aria-label="查询数据库">
          <option value="" disabled>{{ connecting ? '正在连接…' : loadingDatabases ? '正在加载…' : '选择数据库' }}</option>
          <option v-if="state.database && !databases.includes(state.database)" :value="state.database" disabled>
            {{ state.database }}{{ online && !loadingDatabases ? '（不可用）' : '' }}
          </option>
          <option v-for="name in databases" :key="name" :value="name">{{ name }}</option>
        </select>
      </label>
      <span class="spacer"></span>
      <button class="icon-button" type="button" title="SQL 联想 (Ctrl+Space)" aria-label="SQL 联想"
        :disabled="!editorReady" @click="showSuggestions"><AppIcon name="Lightbulb" /></button>
      <span v-if="detached" class="muted">{{ online ? '查询副本' : '请在主窗口连接' }}</span>
      <template v-else>
      <button class="icon-button" type="button" title="搜索查询标签 (Ctrl+Shift+F)" aria-label="搜索查询标签" @click="showTabs=true"><AppIcon name="Search" /></button>
      <button class="icon-button" type="button" title="查询历史" aria-label="查询历史" @click="library('history')"><AppIcon name="Clock3" /></button>
      <button class="icon-button" type="button" title="已保存查询" aria-label="已保存查询" @click="library('saved')"><AppIcon name="FolderOpen" /></button>
      </template>
      <button class="icon-button" type="button" title="另存为 SQL 文件 (Ctrl+S)" aria-label="另存为 SQL 文件"
        :disabled="fileAction || !state.sql.trim()" @click="saveSql"><AppIcon name="Save" /></button>
      <button class="button" type="button" title="美化 SQL (Shift+Alt+F)" :disabled="!state.sql.trim()" @click="beautify">
        <AppIcon name="Code2" />美化
      </button>
      <button v-if="running" class="button" type="button" :disabled="stopping" @click="stop">
        <AppIcon name="X" />{{ stopping ? '正在停止' : '停止' }}
      </button>
      <template v-else>
        <button type="button" class="icon-button" title="查看估算执行计划" aria-label="查看执行计划" :disabled="!canRun" @click="execute('plan')"><AppIcon name="ListTree" /></button>
        <button class="button" type="button" :disabled="!canRun" :title="store.preferences.shortcut==='F8' ? '执行全部 (Shift+F8)' : '执行全部 (Ctrl+Shift+Enter)'" @click="execute('all')">执行全部</button>
        <button class="button primary" type="button" :disabled="!canRun" :title="'执行选中或当前语句 ('+store.preferences.shortcut+')'" @click="execute()">
          <AppIcon name="Play" />{{ selectedText ? '执行选中' : '执行当前' }}
        </button>
      </template>
    </div>
    <div v-if="databaseError" class="inline-error" role="alert">
      <span>{{ databaseError.message }}</span><button class="button" type="button" @click="loadDatabases">重试</button>
    </div>
    <div ref="editorBox" class="query-editor">
      <div ref="host" class="monaco-host" :class="{ 'editor-fallback': editorError }"></div>
      <textarea ref="fallback" v-if="editorError" v-model="state.sql" class="sql-fallback" aria-label="SQL 编辑器" spellcheck="false"
        @select="fallbackSelection" @keyup="fallbackSelection" @click="fallbackSelection"
        @keydown.ctrl.s.prevent="saveSql"></textarea>
      <span v-else-if="!editorReady" class="query-loading muted" role="status">正在加载编辑器</span>
    </div>
    <div v-if="formattedError" class="inline-error" role="alert">{{ formattedError }}</div>
    <div class="query-splitter" role="separator" tabindex="0" aria-orientation="horizontal" aria-label="调整查询结果高度"
      @pointerdown="resizeResults" @keydown.up.prevent="stepResults(12)" @keydown.down.prevent="stepResults(-12)"></div>
    <section ref="resultsBox" class="query-results" aria-label="查询结果"
      :style="resultsHeight ? { flex: `0 0 ${resultsHeight}px` } : undefined">
      <div class="object-actions query-results-toolbar">
        <span v-if="running" role="status"><AppIcon name="LoaderCircle" class="spinning" /> 正在执行</span>
        <template v-else-if="result?.sets.length">
          <button v-for="(_, index) in result.sets" :key="index" class="toolbar-button" :class="{ 'result-active': index === selectedResult }"
            type="button" :aria-pressed="index === selectedResult" @click="selectedResult = index">{{ planResult ? '执行计划' : '结果' }} {{ index + 1 }}</button>
        </template>
        <span v-else>结果</span>
        <button v-if="set && planResult" class="toolbar-button" :aria-pressed="graph" @click="graph = !graph; search = ''; sort = null"><AppIcon name="ListTree" />计划图</button>
        <span class="spacer"></span>
        <template v-if="set && !graph">
          <select v-model="searchColumn" aria-label="筛选结果列"><option :value="-1">全部列</option>
            <option v-for="(name, i) in set.columns" :key="i" :value="i">{{ name || '列 ' + (i + 1) }}</option>
          </select>
          <input v-model="search" type="search" aria-label="筛选已加载结果" placeholder="筛选已加载结果" />
        </template>
        <span v-if="fileNotice" class="muted row-count" role="status">{{ fileNotice }}</span>
        <button v-if="set" class="icon-button" type="button" :disabled="fileAction" title="导出当前预览结果 CSV"
          aria-label="导出当前预览结果 CSV" @click="exportResult()"><AppIcon name="Download" /></button>
        <button v-if="set && !result?.error && (set.truncated || search || sort)" class="button" type="button" :disabled="fileAction || (set.truncated && !set.csvId)"
          :title="set.truncated && !set.csvId ? '完整结果缓存不可用' : '按原始顺序导出当前结果集全部行，不含本地筛选'" @click="exportResult(true)">导出全部</button>
        <span v-if="result" class="muted row-count query-summary">
          <template v-if="set">显示 {{ visible?.rows.length }}{{ search || set.truncated ? ' / ' + (set.rowCount ?? set.rows.length) : '' }} 行{{ set.truncated || result.omitted ? ' · 结果已截取' : '' }} · </template>
          <template v-else-if="result.affectedRows !== null">影响 {{ result.affectedRows }} 行 · </template>
          <template v-else-if="!result.error">执行完成 · </template>
          {{ result.elapsedMs }} 毫秒
        </span>
      </div>
      <div v-if="fileError" class="inline-error" role="alert">
        <AppIcon name="CircleAlert" /><span>{{ errorLabel(fileError) }} · {{ fileError.message }}</span>
        <button class="icon-button" type="button" aria-label="关闭提示" @click="fileError = undefined"><AppIcon name="X" /></button>
      </div>
      <div v-if="queryError || result?.error" class="inline-error" role="alert">
        <button v-if="location" type="button" class="button" @click="jump">{{ location.label }}</button>
        <AppIcon name="CircleAlert" /><span><strong>{{ errorLabel((queryError || result?.error)!) }}</strong> · {{ (queryError || result?.error)?.message }}</span>
      </div>
      <PlanGraph v-if="set && graph" :data="set" />
      <DataGrid v-else-if="visible" label="查询数据" :data="visible" :local-sort="sort" @sort="sortResult">
        <p class="empty-rows">{{ search ? '没有匹配的结果' : '没有数据' }}</p>
      </DataGrid>
      <div v-else class="object-scroll"></div>
    </section>
    <AppDialog v-if="parameters" title="查询参数" @dismiss="parameters=undefined">
      <form class="prompt-body" @submit.prevent="parameters.run(parameters.values)">
        <label v-for="(name,i) in parameters.names" :key="name">{{ name }}<input v-model="parameters.values[i]" :autofocus="!i" autocomplete="off" /></label>
        <footer class="dialog-actions"><span class="spacer"></span><button class="button primary">执行查询</button></footer>
      </form>
    </AppDialog>
    <AppDialog v-if="showTabs" title="搜索查询标签" wide @dismiss="showTabs=false">
      <div class="prompt-body">
        <input v-model="tabFilter" @keydown.esc.prevent.stop="showTabs=false" autofocus type="search" placeholder="标签、数据库或 SQL" @keydown.enter.prevent="matches.length && (store.active=matches[0].node.id,showTabs=false)" />
        <ul class="saved-items"><li v-for="t in matches" :key="t.node.id">
          <button class="saved-item" @click="store.active=t.node.id; showTabs=false">
            <strong>{{ t.title }} · {{ t.query?.database }}</strong>
            <span class="query-history-sql">{{ t.query?.sql.slice(0,240) }}</span>
          </button>
        </li></ul>
        <p v-if="!matches.length" class="empty-rows">没有匹配的查询</p>
      </div>
    </AppDialog>
    <QueryLibrary v-if="showHistory" :selection="selectedText" @insert="insertSnippet" :state="state" :mode="libraryMode" @close="showHistory = false" @open="emit('history', $event)" />
  </main>
</template>

<style scoped>
.query-results-toolbar > :is(input, select) { background: var(--panel); color: var(--text); border: 1px solid var(--line-deep); height: 28px; border-radius: var(--radius); padding: 0 6px; }
.query-results-toolbar > select { max-width: 120px; }
.query-results-toolbar > input { width: 155px; flex: none; }
.query-results-toolbar > .button { flex: none; }
</style>
