<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { editor } from 'monaco-editor'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type Profile, type QueryHistoryItem, type QueryResult, type QueryTabState } from '../model'
import { useWorkspace } from '../workspace'
import { createSqlSuggestions } from '../sql-suggestions'
import AppIcon from './AppIcon.vue'
import AppDialog from './AppDialog.vue'

const props = defineProps<{ state: QueryTabState; active: boolean; theme: 'light' | 'dark'; findKey?: number }>()
const emit = defineEmits<{ connect: [profile: Profile]; history: [query: QueryTabState] }>()
const store = useWorkspace()
const host = ref<HTMLElement>()
const scrollbox = ref<HTMLElement>()
const editorBox = ref<HTMLElement>()
const resultsBox = ref<HTMLElement>()
const resultsHeight = ref<number>()
const scroll = ref(0)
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
const showHistory = ref(false)
const historyFilter = ref('')
const fileAction = ref(false)
const fileNotice = ref('')
const fileError = ref<Failure>()
const timeFormat = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
const history = computed(() => {
  const keyword = historyFilter.value.trim().toLocaleLowerCase()
  return store.queryHistory.filter(item =>
    [item.sql, item.database, store.profileIndex.get(item.profileId)?.name].some(text => text?.toLocaleLowerCase().includes(keyword)))
})
const script = computed(() => selectedText.value || props.state.sql)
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
const start = computed(() => Math.max(0, Math.floor(scroll.value / 31) - 6))
const shown = computed(() => set.value?.rows.slice(start.value, start.value + 100) ?? [])
const footerGap = computed(() => Math.max(0, (set.value?.rows.length ?? 0) - start.value - shown.value.length) * 31)
const canRun = computed(() => online.value && databases.value.includes(props.state.database) && !!script.value.trim() && !running.value)

function changeProfile(event: Event) {
  const id = (event.target as HTMLSelectElement).value
  if (id === props.state.profileId) return
  props.state.profileId = id
  props.state.database = ''
  requestConnection()
}

