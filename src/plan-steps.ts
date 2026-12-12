import type { Source } from './data-tools'

export function planSteps({ columns, rows }: Source) {
  const ids = new Map<string, number>()
  const indents: number[] = []
  const steps = rows.map((row, index) => {
    const get = (name: string) => row[columns.indexOf(name)] || ''
    const line = get('QUERY PLAN')
    const parent = get('Parent')
    let depth = Number(get('depth')) || 0
    if (line) {
      const offset = line.search(/\S/)
      while (indents.length && indents[indents.length - 1] >= offset) indents.pop()
      depth = indents.length
      indents.push(offset)
    } else if (parent && ids.has(parent)) depth = ids.get(parent)! + 1
    if (get('NodeId')) ids.set(get('NodeId'),depth)
    const count = get('EstimateRows') || get('rows') || /rows=(\d+)/.exec(line)?.[1]
    const cost = get('TotalSubtreeCost') || get('cost') || /cost=[\d.eE+-]+\.\.([\d.eE+-]+)/.exec(line)?.[1]
    const label = line.trim().replace(/^->\s*/, '').split(/\s+\(cost=/)[0] ||
      get('PhysicalOp') || [get('operation'),get('select_type'),get('table'),get('type'),get('key')].filter(Boolean).join(' · ') ||
      get('StmtText') || row.join(' · ')
    return { index, depth, count, cost, label, detail: row.join(' · ') }
  })
  return steps.map((step,i) => ({ ...step, branch: steps[i+1]?.depth > step.depth }))
}
