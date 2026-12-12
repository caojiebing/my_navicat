import type { Engine, QueryResult } from './model'

// Keep offsets in UTF-16, matching Monaco and textarea. Never fall back to the entire script.
export function currentStatement(sql: string, cursor: number, engine: Engine, params?: {start:number; end:number; name:string}[]) {
  const mysql = engine === 'mysql'
  const pg = engine === 'postgres'
  const server = engine === 'sqlServer'
  let start = 0
  let code = false
  let parentheses = 0
  let multiple = false
  let i = 0
  const ambiguous = () => new Error('无法确定当前语句范围，请选中要执行的 SQL')
  function range(end: number) {
    const source = sql.slice(start, end)
    const text = source.trim()
    if (multiple || !code || !text) throw ambiguous()
    return { start: start + source.indexOf(text), text }
  }
  while (i < sql.length) {
    const c = sql[i]
    const next = sql[i + 1]
    if (i === 0 || sql[i - 1] === '\n') {
      if (mysql && /^[ \t]*delimiter\s/i.test(sql.slice(i, i + 80))) throw ambiguous()
      if (server) {
        const go = /^[ \t]*GO(?:[ \t]+\d+)?[ \t]*(?:--[^\r\n]*)?(?:\r?\n|$)/i.exec(sql.slice(i))
        if (go) {
          if (params) throw new Error('参数查询不支持 GO 分批')
          if (cursor < i) return range(i)
          if (cursor < i + go[0].length) throw ambiguous()
          i += go[0].length
          start = i
          code = false
          parentheses = 0
          multiple = false
          continue
        }
      }
    }
    if ((c === '-' && next === '-' && (!mysql || /\s/.test(sql[i + 2] ?? ' '))) || (mysql && c === '#')) {
      const end = sql.indexOf('\n', i)
      i = end === -1 ? sql.length : end + 1
      continue
    }
    if (c === '/' && next === '*') {
      let depth = 1
      i += 2
      while (depth && i < sql.length) {
        if (!mysql && sql.startsWith('/*', i)) { depth++; i += 2 }
        else if (sql.startsWith('*/', i)) { depth--; i += 2 }
        else i++
      }
      if (depth) throw ambiguous()
      continue
    }
    if (c === ';') {
      if (cursor <= i || (cursor === i + 1 && code && (i + 1 === sql.length || /\s/.test(next)))) return range(i)
      parentheses = 0
      multiple = false
      start = ++i
      code = false
      continue
    }
    if (/\s/.test(c)) { i++; continue }
    // T-SQL permits consecutive statements without semicolons. Require explicit
    // selection when another top-level command could start in this batch.
    if (server) {
      if (c === '(') parentheses++
      if (c === ')') parentheses--
      if (code && parentheses === 0 && /[a-z]/i.test(c) && !/[\w@#.$]/.test(sql[i - 1] ?? '') &&
        /^(?:SELECT|INSERT|UPDATE|DELETE|MERGE|DROP|ALTER|CREATE|TRUNCATE|EXEC(?:UTE)?|USE|GRANT|REVOKE|DENY|BACKUP|RESTORE|DECLARE|COMMIT|ROLLBACK|PRINT|DBCC|KILL|THROW|RAISERROR|WAITFOR|SHUTDOWN|RECONFIGURE|IF|WHILE)\b/i.test(sql.slice(i, i + 14))) multiple = true
    }
    code = true
    if (params && c === '{' && next === '{') {
      const token = /^\{\{([a-z_]\w{0,63})\}\}/i.exec(sql.slice(i,i+68))
      if (!token) throw new Error('参数格式应为 {{name}}')
      params.push({start:i,end:i+token[0].length,name:token[1]})
      i += token[0].length
      continue
    }
    if (pg && c === '$' && !/[\w$]/.test(sql[i - 1] ?? '')) {
      const tag = /^\$(?:[a-z_]\w*)?\$/i.exec(sql.slice(i))?.[0]
      if (tag) {
        const end = sql.indexOf(tag, i + tag.length)
        if (end < 0) throw ambiguous()
        i = end + tag.length
        continue
      }
    }
    if (c === "'" || c === '"' || (mysql && c === '\x60') || (server && c === '[')) {
      const quote = c === '[' ? ']' : c
      const escape = mysql || (pg && c === "'" && /[Ee]/.test(sql[i - 1] ?? ''))
      i++
      let closed = false
      while (i < sql.length) {
        const value = sql[i++]
        if (escape && value === '\\') i++
        else if (value === quote) {
          if (sql[i] === quote) i++
          else { closed = true; break }
        }
      }
      if (!closed) throw ambiguous()
      continue
    }
    if (!pg && /[a-z]/i.test(c) && !/\w/.test(sql[i - 1] ?? '') &&
      /^(?:BEGIN|PROCEDURE|TRIGGER|FUNCTION)\b/i.test(sql.slice(i, i + 12))) throw ambiguous()
    i++
  }
  if (params) return {start:0,text:sql}
  return range(sql.length)
}

export function parameterQuery(sql:string, engine:Engine) {
  const slots: {start:number; end:number; name:string}[] = []
  if (sql.includes('{{')) currentStatement(sql,Infinity,engine,slots)
  const names = [...new Set(slots.map(s => s.name))]
  if (names.length > 64) throw Error('最多支持 64 个参数')
  let end = 0, text = ''
  for (const slot of slots) {
    const i = names.indexOf(slot.name)
    text += sql.slice(end,slot.start) + (engine === 'mysql' ? '@datapilot_p'+i :
      engine === 'sqlServer' ? '@P'+(i+1) : "current_setting('datapilot.p"+i+"')")
    end = slot.end
  }
  return { names, text:text+sql.slice(end) }
}

export function errorLocation(source: string, start: number, text: string, output: QueryResult) {
  if (!output.error) return
  const line = output.errorLine || Number(/\b(?:at )?line\s+(\d+)\b/i.exec(output.error.message)?.[1])
  let offset = start
  if (output.errorPosition) {
    let left = output.errorPosition - 1
    for (const ch of text) {
      if (left-- <= 0) break
      offset += ch.length
    }
  } else if (line) {
    const lines = text.split('\n')
    if (line > lines.length) return
    offset += lines.slice(0, line - 1).reduce((n, part) => n + part.length + 1, 0)
  } else return
  const before = source.slice(0, offset)
  const number = before.split('\n').length
  const column = offset - before.lastIndexOf('\n')
  return { offset, label: '第 ' + number + ' 行' + (output.errorPosition ? '，第 ' + column + ' 列' : '') }
}
