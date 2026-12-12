<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { desktop } from '../desktop'
import { engines, errorLabel, failure, newDraft, type Engine, type Failure, type Profile } from '../model'
import { useWorkspace } from '../workspace'
import AppDialog from './AppDialog.vue'
import AppIcon from './AppIcon.vue'
import EngineLogo from './EngineLogo.vue'

const props = defineProps<{ engine: Engine; profile?: Profile; groups: string[] }>()
const emit = defineEmits<{ close: [] }>()
const store = useWorkspace()
const draft = reactive(newDraft(props.engine, props.profile))
const secret = ref('')
const reveal = ref(false)
const saving = ref(false)
const request = ref('')
const stopping = ref(false)
const outcome = ref<Failure>()
const success = ref(false)
const enabled = desktop.available()
const form = ref<HTMLFormElement>()

watch([draft, secret], () => {
  outcome.value = undefined
  success.value = false
})

function input() {
  return { ...draft, config: { ...draft.config }, password: secret.value || null }
}

async function test() {
  if (!form.value?.reportValidity() || request.value || saving.value) return
  const id = crypto.randomUUID()
  request.value = id
  outcome.value = undefined
  success.value = false
  try {
    await desktop.test(input(), id)
    success.value = true
  } catch (error) {
    outcome.value = failure(error)
  } finally {
    request.value = ''
    stopping.value = false
  }
}

async function stop() {
  if (!request.value || stopping.value) return
  stopping.value = true
  try {
    await desktop.cancel(request.value)
  } catch (error) {
    outcome.value = failure(error)
    stopping.value = false
  }
}

async function save() {
  if (saving.value || request.value || !enabled) return
  saving.value = true
  outcome.value = undefined
  success.value = false
  try {
    await store.saveProfile(input())
    secret.value = ''
    emit('close')
  } catch (error) {
    outcome.value = failure(error)
  } finally {
    saving.value = false
  }
}

function dismiss() {
  if (saving.value) return
  if (request.value) void stop()
  else emit('close')
}
</script>

