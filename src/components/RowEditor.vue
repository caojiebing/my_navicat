<script setup lang="ts">
import { computed, ref } from 'vue'
import { desktop } from '../desktop'
import { errorLabel, failure, type Failure, type Relation, type RowEdit, type TablePage } from '../model'
import { validateJson } from '../field-input'
import FieldInput from './FieldInput.vue'
import AppDialog from './AppDialog.vue'

const props = defineProps<{ profileId: string; table: Relation; data: TablePage; row?: number }>()
const emit = defineEmits<{ close: []; saved: []; saving: [value: boolean] }>()
const saving = ref(false)
const error = ref<Failure>()
type Mode = 'default' | 'value' | 'null'
const row = props.row
const data = props.data
const key = row === undefined ? null : data.rowKeys?.[row]
const editing = row !== undefined
const fields = ref(data.columns.flatMap((column, index) => {
  if (!data.editableColumns?.includes(column)) return []
  if (row !== undefined && data.truncated?.[row]?.includes(index)) return []
  const original = row === undefined ? null : data.rows[row][index]
  const mode: Mode = !editing ? 'default' : original === null ? 'null' : 'value'
  return [{ column, type: data.fieldTypes?.[index], original, mode, text: original ?? '' }]
}))
const changes = computed(() => fields.value.flatMap(field => {
  if (field.mode === 'default') return []
  const value = field.mode === 'null' ? null : field.text
  if (editing && value === field.original) return []
  return [{ column: field.column, value, previous: field.original }]
}))

async function save() {
  if (saving.value || (editing && !changes.value.length)) return
  if (editing && !key) return
  const edit: RowEdit = key
    ? { mode: 'update', keyColumns: data.keyColumns ?? [], key, values: changes.value }
    : { mode: 'insert', values: changes.value }
  saving.value = true
  emit('saving', true)
  error.value = undefined
  try {
    for (const field of fields.value) {
      if (field.mode === 'value') validateJson(field.type, field.text, field.column)
    }
    await desktop.saveRow(props.profileId, props.table, edit)
    emit('saved')
  } catch (cause) {
    error.value = failure(cause)
  } finally {
    saving.value = false
    emit('saving', false)
  }
}
</script>

<template>
  <AppDialog :title="editing ? '编辑选中行' : '新增记录'" :busy="saving" @dismiss="!saving && emit('close')">
    <form class="prompt-body" @submit.prevent="save">
      <fieldset class="row-edit-fields" :disabled="saving">
        <div v-for="(field, index) in fields" :key="field.column" class="row-edit-field">
          <label :for="'row-edit-field-' + index" :title="field.column">{{ field.column }}</label>
          <FieldInput :id="'row-edit-field-' + index" v-model="field.text" :type="field.type" :name="field.column" :disabled="field.mode !== 'value'" />
          <select v-model="field.mode" :aria-label="field.column + ' 值类型'">
            <option v-if="!editing" value="default">默认值</option>
            <option value="value">输入值</option>
            <option value="null">NULL</option>
          </select>
        </div>
      </fieldset>
      <p v-if="!fields.length && !editing">使用数据库默认值新增一行。</p>
      <p v-if="error" class="error-text" role="alert">{{ errorLabel(error) }} · {{ error.message }}</p>
      <footer class="dialog-actions">
        <span class="spacer"></span>
        <button class="button" type="button" :disabled="saving" @click="emit('close')">取消</button>
        <button class="button primary" type="submit" :disabled="saving || (editing && !changes.length)">{{ saving ? '正在保存' : '保存' }}</button>
      </footer>
    </form>
  </AppDialog>
</template>
