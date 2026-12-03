/**
 * The Monaco build Studio ships: the editor API plus only the contributions
 * the Studio uses. `monaco-editor`'s own entry (`editor.main.js`) registers
 * ~80 languages and the TypeScript/CSS/HTML/JSON workers; importing the API
 * and a curated contribution list keeps the lazy chunk to the editor itself.
 *
 * The editor worker (diffing, word-based helpers) is bundled same-origin by
 * Vite's `?worker` import, which the CSP's `worker-src 'self'` allows.
 */
import * as monaco from '@monaco/editor/editor.api.js';
import EditorWorker from '@monaco/editor/editor.worker.js?worker';

import '@monaco/base/browser/ui/codicons/codicon/codicon.css';
import '@monaco/base/browser/ui/codicons/codicon/codicon-modifiers.css';
import '@monaco/editor/browser/coreCommands.js';
import '@monaco/editor/browser/widget/codeEditor/codeEditorWidget.js';
import '@monaco/editor/common/standaloneStrings.js';
import '@monaco/editor/contrib/bracketMatching/browser/bracketMatching.js';
import '@monaco/editor/contrib/clipboard/browser/clipboard.js';
import '@monaco/editor/contrib/comment/browser/comment.js';
import '@monaco/editor/contrib/contextmenu/browser/contextmenu.js';
import '@monaco/editor/contrib/cursorUndo/browser/cursorUndo.js';
import '@monaco/editor/contrib/find/browser/findController.js';
import '@monaco/editor/contrib/folding/browser/folding.js';
import '@monaco/editor/contrib/gotoError/browser/gotoError.js';
import '@monaco/editor/contrib/gotoError/browser/markerSelectionStatus.js';
import '@monaco/editor/contrib/gotoSymbol/browser/goToCommands.js';
import '@monaco/editor/contrib/gotoSymbol/browser/link/goToDefinitionAtPosition.js';
import '@monaco/editor/contrib/hover/browser/hoverContribution.js';
import '@monaco/editor/contrib/linesOperations/browser/linesOperations.js';
import '@monaco/editor/contrib/rename/browser/rename.js';
import '@monaco/editor/contrib/semanticTokens/browser/documentSemanticTokens.js';
import '@monaco/editor/contrib/suggest/browser/suggestController.js';
import '@monaco/editor/contrib/tokenization/browser/tokenization.js';
import '@monaco/editor/contrib/wordHighlighter/browser/wordHighlighter.js';
import '@monaco/editor/contrib/wordOperations/browser/wordOperations.js';
import '@monaco/editor/standalone/browser/referenceSearch/standaloneReferenceSearch.js';

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

export { monaco };
