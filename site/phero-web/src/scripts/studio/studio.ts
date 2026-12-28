/**
 * Phero Lang Studio: Monaco over the real language server (ADR 0015, ST4).
 *
 * `mountStudio` starts the worker first — if the release asset is missing or
 * WebAssembly is refused, the page falls back before Monaco is fetched —
 * then mounts one editor with one model per file, opens every surface file
 * with the server, and renders the server's diagnostics both as markers and
 * in the plain-DOM Problems panel. The explorer and the tabs are plain DOM
 * too; only the editor is Monaco.
 */
import { fallBack, type StudioPayload } from './fallback';
import { LspClient, startWorker } from './lsp-client';
import {
  markerSeverity,
  registerProviders,
  toRange,
  type LspDiagnostic,
  type SemanticLegend,
} from './adapter';
import { mountPanels, type Panels } from './panels';

const CHANGE_DELAY_MS = 200;

export async function mountStudio(root: HTMLElement, payload: StudioPayload): Promise<void> {
  const workerFiles: Record<string, string> = { ...payload.support };
  for (const file of payload.files) workerFiles[`${payload.base}/${file.name}`] = file.text;

  const [worker, { monaco }, languageModule] = await Promise.all([
    startWorker(payload.workerBase, workerFiles),
    import('./monaco'),
    import('./languages'),
  ]);

  const diagnostics = new Map<string, LspDiagnostic[]>();
  const uriOf = (name: string) => `file://${payload.base}/${name}`;
  const nameOf = (uri: string) => {
    const prefix = `file://${payload.base}/`;
    return uri.startsWith(prefix) ? uri.slice(prefix.length) : uri;
  };

  const client = new LspClient(
    worker,
    (method, params) => {
      if (method !== 'textDocument/publishDiagnostics') return;
      const { uri, diagnostics: published } = params as {
        uri: string;
        diagnostics: LspDiagnostic[];
      };
      diagnostics.set(uri, published);
      const model = monaco.editor.getModel(monaco.Uri.parse(uri));
      if (model) {
        monaco.editor.setModelMarkers(
          model,
          'pherolang',
          published.map((diagnostic) => ({
            ...toRange(diagnostic.range),
            severity: markerSeverity(monaco, diagnostic.severity),
            message: diagnostic.message,
            code: diagnostic.code === undefined ? undefined : String(diagnostic.code),
            source: diagnostic.source,
          })),
        );
      }
      renderProblems();
    },
    (message) => fallBack(`The language service stopped: ${message}`),
  );

  const initialized = await client.request<{
    capabilities: { semanticTokensProvider?: { legend?: SemanticLegend } };
  }>('initialize', { capabilities: {}, processId: null, rootUri: null });
  client.notify('initialized', {});

  const languages = languageModule.registerLanguages(monaco);
  const themes = languageModule.defineThemes(monaco);
  registerProviders(
    monaco,
    client,
    languages,
    initialized.capabilities.semanticTokensProvider?.legend,
  );

  // --- models ---------------------------------------------------------------
  const models = new Map<string, ReturnType<typeof monaco.editor.createModel>>();
  for (const file of payload.files) {
    const language = file.language && languages.includes(file.language) ? file.language : 'plaintext';
    models.set(file.name, monaco.editor.createModel(file.text, language, monaco.Uri.parse(uriOf(file.name))));
  }
  const served = (name: string) => payload.files.find((file) => file.name === name)?.language;

  // --- the editor -----------------------------------------------------------
  const host = root.querySelector<HTMLElement>('[data-studio-editor]')!;
  const staticFiles = root.querySelector<HTMLElement>('[data-studio-static]');
  const tabs = root.querySelector<HTMLElement>('[data-studio-tabs]')!;
  const problems = root.querySelector<HTMLElement>('[data-studio-problems]')!;
  host.hidden = false;
  tabs.hidden = false;
  problems.hidden = false;
  if (staticFiles) staticFiles.hidden = true;

  const dark = window.matchMedia('(prefers-color-scheme: dark)');
  const themeFor = () => {
    const forced = document.documentElement.dataset.theme;
    return (forced ? forced === 'dark' : dark.matches) ? themes.dark : themes.light;
  };
  const editor = monaco.editor.create(host, {
    model: null,
    theme: themeFor(),
    automaticLayout: true,
    minimap: { enabled: false },
    fontFamily: "'IBM Plex Mono', ui-monospace, monospace",
    fontSize: 13,
    scrollBeyondLastLine: false,
    'semanticHighlighting.enabled': true,
    ariaLabel: 'Phero Lang Studio editor',
  });
  dark.addEventListener('change', () => monaco.editor.setTheme(themeFor()));

  // --- tabs and explorer ----------------------------------------------------
  const opened: string[] = [];
  let active: string | undefined;

  function renderTabs() {
    tabs.replaceChildren(
      ...opened.map((name) => {
        const tab = document.createElement('button');
        tab.type = 'button';
        tab.role = 'tab';
        tab.className = 'studio-tab';
        tab.id = `studio-tab-${name.replace(/[^A-Za-z0-9]/g, '-')}`;
        tab.setAttribute('aria-selected', String(name === active));
        tab.setAttribute('aria-controls', 'studio-editor');
        tab.tabIndex = name === active ? 0 : -1;
        tab.textContent = name;
        tab.dataset.file = name;
        const count = (diagnostics.get(uriOf(name)) ?? []).length;
        if (count > 0) {
          const badge = document.createElement('span');
          badge.className = 'studio-badge';
          badge.textContent = String(count);
          badge.setAttribute('aria-label', `${count} problem${count === 1 ? '' : 's'}`);
          tab.append(' ', badge);
        }
        tab.addEventListener('click', () => open(name));
        return tab;
      }),
    );
  }

  tabs.addEventListener('keydown', (event) => {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key) || !active) return;
    const index = opened.indexOf(active);
    const next =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? opened.length - 1
          : (index + (event.key === 'ArrowRight' ? 1 : -1) + opened.length) % opened.length;
    const target = opened[next];
    if (target) open(target);
    tabs.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
    event.preventDefault();
  });

  function open(name: string, range?: { startLineNumber: number; startColumn: number }) {
    const model = models.get(name);
    if (!model) return;
    if (!opened.includes(name)) opened.push(name);
    active = name;
    editor.setModel(model);
    editor.updateOptions({ readOnly: !served(name) });
    if (range) {
      editor.setPosition({ lineNumber: range.startLineNumber, column: range.startColumn });
      editor.revealLineInCenter(range.startLineNumber);
    }
    for (const link of root.querySelectorAll<HTMLElement>('[data-studio-explorer] [data-file]')) {
      if (link.dataset.file === name) link.setAttribute('aria-current', 'true');
      else link.removeAttribute('aria-current');
    }
    root.dataset.studioActive = name;
    renderTabs();
  }

  for (const link of root.querySelectorAll<HTMLAnchorElement>('[data-studio-explorer] [data-file]')) {
    link.addEventListener('click', (event) => {
      event.preventDefault();
      open(link.dataset.file!);
      editor.focus();
    });
  }

  // Go-to-definition and references land in another file: switch the tab.
  monaco.editor.registerEditorOpener({
    openCodeEditor(_source, resource, selectionOrPosition) {
      const name = nameOf(resource.toString());
      if (!models.has(name)) return false;
      const range =
        selectionOrPosition && 'startLineNumber' in selectionOrPosition
          ? selectionOrPosition
          : selectionOrPosition
            ? { startLineNumber: selectionOrPosition.lineNumber, startColumn: selectionOrPosition.column }
            : undefined;
      open(name, range);
      return true;
    },
  });

  // --- the Problems panel ---------------------------------------------------
  const list = problems.querySelector<HTMLElement>('[data-studio-problems-list]')!;
  const empty = problems.querySelector<HTMLElement>('[data-studio-problems-empty]')!;
  const total = problems.querySelector<HTMLElement>('[data-studio-problems-count]')!;

  function renderProblems() {
    const rows: HTMLElement[] = [];
    const severityWord = ['error', 'error', 'warning', 'info', 'hint'];
    for (const file of payload.files) {
      for (const diagnostic of diagnostics.get(uriOf(file.name)) ?? []) {
        const item = document.createElement('li');
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'studio-problem';
        button.dataset.file = file.name;
        const line = diagnostic.range.start.line + 1;
        const column = diagnostic.range.start.character + 1;
        const severity = severityWord[diagnostic.severity ?? 1] ?? 'error';
        button.dataset.severity = severity;
        const where = document.createElement('span');
        where.className = 'studio-problem-where';
        where.textContent = `${file.name}:${line}:${column}`;
        const what = document.createElement('span');
        what.className = 'studio-problem-what';
        // A driver message already leads with its numeric code; print it once.
        const code =
          diagnostic.code && !diagnostic.message.startsWith(`${diagnostic.code} `)
            ? ` ${diagnostic.code}`
            : '';
        what.textContent = `${severity}${code}: ${diagnostic.message}`;
        button.append(where, ' ', what);
        button.addEventListener('click', () => {
          open(file.name, toRange(diagnostic.range));
          editor.focus();
        });
        item.append(button);
        rows.push(item);
      }
    }
    list.replaceChildren(...rows);
    empty.hidden = rows.length > 0;
    total.textContent = String(rows.length);
    renderTabs();
  }

  // --- document sync --------------------------------------------------------
  let panels: Panels | undefined;
  const pending = new Map<string, number>();
  for (const file of payload.files) {
    if (!served(file.name)) continue;
    const model = models.get(file.name)!;
    client.notify('textDocument/didOpen', {
      textDocument: {
        uri: uriOf(file.name),
        languageId: file.language,
        version: model.getVersionId(),
        text: model.getValue(),
      },
    });
    model.onDidChangeContent(() => {
      clearTimeout(pending.get(file.name));
      pending.set(
        file.name,
        window.setTimeout(() => {
          pending.delete(file.name);
          client.notify('textDocument/didChange', {
            textDocument: { uri: uriOf(file.name), version: model.getVersionId() },
            contentChanges: [{ text: model.getValue() }],
          });
          panels?.sourcesChanged();
        }, CHANGE_DELAY_MS),
      );
    });
  }

  // --- guided "break it" scenarios (ST5) -------------------------------------
  // Each scenario starts from the pristine example: every edited model is
  // put back first, then the scenario's edits land as one undoable edit in
  // its file. Each `find` occurs exactly once where it applies (CI-pinned),
  // so its offset is the edit's range.
  const pristine = new Map(payload.files.map((file) => [file.name, file.text]));
  const section = root.querySelector<HTMLElement>('[data-studio-scenarios]');
  const note = root.querySelector<HTMLElement>('[data-studio-scenario-note]');
  const narration = root.querySelector<HTMLElement>('[data-studio-scenario-narration]');
  const buttons = [...root.querySelectorAll<HTMLButtonElement>('[data-scenario]')];

  function restore() {
    for (const [name, text] of pristine) {
      const model = models.get(name);
      if (model && model.getValue() !== text) model.setValue(text);
    }
  }

  function markScenario(id: string | undefined) {
    for (const button of buttons) button.setAttribute('aria-pressed', String(button.dataset.scenario === id));
    if (id) root.dataset.studioScenario = id;
    else delete root.dataset.studioScenario;
  }

  function applyScenario(id: string) {
    const scenario = payload.scenarios.find((candidate) => candidate.id === id);
    const model = scenario && models.get(scenario.file);
    if (!scenario || !model) return;
    restore();
    let first: { startLineNumber: number; startColumn: number } | undefined;
    for (const edit of scenario.edits) {
      // Each edit is located in the text the previous one left — the order
      // the CI test applies them in.
      const start = model.getValue().indexOf(edit.find);
      if (start < 0) return;
      const from = model.getPositionAt(start);
      const to = model.getPositionAt(start + edit.find.length);
      model.pushEditOperations(
        [],
        [{ range: new monaco.Range(from.lineNumber, from.column, to.lineNumber, to.column), text: edit.replace }],
        () => null,
      );
      first ??= { startLineNumber: from.lineNumber, startColumn: from.column };
    }
    open(scenario.file, first);
    markScenario(id);
    if (narration) narration.textContent = scenario.narration;
    if (note) note.hidden = false;
  }

  for (const button of buttons) {
    button.addEventListener('click', () => applyScenario(button.dataset.scenario!));
  }
  root.querySelector('[data-studio-scenario-reset]')?.addEventListener('click', () => {
    restore();
    markScenario(undefined);
    if (note) note.hidden = true;
    buttons[0]?.focus();
  });
  if (section) section.hidden = buttons.length === 0;

  const first = payload.files.find((file) => file.name.endsWith('.mox')) ?? payload.files[0];
  if (first) open(first.name);
  renderProblems();

  // --- inspector panels (ST6) -------------------------------------------------
  panels = mountPanels({ root, client, editor, payload, models, uriOf, nameOf, open });
  root.dataset.studioState = 'ready';
}
