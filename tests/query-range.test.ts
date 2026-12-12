import { expect, it } from 'vitest'
import { currentStatement, errorLocation } from '../src/query-range'

it('keeps quoted delimiters and MySQL comments inside a statement', () => {
  const first = "SELECT 'a\\';b', `x;y` # ;\nFROM t"
  const sql = first + ';SELECT 2'
  expect(currentStatement(sql, 3, 'mysql').text).toBe(first)
  expect(currentStatement(sql, first.length + 1, 'mysql').text).toBe('SELECT 2')
})

it('skips PostgreSQL dollar quotes and nested comments', () => {
  const sql = 'SELECT $v$a;b$v$ /* /* ; */ ; */;\n SELECT 2;'
  expect(currentStatement(sql, sql.length, 'postgres')).toEqual({ start: sql.indexOf('SELECT 2'), text: 'SELECT 2' })
})

it('separates SQL Server batches and refuses ambiguous commands', () => {
  const sql = "SELECT [a;]],b], N';'\r\nGO\r\nSELECT 2"
  expect(currentStatement(sql, 2, 'sqlServer').text).toBe(sql.split('\r')[0])
  expect(currentStatement(sql, sql.length, 'sqlServer').text).toBe('SELECT 2')
  expect(() => currentStatement('SELECT 1\nDELETE FROM t', 0, 'sqlServer')).toThrow('选中')
  expect(currentStatement('SELECT 1 UNION SELECT 2; SELECT 3', 27, 'sqlServer').text).toBe('SELECT 3')
  expect(() => currentStatement('DELIMITER $$\nSELECT 1', 15, 'mysql')).toThrow('选中')
  expect(() => currentStatement('BEGIN\nSELECT 1; END', 8, 'sqlServer')).toThrow('选中')
})

it('maps Unicode character positions and relative lines into the original script', () => {
  const text = '中文😀x\nFROM t'
  const source = 'SELECT 1;\n' + text
  const result = { sets: [], elapsedMs: 0, omitted: false, affectedRows: null, error: { kind: 'database', message: 'at line 2' } }
  expect(errorLocation(source, 10, text, { ...result, errorPosition: 4 })?.offset).toBe(source.indexOf('x'))
  expect(errorLocation(source, 10, text, result)).toEqual({ offset: source.indexOf('FROM'), label: '第 3 行' })
})
