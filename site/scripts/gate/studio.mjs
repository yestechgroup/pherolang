/**
 * Check — Phero Lang Studio in a real browser (ADR 0015, ST4).
 *
 * `/studio` is served from the built tree with the production CSP from
 * `phero-web/public/_headers` (so a missing `'wasm-unsafe-eval'` is a red
 * gate, not a production surprise), then driven by Playwright:
 *
 *   * **With the worker** (`dist/client/studio/phero_lsp_wasm_bg.wasm`, from
 *     `pnpm sync-studio` or `scripts/build-studio-wasm.sh`): the editor
 *     reaches `ready` with no problems; hovering `Ticket` in `support.mox`
 *     shows the server's hover; renaming the class breaks the policy and the
 *     design, which the Problems panel reports **without either file being
 *     opened**; a problem opens its file; and axe finds no serious or critical
 *     violation in the chrome around the editor. This is issue #490's done
 *     criterion, executed. Then every guided scenario (ST5) is clicked in
 *     the sidebar and must light up exactly its pinned files and codes.
 *   * **Without the worker** (the site's own CI build, which never builds
 *     it): the page must fall back — banner shown, read-only highlighted
 *     files visible, editor hidden — and the fallback passes axe.
 *
 * `PHERO_STUDIO_REQUIRED=1` turns a missing worker into a failure: the
 * `studio` CI job builds the worker and sets it, so the smoke test cannot be
 * skipped silently there.
 */

import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

import AxeBuilder from '@axe-core/playwright';
import { chromium } from 'playwright';

import { APPS } from './paths.mjs';
import { startStaticServer } from './static-server.mjs';

const NAME = 'studio';
const INSTALL = 'cd site && pnpm exec playwright install chromium';
const ROUTE = '/studio/';
const AXE_TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];
const STATE_TIMEOUT_MS = 90_000;
const SCENARIOS = join(APPS.web.packageDir, '..', 'data', 'studio', 'scenarios.json');

/**
 * The production CSP for every marketing response: the `/*` rule's
 * `Content-Security-Policy` in `_headers`. `upgrade-insecure-requests` is
 * dropped because the gate serves plain http on 127.0.0.1, where upgrading
 * would send every request to a port with no TLS; every other directive is
 * enforced as written.
 */
export function productionCsp(headersText) {
  const line = headersText
    .split('\n')
    .map((text) => text.trim())
    .find((text) => text.startsWith('Content-Security-Policy:'));
  if (!line) return null;
  return line
    .slice('Content-Security-Policy:'.length)
    .split(';')
    .map((directive) => directive.trim())
    .filter((directive) => directive !== '' && directive !== 'upgrade-insecure-requests')
    .join('; ');
}

const firstLine = (error) => String(error?.message ?? error).split('\n')[0];

async function axeProblems(page, label) {
  const analysis = await new AxeBuilder({ page })
    .withTags(AXE_TAGS)
    // Monaco's own DOM is the editor component's accessibility contract
    // (its screen-reader mode and ARIA live region), not this page's chrome.
    .exclude('.monaco-editor')
    .analyze();
  return analysis.violations
    .filter((violation) => violation.impact === 'serious' || violation.impact === 'critical')
    .map(
      (violation) =>
        `${label}: axe ${violation.impact} ${violation.id} — ${violation.help} (${violation.nodes.length} node${violation.nodes.length === 1 ? '' : 's'})`,
    );
}

