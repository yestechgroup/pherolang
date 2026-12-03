/**
 * The hand-written LSP → Monaco adapter (ADR 0015, ST4).
 *
 * Monaco speaks 1-based lines and columns in UTF-16 code units; the server,
 * offered no `positionEncodings`, speaks 0-based UTF-16 — so a position is
 * one offset away, never re-encoded. Each provider forwards one request and
 * maps the answer; a request the server rejects (or a worker that stopped)
 * yields "no result", never an editor error.
 */
import type { monaco as Monaco } from './monaco';
import type { LspClient } from './lsp-client';

type MonacoApi = typeof Monaco;

interface LspPosition {
  line: number;
  character: number;
}
interface LspRange {
  start: LspPosition;
  end: LspPosition;
}
interface LspLocation {
  uri: string;
  range: LspRange;
}
interface LspTextEdit {
  range: LspRange;
  newText: string;
}
interface LspMarkup {
  kind?: string;
  value: string;
}

export const toPosition = (position: Monaco.IPosition): LspPosition => ({
  line: position.lineNumber - 1,
  character: position.column - 1,
});

export const toRange = (range: LspRange): Monaco.IRange => ({
  startLineNumber: range.start.line + 1,
  startColumn: range.start.character + 1,
  endLineNumber: range.end.line + 1,
  endColumn: range.end.character + 1,
});

async function quietly<T>(request: Promise<T>): Promise<T | null> {
  try {
    return await request;
  } catch {
    return null;
  }
}

const documentOf = (model: Monaco.editor.ITextModel) => ({ uri: model.uri.toString() });

/** The server's semantic-token legend, from its `initialize` result. */
export interface SemanticLegend {
  tokenTypes: string[];
  tokenModifiers: string[];
}

export function registerProviders(
  monaco: MonacoApi,
  client: LspClient,
  languages: string[],
  legend: SemanticLegend | undefined,
): void {
  const toLocation = (location: LspLocation): Monaco.languages.Location => ({
    uri: monaco.Uri.parse(location.uri),
    range: toRange(location.range),
  });

  for (const language of languages) {
    monaco.languages.registerHoverProvider(language, {
      async provideHover(model, position) {
        const hover = await quietly(
          client.request<{ contents: LspMarkup | LspMarkup[] | string; range?: LspRange } | null>(
            'textDocument/hover',
            { textDocument: documentOf(model), position: toPosition(position) },
          ),
        );
        if (!hover) return null;
        const contents = Array.isArray(hover.contents) ? hover.contents : [hover.contents];
        return {
          contents: contents.map((content) => ({
            value: typeof content === 'string' ? content : content.value,
          })),
          range: hover.range ? toRange(hover.range) : undefined,
        };
      },
    });

    monaco.languages.registerDefinitionProvider(language, {
      async provideDefinition(model, position) {
        const target = await quietly(
          client.request<LspLocation | LspLocation[] | null>('textDocument/definition', {
            textDocument: documentOf(model),
            position: toPosition(position),
          }),
        );
        if (!target) return null;
        return (Array.isArray(target) ? target : [target]).map(toLocation);
      },
    });

    monaco.languages.registerReferenceProvider(language, {
      async provideReferences(model, position, context) {
        const locations = await quietly(
          client.request<LspLocation[] | null>('textDocument/references', {
            textDocument: documentOf(model),
            position: toPosition(position),
            context: { includeDeclaration: context.includeDeclaration },
          }),
        );
        return (locations ?? []).map(toLocation);
      },
    });

    monaco.languages.registerRenameProvider(language, {
      async provideRenameEdits(model, position, newName) {
        let edit: {
          changes?: Record<string, LspTextEdit[]>;
          documentChanges?: Array<{ textDocument: { uri: string }; edits: LspTextEdit[] }>;
        } | null;
        try {
          edit = await client.request('textDocument/rename', {
            textDocument: documentOf(model),
            position: toPosition(position),
            newName,
          });
        } catch (error) {
          // A refused rename (a cross-document rename, an invalid name) is the
          // server's message, shown by Monaco's rename widget.
          return { edits: [], rejectReason: (error as Error).message };
        }
        const edits: Monaco.languages.IWorkspaceTextEdit[] = [];
        const push = (uri: string, textEdits: LspTextEdit[]) => {
          for (const textEdit of textEdits) {
            edits.push({
              resource: monaco.Uri.parse(uri),
              textEdit: { range: toRange(textEdit.range), text: textEdit.newText },
              versionId: undefined,
            });
          }
        };
        for (const [uri, textEdits] of Object.entries(edit?.changes ?? {})) push(uri, textEdits);
        for (const change of edit?.documentChanges ?? []) push(change.textDocument.uri, change.edits);
        return { edits };
      },
    });

    monaco.languages.registerCompletionItemProvider(language, {
      triggerCharacters: ['.', ':'],
      async provideCompletionItems(model, position) {
        const answer = await quietly(
          client.request<
            | CompletionItem[]
            | { isIncomplete?: boolean; items: CompletionItem[] }
            | null
          >('textDocument/completion', {
            textDocument: documentOf(model),
            position: toPosition(position),
          }),
        );
        const items = Array.isArray(answer) ? answer : (answer?.items ?? []);
        const word = model.getWordUntilPosition(position);
        const fallback: Monaco.IRange = {
          startLineNumber: position.lineNumber,
          endLineNumber: position.lineNumber,
          startColumn: word.startColumn,
          endColumn: word.endColumn,
        };
        return {
          incomplete: !Array.isArray(answer) && Boolean(answer?.isIncomplete),
          suggestions: items.map((item) => ({
            label: item.label,
            kind: completionKind(monaco, item.kind),
            detail: item.detail,
            documentation:
              typeof item.documentation === 'string'
                ? item.documentation
                : item.documentation
                  ? { value: item.documentation.value }
                  : undefined,
            insertText: item.textEdit?.newText ?? item.insertText ?? item.label,
            insertTextRules:
              item.insertTextFormat === 2
                ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet
                : undefined,
            range: item.textEdit?.range ? toRange(item.textEdit.range) : fallback,
            sortText: item.sortText,
            filterText: item.filterText,
          })),
        };
      },
    });

    if (legend) {
      monaco.languages.registerDocumentSemanticTokensProvider(language, {
        getLegend: () => legend,
        async provideDocumentSemanticTokens(model) {
          const tokens = await quietly(
            client.request<{ data: number[] } | null>('textDocument/semanticTokens/full', {
              textDocument: documentOf(model),
            }),
          );
          return tokens ? { data: new Uint32Array(tokens.data) } : null;
        },
        releaseDocumentSemanticTokens() {},
      });
    }
  }
}

