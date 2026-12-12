<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import { desktop } from '../desktop'
import { failure, type Engine } from '../model'
import { columnTypes, createTableSql, supportsTypeSize, type NewTableColumn } from '../table-design'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'

const props = defineProps<{ profileId: string; engine: Engine; database: string; initialSchema?: string }>()
const emit = defineEmits<{ close: []; created: [name: string, schema: string | null] }>()

let nextId = 0
function blankColumn() {
  return { id: ++nextId, name: '', comment: '', dataType: columnTypes[props.engine][0], dimensions: '', nullable: true, primary: false }
}

const name = ref('')
const schema = ref(props.initialSchema ?? '')
const schemas = ref<string[]>([])
const rows = ref<Array<NewTableColumn & { id: number }>>([blankColumn()])
const grid = ref<HTMLElement>()
const preview = ref('')
const error = ref('')
const loadingSchemas = ref(false)
const applying = ref(false)

async function loadSchemas() {
  if (props.engine === 'mysql') return
  loadingSchemas.value = true
  error.value = ''
  try {
    schemas.value = await desktop.catalog(props.profileId, { level: 'schemas', database: props.database })
    const preferred = props.engine === 'sqlServer' ? 'dbo' : 'public'
    if (!schemas.value.includes(schema.value)) {
      schema.value = schemas.value.includes(preferred) ? preferred : schemas.value[0] ?? ''
    }
    if (!schema.value) error.value = '当前数据库没有可用的架构。'
  } catch (cause) {
    error.value = failure(cause).message
  } finally {
    loadingSchemas.value = false
  }
}
onMounted(loadSchemas)

async function insertRow(index: number) {
  const row = blankColumn()
  rows.value.splice(index, 0, row)
  await nextTick()
  grid.value?.querySelector<HTMLInputElement>(`[data-name-row="${row.id}"]`)?.focus()
}

function targetSchema() {
  return props.engine === 'mysql' ? null : schema.value
}

function prepare() {
  if (preview.value || loadingSchemas.value) return
  error.value = ''
  try {
    preview.value = createTableSql(props.engine, { database: props.database, schema: targetSchema(), name: name.value }, rows.value)
  } catch (cause) {
    error.value = failure(cause).message
  }
}

async function createTable() {
  if (applying.value || !preview.value) return
  applying.value = true
  error.value = ''
  try {
    const result = await desktop.query(props.profileId, crypto.randomUUID(), props.database, preview.value)
    if (result.error) throw result.error
    emit('created', name.value.trim(), targetSchema())
  } catch (cause) {
    error.value = failure(cause).message
  } finally {
    applying.value = false
  }
}

function edit() {
  preview.value = ''
  error.value = ''
}
</script>

<template>
  <AppDialog title="新建表" wide :busy="applying" @dismiss="!applying && emit('close')">
    <form class="prompt-body" @submit.prevent="prepare">
      <div v-show="!preview">
        <div class="form-grid">
          <label>表名<input v-model="name" required autofocus /></label>
          <label v-if="engine === 'mysql'">数据库<input :value="database" readonly /></label>
          <label v-else>架构
            <select v-model="schema" required :disabled="loadingSchemas">
              <option value="" disabled>{{ loadingSchemas ? '正在加载…' : '选择架构' }}</option>
              <option v-for="item in schemas" :key="item">{{ item }}</option>
            </select>
          </label>
        </div>
        <div ref="grid" class="create-table-scroll">
          <table class="object-table create-table-grid" aria-label="新表字段">
            <thead><tr>
              <th scope="col">字段名</th><th scope="col">数据类型</th><th scope="col">长度 / 精度</th>
              <th scope="col">允许 NULL</th><th scope="col">主键</th><th scope="col">备注</th><th scope="col">操作</th>
            </tr></thead>
            <tbody>
              <tr v-for="(row, index) in rows" :key="row.id">
                <td><input v-model="row.name" required :aria-label="`第 ${index + 1} 行字段名`" :data-name-row="row.id" /></td>
                <td>
                  <select v-model="row.dataType" :aria-label="`第 ${index + 1} 行数据类型`" @change="row.dimensions = ''">
                    <option v-for="type in columnTypes[engine]" :key="type">{{ type }}</option>
                  </select>
                </td>
                <td><input v-if="supportsTypeSize(engine, row.dataType)" v-model="row.dimensions"
                  :aria-label="`第 ${index + 1} 行长度或精度`" :placeholder="row.dataType.split('(')[1]?.split(')')[0]" /></td>
                <td><input type="checkbox" :checked="row.nullable && !row.primary" :disabled="row.primary"
                  :aria-label="`第 ${index + 1} 行允许 NULL`" @change="row.nullable = ($event.target as HTMLInputElement).checked" /></td>
                <td><input v-model="row.primary" type="checkbox" :aria-label="`第 ${index + 1} 行主键`" /></td>
                <td><input v-model="row.comment" :aria-label="`第 ${index + 1} 行备注`" :title="row.comment" /></td>
                <td class="structure-actions">
                  <button class="icon-button" type="button" title="在当前行上方插入字段" :aria-label="`在第 ${index + 1} 行上方插入字段`"
                    @click="insertRow(index)"><AppIcon name="ArrowUp" /></button>
                  <button class="icon-button" type="button" title="移除字段" :aria-label="`移除第 ${index + 1} 行`"
                    :disabled="rows.length === 1" @click="rows.splice(index, 1)"><AppIcon name="Trash2" /></button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <div class="object-actions create-table-tools">
          <button class="toolbar-button" type="button" @click="insertRow(rows.length)"><AppIcon name="Plus" />新增字段</button>
          <button v-if="engine !== 'mysql' && !loadingSchemas && !schemas.length" class="toolbar-button" type="button" @click="loadSchemas">重试读取架构</button>
        </div>
      </div>
      <pre v-if="preview" class="ddl-preview design-preview" aria-label="建表 SQL">{{ preview }}</pre>
      <p v-if="error" class="error-text" role="alert">{{ error }}</p>
      <footer class="dialog-actions">
        <span class="spacer"></span>
        <button v-if="preview" class="button" type="button" :disabled="applying" @click="edit">返回编辑</button>
        <button v-else class="button" type="button" @click="emit('close')">取消</button>
        <button v-if="preview" class="button primary" type="button" :disabled="applying"
          @click="createTable">{{ applying ? '正在创建…' : '创建表' }}</button>
        <button v-else class="button primary" type="submit" :disabled="loadingSchemas || (engine !== 'mysql' && !schema)">预览 SQL</button>
      </footer>
    </form>
  </AppDialog>
</template>