<template>
  <AppDialog :title="profile ? '编辑连接' : '新建连接'" :busy="saving" @dismiss="dismiss">
    <form ref="form" class="connection-form" @submit.prevent="save" autocomplete="off">
      <div class="dialog-engine">
        <EngineLogo :engine="engine" />
        <strong>{{ engines[engine].name }}</strong>
      </div>
      <fieldset :disabled="!!request || saving">
        <div class="form-grid name-row">
          <label>连接名称<input v-model="draft.config.name" placeholder="例如：本地开发库" required maxlength="80" autofocus /></label>
          <label>分组<input v-model="draft.config.group" list="connection-groups" placeholder="未分组" maxlength="80" /></label>
          <datalist id="connection-groups"><option v-for="group in groups" :key="group" :value="group" /></datalist>
        </div>
        <div class="form-grid host-row">
          <label>主机<input v-model="draft.config.host" placeholder="localhost" required maxlength="253" autocapitalize="off" spellcheck="false" /></label>
          <label>端口<input v-model.number="draft.config.port" type="number" required min="1" max="65535" /></label>
        </div>
        <div class="form-grid">
          <label>用户名<input v-model="draft.config.user" required maxlength="128" autocomplete="username" autocapitalize="off" spellcheck="false" /></label>
          <label>密码
            <span class="input-with-action">
              <input v-model="secret" :type="reveal ? 'text' : 'password'" autocomplete="new-password" aria-label="密码"
                :placeholder="profile?.hasPassword ? '沿用已保存的密码' : ''" />
              <button type="button" class="icon-button" :title="reveal ? '隐藏密码' : '显示密码'"
                :aria-label="reveal ? '隐藏密码' : '显示密码'" @click="reveal = !reveal">
                <AppIcon :name="reveal ? 'EyeOff' : 'Eye'" />
              </button>
            </span>
          </label>
        </div>
        <div class="form-grid">
          <label>默认数据库<input v-model="draft.config.database" placeholder="可选" spellcheck="false" /></label>
          <label>连接超时（秒）<input v-model.number="draft.config.timeoutSeconds" type="number" required min="1" max="120" /></label>
        </div>
        <div class="form-grid">
          <label>字符集
            <select v-model="draft.config.charset">
              <option :value="engines[engine].charset">{{ engines[engine].charset }}</option>
            </select>
          </label>
          <label>TLS
            <select v-model="draft.config.tls"
              :aria-describedby="draft.config.tls === 'trustServerCertificate' ? 'connection-trust-note' : undefined">
              <option value="verify">验证证书和主机名</option>
              <option v-if="engine === 'sqlServer'" value="trustServerCertificate">加密并信任服务器证书</option>
              <option value="disabled">{{ engine === 'sqlServer' ? '仅要求登录加密' : '关闭 TLS' }}</option>
            </select>
          </label>
        </div>
        <div v-if="draft.config.tls === 'verify'" class="form-grid certificate-row">
          <label>CA 证书路径<input v-model="draft.config.caCertificate" placeholder="可选，默认使用系统证书库" spellcheck="false" /></label>
        </div>
        <p v-else-if="draft.config.tls === 'trustServerCertificate'" id="connection-trust-note" class="form-note muted">
          此模式跳过证书和主机名校验。仅用于已确认可信的服务器。
        </p>
        <details v-if="engine !== 'sqlServer' && draft.config.tls === 'verify'" :open="!!profile?.clientCertificate">
          <summary>客户端证书</summary>
          <div class="form-grid">
            <label>证书路径（PEM）<input v-model.trim="draft.config.clientCertificate" :required="!!draft.config.clientKey" /></label>
            <label>私钥路径（PKCS#8）<input v-model.trim="draft.config.clientKey" :required="!!draft.config.clientCertificate" /></label>
          </div>
        </details>
        <label class="ssh-check"><input type="checkbox" :checked="!!draft.config.ssh"
          @change="draft.config.ssh = draft.config.ssh ? null : { host: '', user: '', port: 22 }" />SSH 隧道</label>
        <template v-if="draft.config.ssh">
          <div class="form-grid host-row">
            <label>SSH 主机<input v-model.trim="draft.config.ssh.host" required /></label>
            <label>SSH 端口<input v-model.number="draft.config.ssh.port" required type="number" min="1" max="65535" /></label>
            <label>SSH 用户<input v-model.trim="draft.config.ssh.user" required /></label>
          </div>
          <p class="form-note muted">使用 Windows OpenSSH 已信任的主机及密钥。{{ draft.config.tls === 'verify' ? '数据库证书需匹配隧道地址 127.0.0.1。' : '请确认数据库端的加密设置。' }}</p>
        </template>
      </fieldset>
      <div class="form-result" aria-live="polite">
        <span v-if="!enabled" class="muted">请从 DataPilot 桌面程序连接数据库。</span>
        <span v-else-if="success" class="success-text"><AppIcon name="Check" />连接成功</span>
        <div v-else-if="outcome" :class="{ 'error-text': outcome.kind !== 'cancelled' }">
          <strong>{{ errorLabel(outcome) }}</strong>
          <span v-if="outcome.kind === 'untrustedCertificate'">。请填写 CA 证书路径，或确认服务器可信后选择「加密并信任服务器证书」。</span>
          <span v-else-if="outcome.kind !== 'cancelled'"> · {{ outcome.message }}</span>
        </div>
        <span v-else-if="request"><AppIcon name="LoaderCircle" class="spinning" />正在测试连接</span>
      </div>
      <footer class="dialog-actions">
        <button v-if="request" type="button" class="button" :disabled="stopping" @click="stop">{{ stopping ? '正在取消' : '停止测试' }}</button>
        <button v-else type="button" class="button" :disabled="!enabled || saving" @click="test"><AppIcon name="Plug" />测试连接</button>
        <div class="spacer"></div>
        <button type="button" class="button" :disabled="saving || !!request" @click="dismiss">取消</button>
        <button class="button primary" :disabled="!enabled || saving || !!request" type="submit">{{ saving ? '正在保存' : '保存连接' }}</button>
      </footer>
    </form>
  </AppDialog>
</template>

<style scoped>
.ssh-check { display: flex; align-items: center; gap: 6px; margin-block: 8px; }
summary { cursor: pointer; margin-bottom: 8px; }
</style>
