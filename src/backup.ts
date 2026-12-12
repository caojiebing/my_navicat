import { ref } from 'vue'
import { desktop } from './desktop'
import { failure, type Profile } from './model'

export type BackupTask = { id: string; database: string; time: string; last?: string; status?: string }
export const tasks = ref<BackupTask[]>([])
export const runningBackup = ref('')
export async function backup(task: BackupTask, now = new Date()) {
  if (runningBackup.value) return
  const request = crypto.randomUUID()
  runningBackup.value = request
  task.last = now.toDateString()
  task.status = '正在备份…'
  try {
    const result = await desktop.scheduledBackup(task.id, task.database, request)
    task.status = result.rows + ' 行 · ' + result.path
  } catch (e) { task.status = '失败 · ' + failure(e).message }
  finally { runningBackup.value = '' }
}
export async function tick(online: string[], now = new Date()) {
  if (runningBackup.value) return
  for (const task of tasks.value) {
    if (task.last !== now.toDateString() && task.time === now.toTimeString().slice(0, 5) && online.includes(task.id)) {
      await backup(task, now)
    }
  }
}

// PowerShell single-quoted arguments. Client passwords are prompted by the native tool.
export function nativeCommand(p: Profile, db: string, path: string, restore: boolean) {
  const quote = (s: string) => {
    if (/[\x00-\x1f\u2018-\u201f]/.test(s)) throw Error('参数不能包含控制字符或弯引号')
    return "'" + s.replaceAll("'", "''") + "'"
  }
  if (p.ssh) throw Error('原生客户端无法复用程序内的 SSH 隧道，请使用逻辑备份')
  if (!path.trim() || !db || db.startsWith('-')) throw Error('请核对数据库和文件路径')
  const file = quote(path)
  const args = ['--host=' + p.host, '--port=' + p.port, '--user=' + p.user]
  const guard = restore ? 'if (!(Test-Path -LiteralPath ' + file + " -PathType Leaf)) { throw '文件不存在' }"
    : 'if (Test-Path -LiteralPath ' + file + ") { throw '文件已存在' }"
  if (p.engine === 'mysql') {
    args.push('--password', '--ssl-mode=' + ({ disabled: 'DISABLED', verify: 'VERIFY_IDENTITY', trustServerCertificate: 'REQUIRED' })[p.tls])
    if (p.caCertificate && p.tls === 'verify') args.push('--ssl-ca=' + p.caCertificate)
    if (p.tls === 'verify' && p.clientCertificate && p.clientKey) args.push('--ssl-cert=' + p.clientCertificate, '--ssl-key=' + p.clientKey)
    if (restore) {
      if (/[;\r\n]/.test(path)) throw Error('文件路径不能包含分号')
      args.push('--database=' + db, '--execute=source ' + path.replaceAll('\\','/'))
    } else args.push('--single-transaction','--routines','--skip-add-drop-table','--result-file=' + path, db)
    return guard + ' else {\n  ' + (restore ? 'mysql ' : 'mysqldump ') + args.map(quote).join(' ') + '\n}'
  }
  const param = (s: string) => "'" + s.replaceAll('\\','\\\\').replaceAll("'", "\\'") + "'"
  const tls = ({ disabled: 'disable', verify: 'verify-full', trustServerCertificate: 'require' })[p.tls]
  const dsn = 'host=' + param(p.host) + ' port=' + p.port + ' user=' + param(p.user) + ' dbname=' + param(db)
    + ' sslmode=' + tls + (p.tls === 'verify' && p.caCertificate ? ' sslrootcert=' + param(p.caCertificate) : '')
    + (p.tls === 'verify' && p.clientCertificate && p.clientKey ? ' sslcert=' + param(p.clientCertificate) + ' sslkey=' + param(p.clientKey) : '')
  return guard + ' else {\n  ' + (restore ? 'pg_restore --exit-on-error --single-transaction ' : 'pg_dump --format=custom --file=' + file + ' ')
    + '--password --dbname=' + quote(dsn) + (restore ? ' -- ' + file : '') + '\n}'
}
