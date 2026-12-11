import type * as Monaco from 'monaco-editor'
import * as api from 'monaco-editor/editor/editor.api.js'
import 'monaco-editor/languages/definitions/sql/register.js'
import 'monaco-editor/languages/definitions/mysql/register.js'
import 'monaco-editor/languages/definitions/pgsql/register.js'
import 'monaco-editor/editor/contrib/find/browser/findController.js'
import 'monaco-editor/editor/contrib/suggest/browser/suggestController.js'
import 'monaco-editor/editor/contrib/linesOperations/browser/linesOperations.js'
import EditorWorker from 'monaco-editor/editor/editor.worker.js?worker'

self.MonacoEnvironment = { getWorker: () => new EditorWorker() }

export const monaco = api as typeof Monaco

monaco.editor.addCommand({
  id: 'datapilot.insertLineBreak',
  run: () => {
    const focused = monaco.editor.getEditors().find(editor => editor.hasTextFocus())
    const model = focused?.getModel()
    const selections = focused?.getSelections()
    if (!focused || !model || !selections) return

    const lines = new Set(selections.map(selection => selection.positionLineNumber))
    const edits = Array.from(lines, line => ({
      range: monaco.Range.fromPositions(new monaco.Position(line, model.getLineMaxColumn(line))),
      text: model.getEOL(),
    }))
    focused.pushUndoStop()
    focused.executeEdits('datapilot.insertLineBreak', edits, inverseEdits => inverseEdits.map(edit => {
      const { endLineNumber, endColumn } = edit.range
      return new monaco.Selection(endLineNumber, endColumn, endLineNumber, endColumn)
    }))
    focused.pushUndoStop()
  },
})
monaco.editor.addKeybindingRule({
  keybinding: monaco.KeyMod.Shift | monaco.KeyCode.Enter,
  command: 'datapilot.insertLineBreak',
  when: 'editorTextFocus && !editorReadonly',
})
monaco.editor.addKeybindingRule({
  keybinding: monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyD,
  command: 'editor.action.copyLinesDownAction',
})
