/**
 * The Studio inspector panels (ADR 0015, S9; milestone ST6).
 *
 * Each panel states only what the toolchain established:
 *
 * - **Impact** is the server's `phero/impact` answer — the graph's
 *   `affected-by` envelope for the node under the cursor — grouped by
 *   surface and file. A node the span tables locate is a link.
 * - **Generated** is the server's `phero/generated` answer: the pure
 *   backends' output for one class over the live sources.
 * - **Verification** is the committed receipt, rendered at build time. The
 *   page only adds which sources the open buffers no longer match, by
 *   hashing them exactly as the receipt did (SHA-256 of the file's bytes).
 *
 * The panels are plain DOM outside the editor, so their content is
 * readable without Monaco's widgets.
 */
import type { editor as MonacoEditor, IRange } from 'monaco-editor';
import type { LspClient } from './lsp-client';
import { toPosition, toRange } from './adapter';
import type { StudioPayload } from './fallback';

const REFRESH_DELAY_MS = 250;

interface LspRange {
  start: { line: number; character: number };
  end: { line: number; character: number };
}

interface QueryNode {
  id: string;
  kind: string;
  name: string;
  file: string;
  application: string;
  depth?: number;
  parent?: string;
  via?: string;
}

interface Impact {
  envelope: { resolved?: string; results: QueryNode[] };
  locations: Record<string, { uri: string; range: LspRange }>;
}

interface Generated {
  domain: string;
  class: string;
  classes: string[];
  outputs: Array<{ backend: string; file: string; text: string; error?: string }>;
}

export interface PanelHost {
  root: HTMLElement;
  client: LspClient;
  editor: MonacoEditor.IStandaloneCodeEditor;
  payload: StudioPayload;
  models: Map<string, MonacoEditor.ITextModel>;
  uriOf: (name: string) => string;
  nameOf: (uri: string) => string;
  open: (name: string, range?: IRange) => void;
}

export interface Panels {
  /** Re-answers the visible panel after the sources changed. */
  sourcesChanged(): void;
}

const BACKEND_LABEL: Record<string, string> = {
  rust: 'Rust, from phero-backend-rust',
  jsonSchema: 'JSON Schema (wire profile), from phero-backend-jsonschema',
  cedar: 'Cedar policies, from phero-backend-cedar',
};

/** The surface a graph file belongs to: its extension. */
const surfaceOf = (file: string) => file.slice(file.lastIndexOf('.') + 1);

/** The last segment of a qualified name (`nz.example.support.Ticket` → `Ticket`). */
const simpleName = (name: string) => name.slice(name.lastIndexOf('.') + 1);

