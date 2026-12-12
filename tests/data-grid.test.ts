import { mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { gridText, parseGrid } from '../src/grid-text'
import DataGrid from '../src/components/DataGrid.vue'

afterEach(() => vi.unstubAllGlobals())

it('preserves tabs, quotes, embedded newlines, leading zeros and trailing empty cells', () => {
  const cells = [['001', 'a\tb', 'x\r\ny', ''], ['"quoted"', '0', ' ', '']]
  expect(parseGrid(gridText(cells) + '\r\n')).toEqual(cells)
  expect(parseGrid('\r\n')).toEqual([['']])
  expect(() => parseGrid('x\ty\nz')).toThrow('列数')
  expect(() => parseGrid('"x')).toThrow('引号')
  expect(() => parseGrid('x\n'.repeat(1001))).toThrow('1,000')
})

it('copies a rectangular range with duplicate column names and resets on result changes', async () => {
  const writeText = vi.fn()
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const data = { columns: ['a', 'a', 'b'], rows: [['1', 'one', 'x'], ['2', null, 'y']] }
  const view = mount(DataGrid, { props: { data, label: '查询数据' } })
  const cells = view.findAll('tbody td')
  await cells[0].trigger('mousedown', { button: 0 })
  await cells[4].trigger('mouseenter', { buttons: 1 })
  expect(view.findAll('td.marked')).toHaveLength(4)
  await view.trigger('keydown', { key: 'c', ctrlKey: true, shiftKey: true })
  expect(writeText).toHaveBeenCalledWith('a\ta\r\n1\tone\r\n2\t')
  await view.trigger('keydown', { key: 'ArrowRight', shiftKey: true })
  expect(view.findAll('td.marked')).toHaveLength(6)
  await view.trigger('paste')
  expect(view.emitted('paste')).toBeUndefined()
  await view.setProps({ data: { ...data, rows: [data.rows[1]] } })
  expect(view.find('td.marked').exists()).toBe(false)
  view.unmount()
})

it('selects all loaded rows beyond the virtual viewport', async () => {
  const writeText = vi.fn()
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  const rows = Array.from({ length: 1000 }, (_, i) => [String(i)])
  const view = mount(DataGrid, { props: { data: { columns: ['a'], rows }, label: '表数据' } })
  expect(view.findAll('tbody tr').length).toBeLessThan(110)
  await view.trigger('keydown', { key: 'a', ctrlKey: true })
  await view.trigger('keydown', { key: 'c', ctrlKey: true })
  expect(writeText).toHaveBeenCalledWith(gridText(rows))
  view.unmount()
})