async function smokeReady(page, lines, problems) {
  const root = page.locator('[data-studio]');
  if (!(await page.locator('[data-studio-static]').isHidden())) {
    problems.push('ready: the static files are still visible beside the editor');
  }
  const count = await page.locator('[data-studio-problems-count]').textContent();
  if (count?.trim() !== '0') {
    problems.push(`ready: the example should open with no problems, the panel counts ${count}`);
  }
  if ((await root.getAttribute('data-studio-active')) !== 'support.mox') {
    problems.push('ready: support.mox is not the first open file');
  }

  // Hover: the server's markdown for the class declaration.
  const ticket = page
    .locator('.monaco-editor .view-line', { hasText: 'class Ticket {' })
    .locator('span span', { hasText: /^Ticket$/ })
    .first();
  await ticket.waitFor({ timeout: 15_000 });
  await ticket.hover();
  const hover = page.locator('.monaco-hover', { hasText: 'class Ticket' });
  try {
    await hover.first().waitFor({ state: 'visible', timeout: 15_000 });
    lines.push('ok   hover on `Ticket` shows the server\'s `class Ticket`');
  } catch {
    problems.push('hover: no hover reading `class Ticket` appeared over `Ticket` in support.mox');
  }
  await page.mouse.move(0, 0);

  // Break: rename the class in the domain; the policy and the design —
  // never opened in the editor — must report it.
  await ticket.dblclick();
  await page.keyboard.type('Tickett');
  const broken = page.locator('.studio-problem[data-file="support.actor"]');
  try {
    await broken.first().waitFor({ state: 'visible', timeout: 30_000 });
    const designProblems = await page.locator('.studio-problem[data-file="support.ddd"]').count();
    lines.push(
      `ok   breaking support.mox surfaces ${await broken.count()} problem(s) in support.actor and ${designProblems} in support.ddd`,
    );
    if (designProblems === 0) problems.push('break: support.ddd reports nothing after support.mox broke');
  } catch {
    problems.push('break: renaming `Ticket` in support.mox surfaced no problem in support.actor');
    return;
  }

  // A problem opens its file.
  await broken.first().click();
  try {
    await page.waitForFunction(
      () => document.querySelector('[data-studio]')?.dataset.studioActive === 'support.actor',
      null,
      { timeout: 10_000 },
    );
    lines.push('ok   a problem opens its file in a tab');
  } catch {
    problems.push('problems: clicking a support.actor problem did not open support.actor');
  }
}

/**
 * The guided scenarios (ST5), clicked in the sidebar: each must leave the
 * Problems panel listing exactly the files `site/data/studio/scenarios.json`
 * pins — the CLI's `expect`, mirrored by the language server's own test —
 * with each pinned code in that file's rows; Reset must clear the panel.
 */
async function smokeScenarios(page, lines, problems) {
  const { scenarios } = JSON.parse(readFileSync(SCENARIOS, 'utf8'));
  if (!(await page.locator('[data-studio-scenarios]').isVisible())) {
    problems.push('scenarios: the Break it section is not visible once the editor runs');
    return;
  }
  for (const scenario of scenarios) {
    await page.locator(`[data-scenario="${scenario.id}"]`).click();
    try {
      await page.waitForFunction(
        (expect) => {
          const rows = [...document.querySelectorAll('.studio-problem')];
          const files = [...new Set(rows.map((row) => row.dataset.file))].sort();
          const wanted = Object.keys(expect).sort();
          if (JSON.stringify(files) !== JSON.stringify(wanted)) return false;
          return wanted.every((file) =>
            expect[file].every((code) =>
              rows.some((row) => row.dataset.file === file && row.textContent.includes(code)),
            ),
          );
        },
        scenario.expect,
        { timeout: 30_000 },
      );
      const pressed = await page.locator(`[data-scenario="${scenario.id}"]`).getAttribute('aria-pressed');
      if (pressed !== 'true') problems.push(`scenario ${scenario.id}: its button is not marked pressed`);
      const told = await page.locator('[data-studio-scenario-narration]').textContent();
      if (told?.trim() !== scenario.narration) problems.push(`scenario ${scenario.id}: the narration is not shown`);
      lines.push(`ok   scenario ${scenario.id}: ${Object.keys(scenario.expect).join(', ')}`);
    } catch {
      const seen = await page.locator('.studio-problem').evaluateAll((rows) =>
        rows.map((row) => row.textContent.trim().slice(0, 120)),
      );
      problems.push(
        `scenario ${scenario.id}: the Problems panel never matched ${JSON.stringify(scenario.expect)} — it shows ${JSON.stringify(seen)}`,
      );
    }
  }
  await page.locator('[data-studio-scenario-reset]').click();
  try {
    await page.waitForFunction(
      () => document.querySelector('[data-studio-problems-count]')?.textContent?.trim() === '0',
      null,
      { timeout: 30_000 },
    );
    lines.push('ok   Reset restores a clean example');
  } catch {
    problems.push('scenarios: Reset did not bring the Problems panel back to 0');
  }
}

