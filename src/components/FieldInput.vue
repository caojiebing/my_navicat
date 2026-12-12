<script setup lang="ts">
import { computed, ref } from 'vue'
import { enumOptions, validateJson } from '../field-input'
import AppIcon from './AppIcon.vue'
import AppDialog from './AppDialog.vue'

defineOptions({ inheritAttrs: false })
const props = defineProps<{ type?: string; modelValue: string | null; name: string; disabled?: boolean }>()
const emit = defineEmits<{ 'update:modelValue': [text: string] }>()
const choices = computed(() => enumOptions(props.type ?? ''))
const json = computed(() => /^jsonb?$/i.test(props.type ?? ''))
const expanded = ref<string>()
const error = ref('')
const dateType = computed(() => {
  const type = props.type?.toLowerCase()
  const raw = props.modelValue
  if (type === 'date' && (!raw || /^[1-9]\d{3}-\d\d-\d\d$/.test(raw))) return 'date'
  if (/^(datetime2?|timestamp)(\([0-3]\))?( without time zone)?$/.test(type ?? '')
    && (!raw || /^[1-9]\d{3}-\d\d-\d\d[ T]\d\d:\d\d:\d\d(?:\.\d{1,3})?$/.test(raw))) return 'datetime-local'
})

function update(event: Event) {
  const value = (event.target as HTMLInputElement).value
  if (dateType.value === 'datetime-local' && value) {
    emit('update:modelValue', value.replace('T', ' ') + (value.length === 16 ? ':00' : ''))
  } else emit('update:modelValue', value)
}
function applyJson() {
  if (expanded.value === undefined) return
  try {
    validateJson(props.type, expanded.value, props.name)
    emit('update:modelValue', expanded.value)
    expanded.value = undefined
  } catch (cause) {
    error.value = (cause as Error).message
  }
}
</script>

<template>
  <div class="field-value">
    <select v-if="choices" v-bind="$attrs" :disabled="disabled" :value="modelValue" @change="update">
      <option v-if="modelValue === null" disabled :value="null">NULL</option>
      <option v-for="item in choices" :key="item" :value="item">{{ item || '空字符串' }}</option>
    </select>
    <input v-else-if="dateType" v-bind="$attrs" :type="dateType" :value="modelValue?.replace(' ', 'T')"
      :step="dateType === 'date' ? 1 : 0.001" :disabled="disabled" @change="update" />
    <textarea v-else v-bind="$attrs" :value="modelValue ?? ''" :disabled="disabled" spellcheck="false" rows="1" @input="update"></textarea>
    <button v-if="json" type="button" class="icon-button" title="编辑 JSON" :disabled="disabled"
      @click="expanded = modelValue ?? ''; error = ''"><AppIcon name="Braces" /></button>
    <AppDialog v-if="expanded !== undefined" :title="name + ' · JSON'" wide @dismiss="expanded = undefined">
      <div class="prompt-body" @keydown.stop>
        <textarea v-model="expanded" class="json-value" aria-label="JSON 内容" spellcheck="false" autofocus></textarea>
        <p v-if="error" role="alert" class="error-text">{{ error }}</p>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button type="button" class="button" @click="expanded = undefined">取消</button>
          <button type="button" class="button primary" @click="applyJson">应用</button>
        </footer>
      </div>
    </AppDialog>
  </div>
</template>

<style scoped>
.field-value { display: flex; min-width: 0; }
.field-value > :is(input, textarea, select) { min-width: 0; flex: 1; }
.field-value > button { flex: none; }
.field-value .json-value { width: 100%; height: min(45vh, 360px); padding: 10px; font: 14px/1.5 Consolas, monospace; background: var(--panel); color: var(--text); border: 1px solid var(--line-deep); }
</style>
