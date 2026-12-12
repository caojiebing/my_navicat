import { mount } from '@vue/test-utils'
import { expect, it } from 'vitest'
import FieldInput from '../src/components/FieldInput.vue'
import { enumOptions } from '../src/field-input'

it('keeps enum labels intact and leaves ambiguous declarations as text', () => {
  expect(enumOptions("enum('one,two','a''b','')")).toEqual(['one,two', "a'b", ''])
  expect(enumOptions("enum('a\\b')")).toBeUndefined()
  expect(enumOptions('text')).toBeUndefined()
})

it('does not silently strip precision or timezone from timestamp values', async () => {
  const view = mount(FieldInput, { props: { name: 'time', type: 'datetime', modelValue: '2026-01-01 10:15:12' } })
  expect(view.get('input').attributes('type')).toBe('datetime-local')
  await view.setProps({ modelValue: '2026-01-01 10:15:12.123456' })
  expect(view.get('textarea').element.value).toContain('.123456')
  await view.setProps({ type: 'timestamp with time zone', modelValue: '2026-01-01 10:15:12+08' })
  expect(view.get('textarea').element.value).toContain('+08')
  view.unmount()
})

it('rejects invalid JSON and preserves original large numbers', async () => {
  const view = mount(FieldInput, { props: { name: 'payload', type: 'jsonb', modelValue: null } })
  await view.get('button').trigger('click')
  await view.get('dialog textarea').setValue('{')
  await view.get('.primary').trigger('click')
  expect(view.get('[role=alert]').text()).toContain('JSON')
  expect(view.emitted('update:modelValue')).toBeUndefined()
  const raw = '{"n":9007199254740993}'
  await view.get('dialog textarea').setValue(raw)
  await view.get('.primary').trigger('click')
  expect(view.emitted('update:modelValue')).toEqual([[raw]])
  view.unmount()
})
