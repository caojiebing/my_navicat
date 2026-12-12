<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { QueryTabState } from '../model'
import { desktop } from '../desktop'
import { failure } from '../model'
import { useWorkspace } from '../workspace'
import AppDialog from './AppDialog.vue'
import QueryWorkspace from './QueryWorkspace.vue'

const props = defineProps<{copy:QueryTabState & {preferences?:{indent:number;shortcut:string;keywordCase:string}}}>()
const state = reactive({...props.copy})
const saved = ref(state.sql)
const store = useWorkspace()
const closing = ref(false)
const theme = ref<'dark'|'light'>('light')
const error = ref('')
async function syncConnection() {
  try {
    const data = await desktop.load()
    store.profiles = data.profiles
    store.states[state.profileId] = data.onlineIds?.includes(state.profileId) ? 'online' : 'offline'
    error.value = ''
  } catch(e) { error.value = failure(e).message }
}
onBeforeUnmount(()=>window.removeEventListener('focus',syncConnection))
onMounted(async()=>{
  await store.initialize(true)
  window.addEventListener('focus',syncConnection)
  Object.assign(store.preferences,props.copy.preferences ?? {})
  const setting = store.settings.theme
  theme.value = setting==='system' ? matchMedia('(prefers-color-scheme: dark)').matches ? 'dark':'light' : setting
  document.documentElement.dataset.theme = theme.value
  await getCurrentWindow().onCloseRequested(e=>{
    if (saved.value!==state.sql) {
      e.preventDefault()
      closing.value = true
    }
  })
})
</script>
<template>
  <div class="copy-window">
    <p v-if="error" class="error-text">{{ error }}</p>
    <p v-if="store.startupError" class="error-text">{{ store.startupError.message }}</p>
    <QueryWorkspace v-else-if="store.started" detached :state="state" active :theme="theme" @saved="saved=$event" />
    <AppDialog v-if="closing" title="查询副本尚未保存" @dismiss="closing=false">
      <div class="prompt-body"><p>关闭后将丢失副本中的修改。可返回编辑器按 Ctrl+S 另存为 SQL 文件。</p>
        <footer class="dialog-actions"><span class="spacer"></span>
          <button class="button" @click="closing=false">返回编辑</button>
          <button class="button danger" @click="getCurrentWindow().destroy()">放弃修改并关闭</button>
        </footer>
      </div>
    </AppDialog>
  </div>
</template>
<style scoped>
.copy-window { display:flex; flex-direction:column; height:100%; background:var(--panel); color:var(--text); }
</style>
