import type * as Monaco from 'monaco-editor'
import { quoteSqlName, sqlContext } from './sql-context'
import { createSqlSuggestions, type QueryScope } from './sql-suggestions'

type SuggestionOptions = ReturnType<typeof createSqlSuggestions>
const spaceContexts = new Set(['SELECT', 'WHERE', 'ON', 'HAVING', 'BY', 'AND', 'OR', 'SET'])

export function registerSqlSuggestions(
  monaco: typeof Monaco,
  model: Monaco.editor.ITextModel,
  scope: () => QueryScope,
  data: SuggestionOptions,
  isActive: () => boolean,
) {
  const kinds = monaco.languages.CompletionItemKind
  const kindMap = {
    template: kinds.Snippet, keyword: kinds.Keyword, function: kinds.Function, database: kinds.Module,
    schema: kinds.Module, table: kinds.Struct, view: kinds.Interface, field: kinds.Field,
  }
  return monaco.languages.registerCompletionItemProvider(['mysql', 'sql', 'pgsql'], {
    triggerCharacters: ['.', ' ', ',', '[', '"', '\x60'],
    async provideCompletionItems(target, position, request, token) {
      if (target !== model || !isActive()) return
      const current = scope()
      if (current.engine === 'mysql' && request.triggerCharacter === '"') return
      const cursor = model.getOffsetAt(position)
      const version = model.getVersionId()
      const start = Math.max(0, cursor - 64_000)
      const source = model.getValueInRange(monaco.Range.fromPositions(
        model.getPositionAt(start), model.getPositionAt(Math.min(cursor + 32_000, model.getValueLength())),
      ))
      const context = sqlContext(source, cursor - start, current.engine)
      if (!context) return
      if (request.triggerCharacter === ' ' && context.mode === 'expression' &&
        (!context.sources.length || !spaceContexts.has(context.previous))) return
      if (request.triggerCharacter === ',' && context.mode === 'expression' && !context.sources.length) return
      const from = model.getPositionAt(start + context.start)
      const to = model.getPositionAt(start + context.end)
      if (from.lineNumber !== position.lineNumber || to.lineNumber !== position.lineNumber) return
      const active = () => {
        if (token.isCancellationRequested || !isActive() || model.getVersionId() !== version) return false
        const latest = scope()
        return latest.profileId === current.profileId && latest.database === current.database &&
          latest.engine === current.engine
      }
      const candidates = await data.complete(context, current, active)
      if (!active()) return
      const quote = context.quote
      const closing = quote === '[' ? ']' : quote
      const term = (quote ? context.typed.slice(1).replaceAll(closing + closing, closing) : context.typed).toLowerCase()
      const matches = candidates.filter(candidate => {
        const text = candidate.match.toLowerCase()
        let next = 0
        for (const character of term) {
          next = text.indexOf(character, next) + 1
          if (!next) return false
        }
        return true
      })
      const ranked = matches.filter(candidate => candidate.match.toLowerCase().startsWith(term))
      const fuzzy = matches.filter(candidate => !candidate.match.toLowerCase().startsWith(term))
      const range = {
        insert: monaco.Range.fromPositions(from, position),
        replace: monaco.Range.fromPositions(from, to),
      }
      return {
        incomplete: matches.length > 180,
        suggestions: [...ranked, ...fuzzy].slice(0, 180).map((item, index) => ({
          label: item.label,
          filterText: quote ? quoteSqlName(current.engine, item.match) : item.match,
          detail: item.detail,
          kind: kindMap[item.kind],
          sortText: String(index).padStart(3, '0'),
          insertText: item.insert,
          insertTextRules: item.kind === 'template' || item.kind === 'function'
            ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
          command: item.follow ? { id: 'editor.action.triggerSuggest', title: '继续补全' } : undefined,
          range,
        })),
      }
    },
  })
}
