/** The Studio's shared page contract: the payload shape and the fallback. */

export interface StudioPayload {
  /** The worker's MemoryFs directory (`/studio/support`). */
  base: string;
  /** Where `pnpm sync-studio` installs the worker (`/studio`). */
  workerBase: string;
  /** The example's files in explorer order; `language` is a surface id. */
  files: Array<{ name: string; text: string; language: string | null }>;
  /** Read-only files the example imports from outside it: worker path → text. */
  support: Record<string, string>;
  /** The guided "break it" edits (`site/data/studio/scenarios.json`, ST5). */
  scenarios: StudioScenario[];
  /** The verification receipt's hash of each example file (ST6). */
  receiptSources: Array<{ name: string; sha256: string }>;
}

/** One guided edit: every `find` occurs exactly once in `file` (CI-pinned). */
export interface StudioScenario {
  id: string;
  title: string;
  file: string;
  edits: Array<{ find: string; replace: string }>;
  narration: string;
  /** Every file the edit breaks, with the codes it reports there. */
  expect: Record<string, string[]>;
}

/**
 * Shows the banner over the server-rendered read-only files. Safe to call at
 * any point: before Monaco mounts the static files are still visible, and
 * after it the editor is hidden and they come back.
 */
export function fallBack(reason: string): void {
  const root = document.querySelector<HTMLElement>('[data-studio]');
  if (!root || root.dataset.studioState === 'failed') return;
  root.dataset.studioState = 'failed';
  const detail = root.querySelector<HTMLElement>('[data-studio-banner-detail]');
  if (detail) detail.textContent = reason;
  for (const selector of ['[data-studio-banner]', '[data-studio-static]']) {
    const element = root.querySelector<HTMLElement>(selector);
    if (element) element.hidden = false;
  }
  for (const selector of [
    '[data-studio-editor]',
    '[data-studio-tabs]',
    '[data-studio-problems]',
    '[data-studio-inspector-tabs]',
    '[data-studio-panel="impact"]',
    '[data-studio-panel="generated"]',
  ]) {
    const element = root.querySelector<HTMLElement>(selector);
    if (element) element.hidden = true;
  }
  // The Verification panel is the receipt, rendered at build time: it needs
  // no language service, so it stays.
  const verification = root.querySelector<HTMLElement>('[data-studio-panel="verification"]');
  if (verification) verification.hidden = false;
}
