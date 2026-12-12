// Node 24. In-memory baseline only, no IPC or database connection.
import { strict as assert } from 'node:assert'
import { inserts, compareRows } from '../src/data-tools.ts'

const columns = Array.from({ length: 12 }, (_, i) => 'field' + i)
const rows = Array.from({ length: 1000 }, (_, i) => columns.map(c => c + '-' + i))
const left = { columns, rows, rowKeys: rows.map(r => [r[0]]), keyColumns: [columns[0]], shortened: false, hasNext: false }
const right = { ...left, rows: rows.map((r,i) => i % 10 === 0 ? [...r.slice(0,11), null] : r) }
for (const [label,run,expected] of [
  ['mapping', () => inserts(left,columns,false),1000],
  ['compare', () => compareRows(left,right),100],
]) {
  const timings = []
  for (let i = 0; i < 55; i++) {
    const start = performance.now()
    const result = run()
    const duration = performance.now() - start
    assert.equal(result.length,expected)
    if (i >= 5) timings.push(duration)
  }
  timings.sort((a,b) => a-b)
  console.log(label, 'median', ((timings[24]+timings[25])/2).toFixed(2), 'ms, p95', timings[47].toFixed(2), 'ms')
}