export const check = {
  name: NAME,
  title: '/studio: worker smoke test (open, hover, break, see the problem) or its fallback, under the production CSP, with axe',

  async run() {
    const lines = [];
    const problems = [];
    const dist = APPS.web.dist;
    const page = join(dist, 'studio', 'index.html');
    if (!existsSync(page)) {
      return { status: 'fail', lines: ['FAIL dist/client/studio/index.html is missing — build the site first'] };
    }
    const csp = productionCsp(readFileSync(join(APPS.web.packageDir, 'public', '_headers'), 'utf8'));
    if (!csp) {
      return { status: 'fail', lines: ['FAIL public/_headers carries no Content-Security-Policy'] };
    }
    const worker = existsSync(join(dist, 'studio', 'phero_lsp_wasm_bg.wasm'));
    const required = process.env.PHERO_STUDIO_REQUIRED === '1';
    if (!worker && required) {
      return {
        status: 'fail',
        lines: [
          'FAIL PHERO_STUDIO_REQUIRED=1 but dist/client/studio has no worker — run scripts/build-studio-wasm.sh site/phero-web/public/studio before the site build',
        ],
      };
    }
    lines.push(`csp  ${csp}`);
    lines.push(worker ? 'mode the worker is present: full smoke test' : 'mode no worker in the build: fallback check');

    // `PHERO_CHROMIUM` points at another Chromium build when the pinned one is
    // not installed (a container with its own browser); CI installs the pin.
    const executable = process.env.PHERO_CHROMIUM || chromium.executablePath();
    if (!existsSync(executable)) {
      return {
        status: 'fail',
        lines: [`FAIL the pinned Playwright chromium is not installed (${executable}) — ${INSTALL}`],
      };
    }

    let browser;
    let server;
    try {
      browser = await chromium.launch({ executablePath: executable });
      server = await startStaticServer(dist, { 'content-security-policy': csp });
      const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
      const tab = await context.newPage();
      const violations = [];
      tab.on('console', (message) => {
        if (/Content Security Policy/i.test(message.text())) violations.push(message.text());
      });
      tab.on('pageerror', (error) => violations.push(`page error: ${firstLine(error)}`));

      await tab.goto(`${server.origin}${ROUTE}`, { waitUntil: 'load' });
      await tab.waitForFunction(
        () => ['ready', 'failed'].includes(document.querySelector('[data-studio]')?.dataset.studioState ?? ''),
        null,
        { timeout: STATE_TIMEOUT_MS },
      );
      const state = await tab.locator('[data-studio]').getAttribute('data-studio-state');
      lines.push(`state ${state}`);

      if (worker) {
        if (state !== 'ready') {
          const detail = await tab.locator('[data-studio-banner-detail]').textContent();
          problems.push(`the worker is present but the Studio fell back: ${detail?.trim()}`);
        } else {
          problems.push(...(await axeProblems(tab, 'ready')));
          await smokeReady(tab, lines, problems);
          await smokeScenarios(tab, lines, problems);
        }
      } else {
        if (state !== 'failed') problems.push(`without a worker the Studio must fall back, state is ${state}`);
        if (!(await tab.locator('[data-studio-banner]').isVisible())) problems.push('fallback: the banner is not visible');
        if (!(await tab.locator('[data-studio-static]').isVisible())) problems.push('fallback: the read-only files are not visible');
        if (!(await tab.locator('[data-studio-editor]').isHidden())) problems.push('fallback: the editor host is visible');
        const highlighted = await tab.locator('[data-studio-static] code[data-phero-highlight]').count();
        lines.push(`ok   fallback shows ${highlighted} compiler-highlighted read-only file(s)`);
        if (highlighted === 0) problems.push('fallback: no file carries the precomputed highlighting');
        problems.push(...(await axeProblems(tab, 'fallback')));
      }
      for (const violation of violations) problems.push(`console: ${violation}`);
    } catch (error) {
      problems.push(`the browser run failed — ${firstLine(error)}`);
    } finally {
      await browser?.close();
      await server?.close();
    }

    if (problems.length > 0) {
      for (const problem of problems) lines.push(`FAIL ${problem}`);
      return { status: 'fail', lines };
    }
    return { status: 'pass', lines };
  },
};
