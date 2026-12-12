export function gridText(rows: (string | null)[][]) {
  return rows.map(row => row.map(value => {
    if (value === null) return ''
    return /["\t\r\n]/.test(value) ? '"' + value.replaceAll('"', '""') + '"' : value
  }).join('\t')).join('\r\n')
}

// Excel quotes cells containing tabs, line breaks or quotes. Keep embedded line endings intact.
export function parseGrid(text: string) {
  if (!text || text.length > 4_000_000) throw new Error('剪贴板为空或超过 400 万字符')
  const rows: string[][] = []
  let row: string[] = []
  let value = ''
  let quoted = false
  let closed = false
  let count = 0
  function endCell() {
    if (++count > 50000) throw new Error('一次最多粘贴 50,000 个单元格')
    row.push(value)
    value = ''
    closed = false
  }
  function endRow() {
    endCell()
    if (rows.length >= 1000) throw new Error('一次最多粘贴 1,000 行')
    if (rows.length && rows[0].length !== row.length) throw new Error('粘贴内容的列数不一致')
    rows.push(row)
    row = []
  }
  for (let i = 0; i < text.length; i++) {
    const c = text[i]
    if (quoted) {
      if (c !== '"') value += c
      else if (text[i + 1] === '"') { value += '"'; i++ }
      else { quoted = false; closed = true }
    } else if (c === '\t') endCell()
    else if (c === '\r' || c === '\n') {
      endRow()
      if (c === '\r' && text[i + 1] === '\n') i++
    } else if (closed) throw new Error('粘贴内容引号格式错误')
    else if (!value && c === '"') quoted = true
    else value += c
  }
  if (quoted) throw new Error('粘贴内容引号未闭合')
  if (row.length || closed || value) endRow()
  return rows
}
