<script setup lang="ts">
import { ref, watch } from 'vue'
import { desktop } from '../desktop'
import { failure, type CatalogNode } from '../model'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ node: CatalogNode; size: string }>()
defineEmits<{ close: []; structure: [] }>()
const showSql = ref(false)
const sql = ref('')
const error = ref('')
const copied = ref(false)

watch([showSql, () => props.node], async ([visible, node], _, onCleanup) => {
  let current = true
  onCleanup(() => { current = false })
  error.value = sql.value = ''
  copied.value = false
  if (!visible || !node.database || !node.profileId) return
  try {
    const result = await desktop.tableDdl(node.profileId, {
      database: node.database, schema: node.schema ?? null, name: node.label,
    })
    if (current) sql.value = result
  } catch (cause) {
    if (current) error.value = failure(cause).message
  }
})

async function copy() {
  try {
    await navigator.clipboard.writeText(sql.value)
    copied.value = true
    error.value = ''
  } catch {
    error.value = '复制失败，请手动选择文本'
  }
}
</script>

<template>
  <aside class="inspector" aria-label="表信息">
    <div class="object-actions">
      <button class="button" :aria-pressed="!showSql" @click="showSql = false">属性</button>
      <button class="button" :aria-pressed="showSql" @click="showSql = true">DDL</button>
      <span class="spacer"></span>
      <button v-if="sql" class="icon-button" title="复制 DDL" aria-label="复制 DDL" @click="copy"><AppIcon :name="copied ? 'Check' : 'Copy'" /></button>
      <button class="icon-button" title="查看表结构" aria-label="查看表结构" @click="$emit('structure')"><AppIcon name="Columns3" /></button>
      <button class="icon-button" title="关闭表信息" aria-label="关闭表信息" @click="$emit('close')"><AppIcon name="X" /></button>
    </div>
    <p v-if="error" role="alert">{{ error }}</p>
    <pre v-if="showSql && (!error || sql)">{{ sql || '正在加载…' }}</pre>
    <dl v-if="!showSql">
      <dt>表名</dt><dd>{{ node.label }}</dd>
      <dt>数据库</dt><dd>{{ node.database }}</dd>
      <template v-if="node.schema"><dt>架构</dt><dd>{{ node.schema }}</dd></template>
      <dt>估算行数</dt><dd>{{ node.info?.rows ?? '—' }}</dd>
      <dt>占用空间</dt><dd>{{ size }}</dd>
      <template v-if="node.info?.created"><dt>创建时间</dt><dd>{{ node.info.created }}</dd></template>
      <dt>备注</dt><dd>{{ node.info?.comment || '—' }}</dd>
    </dl>
  </aside>
</template>

<style scoped>
.inspector { flex: 0 0 min(55%, var(--info-width)); overflow: auto; border-left: 1px solid var(--line); background: var(--panel); }
.object-actions { padding: 0 7px; gap: 3px; }
dl, pre, p { margin: 14px; overflow-wrap: anywhere; user-select: text; white-space: pre-wrap; }
dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 12px; }
dt { color: var(--muted); }
dd { margin: 0; }
</style>
