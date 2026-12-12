import type { Relation } from './model'

export type Pair = { left: string; right: string }
export type Condition = { source?: VisualQuery; sourceName?: string; field: string; op: string; value: string; numeric: boolean; or: boolean }
export interface VisualQuery {
  tables: Relation[]
  joins: (Pair & { kind: string; extra?: Pair[] })[]
  unions?: { name: string; all: boolean; design: VisualQuery }[]
  outputs: { field: string; aggregate: string }[]
  filters: Condition[]
  having: Condition[]
  orders: { field: string; descending: boolean }[]
  grouped: boolean
  limit: number
}
export function emptyQuery(): VisualQuery {
  return { tables: [], joins: [], outputs: [], filters: [], having: [], orders: [], grouped: false, limit: 100 }
}
export function condition(field: string, numeric = false): Condition {
  return { field, op: numeric ? '>' : '=', value: '', numeric, or: false }
}
export function joinFields(q: VisualQuery, a: string, b: string) {
  const x = Number(a.split('.')[0]), y = Number(b.split('.')[0])
  if (x === y) return
  const link = q.joins[Math.max(x,y) - 1]
  if (!link) return
  const pair = x < y ? { left:a, right:b } : { left:b, right:a }
  const keys = [link,...(link.extra ?? [])]
  if (keys.some(k => k.left === pair.left && k.right === pair.right)) return
  const slot = keys.find(k => !k.left || !k.right)
  if (slot) Object.assign(slot,pair)
  else (link.extra ??= []).push(pair)
}
export function removeOutput(q: VisualQuery, i: number) {
  q.outputs.splice(i,1)
  for (const rules of [q.orders,q.having]) {
    for (let j = rules.length-1; j >= 0; j--) {
      const index = Number(rules[j].field)
      if (index === i) rules.splice(j,1)
      else if (index > i) rules[j].field = String(index-1)
    }
  }
  if (!q.grouped && !q.outputs.some(o => o.aggregate)) q.having = []
}
export function removeTable(q: VisualQuery, index: number) {
  const rekey = (field: string) => {
    if (!field) return ''
    const dot = field.indexOf('.')
    const n = Number(field.slice(0,dot))
    return n === index ? '' : n > index ? String(n-1) + field.slice(dot) : field
  }
  q.tables.splice(index,1)
  q.joins.splice(Math.max(0,index-1),1)
  for (const j of q.joins) {
    for (const pair of [j,...(j.extra ?? [])]) {
      pair.left = rekey(pair.left)
      pair.right = rekey(pair.right)
    }
  }
  if (!q.outputs.length) q.orders = q.orders.filter(o => !!(o.field = rekey(o.field)))
  for (let i=q.outputs.length-1; i>=0; i--) {
    const field = rekey(q.outputs[i].field)
    if (field) q.outputs[i].field = field
    else removeOutput(q,i)
  }
  q.filters = q.filters.filter(c => !!(c.field = rekey(c.field)))
}