interface CompletionItem {
  label: string;
  kind?: number;
  detail?: string;
  documentation?: string | LspMarkup;
  insertText?: string;
  insertTextFormat?: number;
  textEdit?: { range: LspRange; newText: string };
  sortText?: string;
  filterText?: string;
}

/** LSP `CompletionItemKind` (1-based) → Monaco's enum. */
function completionKind(monaco: MonacoApi, kind: number | undefined) {
  const Kind = monaco.languages.CompletionItemKind;
  const table: Record<number, Monaco.languages.CompletionItemKind> = {
    1: Kind.Text,
    2: Kind.Method,
    3: Kind.Function,
    4: Kind.Constructor,
    5: Kind.Field,
    6: Kind.Variable,
    7: Kind.Class,
    8: Kind.Interface,
    9: Kind.Module,
    10: Kind.Property,
    11: Kind.Unit,
    12: Kind.Value,
    13: Kind.Enum,
    14: Kind.Keyword,
    15: Kind.Snippet,
    16: Kind.Color,
    17: Kind.File,
    18: Kind.Reference,
    19: Kind.Folder,
    20: Kind.EnumMember,
    21: Kind.Constant,
    22: Kind.Struct,
    23: Kind.Event,
    24: Kind.Operator,
    25: Kind.TypeParameter,
  };
  return table[kind ?? 1] ?? Kind.Text;
}

/** An LSP diagnostic as the page renders it. */
export interface LspDiagnostic {
  range: LspRange;
  severity?: number;
  code?: string | number;
  source?: string;
  message: string;
}

/** LSP `DiagnosticSeverity` → Monaco marker severity. */
export function markerSeverity(monaco: MonacoApi, severity: number | undefined) {
  switch (severity) {
    case 2:
      return monaco.MarkerSeverity.Warning;
    case 3:
      return monaco.MarkerSeverity.Info;
    case 4:
      return monaco.MarkerSeverity.Hint;
    default:
      return monaco.MarkerSeverity.Error;
  }
}