function requestConnection() {
  if (profile.value && !online.value && !connecting.value) emit('connect', profile.value)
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
    if (!names.includes(props.state.database)) {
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
watch(selectedResult, () => {
  scroll.value = 0
  if (scrollbox.value) scrollbox.value.scrollTop = 0
})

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
    instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => void execute())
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
    const formatted = format(text, { language: dialects[profile.value?.engine ?? 'sqlServer'], keywordCase: 'upper' })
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

async function execute() {
  if (!canRun.value) return
  const request = crypto.randomUUID()
  const text = script.value
  const target = { profileId: props.state.profileId, database: props.state.database, sql: text }
  store.rememberQuery(target)
  running.value = request
  queryError.value = undefined
  result.value = undefined
  selectedResult.value = 0
  scroll.value = 0
  try {
    const output = await desktop.query(target.profileId, request, target.database, target.sql)
    if (alive) result.value = output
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
  if (sql.trim()) void saveFile(() => desktop.saveSql(sql), '已保存 SQL 文件')
}

function exportResult() {
  const current = set.value
  if (current) void saveFile(() => desktop.exportQueryCsv(current.columns, current.rows), '已导出当前结果')
}

function reopen(item: QueryHistoryItem) {
  showHistory.value = false
  emit('history', { sql: item.sql, database: item.database, profileId: item.profileId })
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
  <main class="work-content query-workspace" aria-label="SQL 查询">
    <div class="object-actions query-tools">
      <label>连接
        <select :value="state.profileId" :disabled="!!running" aria-label="查询连接" @change="changeProfile">
          <option value="">选择连接</option>
          <option v-for="item in store.profiles" :key="item.id" :value="item.id">{{ item.name }}</option>
        </select>
      </label>
      <button v-if="profile && !online" class="icon-button" type="button" :title="connecting ? '正在连接' : '打开连接'"
        aria-label="打开查询连接" :disabled="connecting" @click="requestConnection">
        <AppIcon :name="connecting ? 'LoaderCircle' : 'Plug'" :class="{ spinning: connecting }" />
      </button>
      <label>数据库
        <select v-model="state.database" :disabled="!online || loadingDatabases || !!running" aria-label="查询数据库">
          <option value="" disabled>{{ connecting ? '正在连接…' : loadingDatabases ? '正在加载…' : '选择数据库' }}</option>
          <option v-for="name in databases" :key="name" :value="name">{{ name }}</option>
        </select>
      </label>
      <span class="spacer"></span>
      <button class="icon-button" type="button" title="SQL 联想 (Ctrl+Space)" aria-label="SQL 联想"
        :disabled="!editorReady" @click="showSuggestions"><AppIcon name="Lightbulb" /></button>
      <button class="icon-button" type="button" title="查询历史" aria-label="查询历史" @click="showHistory = true"><AppIcon name="Clock3" /></button>
      <button class="icon-button" type="button" title="另存为 SQL 文件 (Ctrl+S)" aria-label="另存为 SQL 文件"
        :disabled="fileAction || !state.sql.trim()" @click="saveSql"><AppIcon name="Save" /></button>
      <button class="button" type="button" title="美化 SQL (Shift+Alt+F)" :disabled="!state.sql.trim()" @click="beautify">
        <AppIcon name="Code2" />美化
      </button>
      <button v-if="running" class="button" type="button" :disabled="stopping" @click="stop">
        <AppIcon name="X" />{{ stopping ? '正在停止' : '停止' }}
      </button>
      <button v-else class="button primary" type="button" :disabled="!canRun" title="执行 (Ctrl+Enter)" @click="execute">
        <AppIcon name="Play" />{{ selectedText ? '执行选中' : '执行全部' }}
      </button>
    </div>
    <div v-if="databaseError" class="inline-error" role="alert">
      <span>{{ databaseError.message }}</span><button class="button" type="button" @click="loadDatabases">重试</button>
    </div>
    <div ref="editorBox" class="query-editor">
      <div ref="host" class="monaco-host" :class="{ 'editor-fallback': editorError }"></div>
      <textarea v-if="editorError" v-model="state.sql" class="sql-fallback" aria-label="SQL 编辑器" spellcheck="false"
        @select="fallbackSelection" @keyup="fallbackSelection" @click="fallbackSelection"
        @keydown.ctrl.enter.prevent="execute" @keydown.ctrl.s.prevent="saveSql"></textarea>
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
            type="button" :aria-pressed="index === selectedResult" @click="selectedResult = index">结果 {{ index + 1 }}</button>
        </template>
        <span v-else>结果</span>
        <span class="spacer"></span>
        <span v-if="fileNotice" class="muted row-count" role="status">{{ fileNotice }}</span>
        <button v-if="set" class="icon-button" type="button" :disabled="fileAction" title="导出当前预览结果 CSV"
          aria-label="导出当前预览结果 CSV" @click="exportResult"><AppIcon name="Download" /></button>
        <span v-if="result" class="muted row-count query-summary">
          <template v-if="set">显示 {{ set.rows.length }} 行{{ set.truncated || result.omitted ? ' · 结果已截取' : '' }} · </template>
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
        <AppIcon name="CircleAlert" /><span><strong>{{ errorLabel((queryError || result?.error)!) }}</strong> · {{ (queryError || result?.error)?.message }}</span>
      </div>
      <div ref="scrollbox" class="object-scroll data-scroll" @scroll.passive="scroll = ($event.currentTarget as HTMLElement).scrollTop">
        <table v-if="set" class="object-table data-table" aria-label="查询数据">
          <thead><tr><th scope="col" class="data-row-number">行号</th><th v-for="(column, index) in set.columns" :key="index" scope="col" :title="column">{{ column }}</th></tr></thead>
          <tbody>
            <tr v-if="start" class="data-spacer" aria-hidden="true"><td :style="{ height: start * 31 + 'px' }" :colspan="set.columns.length + 1"></td></tr>
            <tr v-for="(row, index) in shown" :key="start + index">
              <th scope="row" class="data-row-number">{{ start + index + 1 }}</th>
              <td v-for="(cell, column) in row" :key="column"><span :class="{ 'data-null muted': cell === null }" :title="cell ?? undefined">{{ cell ?? 'NULL' }}</span></td>
            </tr>
            <tr v-if="footerGap" class="data-spacer" aria-hidden="true"><td :style="{ height: footerGap + 'px' }" :colspan="set.columns.length + 1"></td></tr>
          </tbody>
        </table>
      </div>
    </section>
    <AppDialog v-if="showHistory" title="本次会话的查询历史" @dismiss="showHistory = false">
      <div class="prompt-body">
        <label class="field-search history-search"><AppIcon name="Search" :size="14" />
          <input v-model="historyFilter" type="search" aria-label="搜索查询历史" placeholder="搜索 SQL、连接或数据库" />
        </label>
        <ul v-if="history.length" class="saved-items">
          <li v-for="item in history" :key="item.id">
            <button class="saved-item" type="button" :title="item.sql.slice(0, 300)" @click="reopen(item)">
              <span class="query-history-sql">{{ item.sql.slice(0, 240) }}</span>
              <span class="muted row-count">{{ store.profileIndex.get(item.profileId)?.name }} · {{ item.database }} · {{ timeFormat.format(item.date) }}</span>
            </button>
          </li>
        </ul>
        <p v-else class="empty-rows">{{ historyFilter ? '没有匹配的记录' : '本次会话暂无查询记录' }}</p>
      </div>
    </AppDialog>
  </main>
</template>