export function mountPanels(host: PanelHost): Panels {
  const { root, client, editor, payload } = host;
  const tabList = root.querySelector<HTMLElement>('[data-studio-inspector-tabs]')!;
  const tabs = [...tabList.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
  const panels = new Map(
    [...root.querySelectorAll<HTMLElement>('[data-studio-panel]')].map((panel) => [panel.dataset.studioPanel!, panel]),
  );
  let active = 'impact';

  function select(name: string, focus = false) {
    active = name;
    for (const tab of tabs) {
      const selected = tab.dataset.panel === name;
      tab.setAttribute('aria-selected', String(selected));
      tab.tabIndex = selected ? 0 : -1;
      if (selected && focus) tab.focus();
    }
    for (const [panelName, panel] of panels) panel.hidden = panelName !== name;
    root.dataset.studioInspector = name;
    refresh();
  }

  for (const tab of tabs) tab.addEventListener('click', () => select(tab.dataset.panel!));
  tabList.addEventListener('keydown', (event) => {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    const index = tabs.findIndex((tab) => tab.dataset.panel === active);
    const next =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? tabs.length - 1
          : (index + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    select(tabs[next]!.dataset.panel!, true);
    event.preventDefault();
  });

  // Every answer carries a sequence number, so a slow answer never paints
  // over a newer one.
  let sequence = 0;
  let timer: number | undefined;
  function refresh() {
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      const ticket = ++sequence;
      const current = () => ticket === sequence;
      if (active === 'impact') void refreshImpact(current);
      else if (active === 'generated') void refreshGenerated(current);
      else void refreshVerification();
    }, REFRESH_DELAY_MS);
  }
  editor.onDidChangeCursorPosition(() => {
    if (active !== 'verification') refresh();
  });
  editor.onDidChangeModel(() => refresh());

  /** The cursor as an LSP position in the active document, when it is served. */
  function cursor(): { uri: string; position: { line: number; character: number } } | undefined {
    const model = editor.getModel();
    const position = editor.getPosition();
    if (!model || !position) return undefined;
    const name = host.nameOf(model.uri.toString());
    if (!payload.files.some((file) => file.name === name && file.language)) return undefined;
    return { uri: model.uri.toString(), position: toPosition(position) };
  }

  // --- Impact -----------------------------------------------------------------
  const impactPanel = panels.get('impact')!;
  const impactSubject = impactPanel.querySelector<HTMLElement>('[data-studio-impact-subject]')!;
  const impactGroups = impactPanel.querySelector<HTMLElement>('[data-studio-impact-groups]')!;

  async function refreshImpact(current: () => boolean) {
    const at = cursor();
    const impact = at
      ? await client
          .request<Impact | null>('phero/impact', { textDocument: { uri: at.uri }, position: at.position })
          .catch(() => null)
      : null;
    if (!current()) return;
    impactPanel.dataset.state = impact ? 'answered' : 'empty';
    if (!impact) {
      impactSubject.textContent = 'Nothing the graph models is under the cursor.';
      impactGroups.replaceChildren();
      return;
    }
    const [subject, ...hits] = impact.envelope.results;
    impactPanel.dataset.subject = subject?.id ?? '';
    impactSubject.textContent = subject
      ? `${subject.kind} ${subject.name} (${subject.file}): ${hits.length} node${hits.length === 1 ? '' : 's'} may be affected.`
      : '';
    // Group by surface, then file, keeping the closure's order inside each.
    const groups = new Map<string, QueryNode[]>();
    for (const hit of hits) {
      const key = hit.file;
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key)!.push(hit);
    }
    const files = [...groups.keys()].sort(
      (a, b) => surfaceOf(a).localeCompare(surfaceOf(b)) || a.localeCompare(b),
    );
    impactGroups.replaceChildren(
      ...files.map((file) => {
        const section = document.createElement('section');
        section.className = 'studio-impact-group';
        section.dataset.file = file;
        const heading = document.createElement('h3');
        heading.textContent = `${file} (.${surfaceOf(file)})`;
        const list = document.createElement('ul');
        for (const hit of groups.get(file)!) {
          const item = document.createElement('li');
          const location = impact.locations[hit.id];
          const name = location ? host.nameOf(location.uri) : undefined;
          const target = name && host.models.has(name) ? name : undefined;
          const entry = document.createElement(target ? 'button' : 'span');
          entry.className = 'studio-impact-item';
          entry.dataset.node = hit.id;
          if (entry instanceof HTMLButtonElement) entry.type = 'button';
          const label = document.createElement('span');
          label.textContent = `${hit.kind} ${hit.name}`;
          const via = document.createElement('span');
          via.className = 'studio-impact-via';
          via.textContent = ` via ${hit.via ?? '?'}, depth ${hit.depth ?? '?'}`;
          entry.append(label, via);
          if (target && location) {
            entry.addEventListener('click', () => {
              host.open(target, toRange(location.range));
              editor.focus();
            });
          }
          item.append(entry);
          list.append(item);
        }
        section.append(heading, list);
        return section;
      }),
    );
  }

  // --- Generated --------------------------------------------------------------
  const generatedPanel = panels.get('generated')!;
  const picker = generatedPanel.querySelector<HTMLSelectElement>('[data-studio-generated-class]')!;
  const generatedStatus = generatedPanel.querySelector<HTMLElement>('[data-studio-generated-status]')!;
  const generatedOutputs = generatedPanel.querySelector<HTMLElement>('[data-studio-generated-outputs]')!;
  const firstDomain = payload.files.find((file) => file.language === 'mox')?.name;
  let selection: { domain: string; class: string } | undefined;

  async function generated(params: Record<string, unknown>): Promise<Generated | null> {
    return client.request<Generated | null>('phero/generated', params).catch(() => null);
  }

  async function refreshGenerated(current: () => boolean, picked?: string) {
    let answer: Generated | null = null;
    const at = cursor();
    if (picked && selection) {
      answer = await generated({ textDocument: { uri: selection.domain }, class: picked });
    } else if (at) {
      answer = await generated({ textDocument: { uri: at.uri }, position: at.position });
    }
    // Off a class, the panel keeps its class and re-answers it from the
    // current sources; with none yet, it starts at the domain's first class.
    if (!answer && selection) {
      answer = await generated({ textDocument: { uri: selection.domain }, class: selection.class });
    } else if (!answer && firstDomain) {
      answer = await generated({ textDocument: { uri: host.uriOf(firstDomain) } });
    }
    if (!current()) return;
    if (!answer) {
      generatedPanel.dataset.state = 'empty';
      generatedStatus.textContent = 'No class to generate.';
      generatedOutputs.replaceChildren();
      return;
    }
    selection = { domain: answer.domain, class: answer.class };
    generatedPanel.dataset.state = 'answered';
    generatedPanel.dataset.class = answer.class;
    const classes = answer.classes.includes(answer.class) ? answer.classes : [answer.class, ...answer.classes];
    picker.replaceChildren(
      ...classes.map((name) => {
        const option = document.createElement('option');
        option.value = name;
        option.textContent = simpleName(name);
        option.selected = name === answer!.class;
        return option;
      }),
    );
    generatedStatus.textContent = `${answer.class}, in ${host.nameOf(answer.domain)}`;
    generatedOutputs.replaceChildren(
      ...answer.outputs.map((output) => {
        const section = document.createElement('section');
        section.className = 'studio-generated-output';
        section.dataset.backend = output.backend;
        const heading = document.createElement('h3');
        heading.textContent = `${output.file}: ${BACKEND_LABEL[output.backend] ?? output.backend}`;
        section.append(heading);
        if (output.error) {
          const error = document.createElement('p');
          error.className = 'studio-generated-error';
          error.textContent = `Nothing generated: ${output.error}`;
          section.append(error);
        } else {
          const pre = document.createElement('pre');
          const code = document.createElement('code');
          code.textContent = output.text || '(nothing for this class)';
          pre.append(code);
          pre.tabIndex = 0;
          pre.setAttribute('aria-label', `${output.file} for ${simpleName(answer!.class)}`);
          section.append(pre);
        }
        return section;
      }),
    );
  }

  picker.addEventListener('change', () => {
    const ticket = ++sequence;
    void refreshGenerated(() => ticket === sequence, picker.value);
  });

  // --- Verification -----------------------------------------------------------
  const sourceRows = new Map(
    [...root.querySelectorAll<HTMLElement>('[data-studio-source]')].map((row) => [row.dataset.studioSource!, row]),
  );
  async function sha256(text: string): Promise<string | undefined> {
    if (!crypto?.subtle) return undefined;
    const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
    return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  }
  async function refreshVerification() {
    for (const source of payload.receiptSources) {
      const row = sourceRows.get(source.name);
      const model = host.models.get(source.name);
      const state = row?.querySelector<HTMLElement>('[data-studio-source-state]');
      if (!row || !model || !state) continue;
      const hash = await sha256(model.getValue());
      if (hash === undefined) {
        state.dataset.state = 'unknown';
        state.textContent = 'cannot be compared in this browser';
      } else if (hash === source.sha256) {
        state.dataset.state = 'covered';
        state.textContent = 'matches the receipt';
      } else {
        state.dataset.state = 'edited';
        state.textContent = 'edited: the receipt does not cover this text';
      }
      row.dataset.state = state.dataset.state;
    }
  }

  tabList.hidden = false;
  select('impact');
  void refreshVerification();

  return {
    sourcesChanged() {
      refresh();
      if (active !== 'verification') void refreshVerification();
    },
  };
}
