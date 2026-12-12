<script setup lang="ts">
import { computed, ref } from 'vue'
import { useWorkspace } from '../workspace'
import { desktop } from '../desktop'
import { engines, failure, type ConnectionConfig } from '../model'
import { connectionFile, readConnections } from '../profile-files'
import AppDialog from './AppDialog.vue'
import DataGrid from './DataGrid.vue'
const emit = defineEmits<{close:[]}>()
const store = useWorkspace()
const pending = ref<ConnectionConfig[]>([])
const busy = ref(false), status = ref(''), error = ref('')
const items = computed(()=>pending.value.length ? pending.value : store.profiles)
const preview = computed(()=>({columns:['名称','数据库类型','主机','用户','TLS','分组'],rows:items.value.map(c=>[
  c.name,engines[c.engine].name,c.host+':'+c.port,c.user,c.tls==='verify'?'校验证书':c.tls==='disabled'?'关闭':'信任证书',c.group,
])}))
async function work(task:()=>Promise<void>) {
  if (busy.value) return
  status.value = error.value = ''
  busy.value = true
  try {await task()} catch(e) {error.value = failure(e).message} finally {busy.value=false}
}
function read(input:HTMLInputElement) {
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  void work(async()=>{
    pending.value=[]
    if (file.size>2*1024*1024) throw Error('配置文件不能超过 2 MiB')
    const names = new Set(store.profiles.map(p=>p.name))
    const rows = readConnections(await file.text())
    pending.value=rows.filter(c=>{
      if (names.has(c.name)) return false
      names.add(c.name)
      return true
    })
    status.value='待新增 '+pending.value.length+' · 同名跳过 '+(rows.length-pending.value.length)
  })
}
function save() {
  void work(async()=>{
    let count=0
    while (pending.value.length) {
      await store.saveProfile({id:null,config:pending.value[0],password:null,savePassword:false})
      pending.value.shift()
      status.value='已新增 '+(++count)+' 个连接'
    }
  })
}
function download() {
  void work(async()=>{
    const data = new TextEncoder().encode(connectionFile(store.profiles))
    if (await desktop.saveData(data)) status.value='已导出 '+store.profiles.length+' 个连接'
  })
}
</script>
<template>
  <AppDialog title="连接配置导入导出" wide :busy="busy" @dismiss="!busy && emit('close')">
    <div class="prompt-body">
      <p>配置包含主机和用户名，不含密码、证书和私钥路径。导入后请核对 TLS 和 SSH 设置。</p>
      <div class="list"><DataGrid label="连接配置" :data="preview" /></div>
      <p v-if="error" role="alert" class="error-text">{{ error }}</p>
      <footer class="dialog-actions">
        <span role="status">{{ status }}</span><span class="spacer"></span>
        <input ref="picker" hidden type="file" accept=".json" @change="read($event.target as HTMLInputElement)" />
        <button class="button" :disabled="busy" @click="($refs.picker as HTMLInputElement).click()">选择配置文件</button>
        <button v-if="pending.length" class="button primary" :disabled="busy" @click="save">确认新增</button>
        <button v-else class="button primary" :disabled="busy || !items.length" @click="download">导出全部</button>
      </footer>
    </div>
  </AppDialog>
</template>
<style scoped>
.list { height:38vh; display:flex; flex-direction:column; }
input[hidden] { display:none; }
</style>
