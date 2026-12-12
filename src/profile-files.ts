import { engineList, newDraft, type ConnectionConfig } from './model'

// Connection files deliberately exclude credentials, local certificate paths and profile IDs.
function portable(c:ConnectionConfig) {
  const {name,engine,host,port,user,database,timeoutSeconds,tls,group,ssh} = c
  return {name,engine,host,port,user,database,timeoutSeconds,tls,group,
    ssh:ssh ? {user:ssh.user,host:ssh.host,port:ssh.port} : null}
}
export function connectionFile(configs:ConnectionConfig[]) {
  return JSON.stringify({version:1,connections:configs.map(portable)},null,2)
}
export function readConnections(text:string) {
  const input = JSON.parse(text)
  if (input?.version!==1 || !Array.isArray(input.connections) || !input.connections.length || input.connections.length>500)
    throw Error('请选择包含 1 至 500 个连接的 DataPilot 配置文件')
  const port = (n:number)=>Number.isInteger(n) && n>0 && n<=65535
  const valid = (s:string)=>typeof s==='string' && !!s.trim()
  return input.connections.map((c:ConnectionConfig,i:number)=>{
    if (!c || !engineList.includes(c.engine) || ![c.name,c.user,c.host].every(valid) || !port(c.port) ||
      typeof c.group!=='string' || typeof c.database!=='string' || !Number.isInteger(c.timeoutSeconds) ||
      c.timeoutSeconds<1 || c.timeoutSeconds>120 ||
      !(c.tls==='verify'||c.tls==='disabled'||(c.engine==='sqlServer' && c.tls==='trustServerCertificate')) ||
      (c.ssh!=null && (!valid(c.ssh.user)||!valid(c.ssh.host)||!port(c.ssh.port)))) throw Error('第 '+(i+1)+' 个连接配置无效')
    return {...newDraft(c.engine).config,...portable(c),name:c.name.trim()}
  }) as ConnectionConfig[]
}
