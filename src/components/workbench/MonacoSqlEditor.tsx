import { useEffect, useRef } from "react";
import * as monaco from "monaco-editor";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import { useTheme } from "@/components/theme-provider";

type MonacoHost = typeof globalThis & {
  MonacoEnvironment?: { getWorker: (_moduleId: string, _label: string) => Worker };
};

// Bundle the worker with Vite. No CDN or remote code is required by the WebView.
const host = globalThis as MonacoHost;
host.MonacoEnvironment ??= { getWorker: () => new EditorWorker() };

interface MonacoSqlEditorProps {
  id: string;
  language?: string;
  value: string;
  completionItems?: readonly string[];
  onChange: (value: string) => void;
  onRun?: (sql: string, offset: number) => void;
  onSelection?: (sql: string, offset: number) => void;
  error?: { offset: number; message: string } | null;
}

export function MonacoSqlEditor({ id, language = "sql", value, onChange, onRun, onSelection, error, completionItems }: MonacoSqlEditorProps) {
  const container = useRef<HTMLDivElement>(null);
  const editor = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const model = useRef<monaco.editor.ITextModel | null>(null);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const runRef = useRef(onRun);
  runRef.current = onRun;
  const selectionRef = useRef(onSelection);
  selectionRef.current = onSelection;
  const { theme } = useTheme();

  useEffect(() => {
    if (!container.current) return;
    const uri = monaco.Uri.parse(`inmemory://anandb/${encodeURIComponent(id)}.sql`);
    const textModel = monaco.editor.createModel(value, "sql", uri);
    model.current = textModel;
    const instance = monaco.editor.create(container.current, {
      model: textModel,
      automaticLayout: true,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      fontSize: 13,
      tabSize: 2,
      insertSpaces: true,
      wordWrap: "on",
      renderWhitespace: "selection",
      fixedOverflowWidgets: true,
      accessibilitySupport: "auto",
    });
    editor.current = instance;
    const subscription = instance.onDidChangeModelContent(() => {
      onChangeRef.current(textModel.getValue());
    });
    const selectionSubscription = instance.onDidChangeCursorSelection(() => {
      const range = instance.getSelection();
      selectionRef.current?.(range && !range.isEmpty() ? textModel.getValueInRange(range) : "",
        range && !range.isEmpty() ? textModel.getOffsetAt(range.getStartPosition()) : 0);
    });
    const runAction = instance.addAction({
      id: "anandb.execute", label: "Execute selected SQL or script",
      keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter],
      run: () => {
        const range = instance.getSelection();
        runRef.current?.(range && !range.isEmpty() ? textModel.getValueInRange(range) : textModel.getValue(),
          range && !range.isEmpty() ? textModel.getOffsetAt(range.getStartPosition()) : 0);
      },
    });
    return () => {
      selectionSubscription.dispose();
      runAction.dispose();
      subscription.dispose();
      instance.dispose();
      textModel.dispose();
      editor.current = null;
      model.current = null;
    };
    // A Dockview panel has a stable document id for its whole lifetime.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);

  useEffect(() => {
    if (model.current) monaco.editor.setModelLanguage(model.current, language);
  }, [id, language]);

  useEffect(() => {
    if (model.current && model.current.getValue() !== value) {
      const instance = editor.current;
      if (!instance) return;
      instance.pushUndoStop();
      instance.executeEdits("anandb.sql-tools", [{ range: model.current.getFullModelRange(), text: value }]);
      instance.pushUndoStop();
    }
  }, [value]);

  useEffect(() => {
    const textModel = model.current;
    if (!textModel || !completionItems?.length) return;
    // Completion inserts only bare word identifiers. Quoted or otherwise special
    // identifiers remain editable as written by their database operator.
    const names = [...new Set(completionItems.filter(name => /^[a-z_][a-z_0-9]*$/i.test(name)))].slice(0, 4_096);
    const provider = monaco.languages.registerCompletionItemProvider(textModel.getLanguageId(), {
      provideCompletionItems(current, position) {
        if (current !== textModel) return { suggestions: [] };
        const word = current.getWordUntilPosition(position);
        const range = new monaco.Range(position.lineNumber, word.startColumn, position.lineNumber, word.endColumn);
        return { suggestions: names.map(name => ({
          label: name, kind: monaco.languages.CompletionItemKind.Field, insertText: name, range,
        })) };
      },
    });
    return () => provider.dispose();
  }, [id, language, completionItems]);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      monaco.editor.setTheme(
        theme === "dark" || (theme === "system" && media.matches) ? "vs-dark" : "vs",
      );
    };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme]);

  useEffect(() => {
    const textModel = model.current;
    if (!textModel) return;
    const position = error ? textModel.getPositionAt(error.offset) : null;
    monaco.editor.setModelMarkers(textModel, "sql-execution", position && error ? [{
      severity: monaco.MarkerSeverity.Error, message: error.message,
      startLineNumber: position.lineNumber, endLineNumber: position.lineNumber,
      startColumn: position.column, endColumn: position.column + 1,
    }] : []);
    if (position) editor.current?.revealPositionInCenter(position);
  }, [error, id]);

  return <div ref={container} aria-label="SQL 代码编辑器" className="h-full min-h-0 w-full" />;
}
