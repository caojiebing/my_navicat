// Only use a picker when the database declaration can be represented losslessly.
export function enumOptions(type: string) {
  if (!/^enum\(/i.test(type)) return
  const values: string[] = []
  const item = /'((?:''|[^'\\])*)'([,)])/y
  item.lastIndex = 5
  while (item.lastIndex < type.length) {
    const match = item.exec(type)
    if (!match) return
    values.push(match[1].replaceAll("''", "'"))
    if (match[2] === ')') return item.lastIndex === type.length ? values : undefined
  }
}

export function validateJson(type: string | undefined, value: string | null, name: string) {
  if (value === null || !/^jsonb?$/i.test(type ?? '')) return
  try {
    JSON.parse(value)
  } catch {
    throw new Error(name + ' 的 JSON 格式无效')
  }
}
