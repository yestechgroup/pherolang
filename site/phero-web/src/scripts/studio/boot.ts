/**
 * The /studio page's only `<script>`: it reads the inert files payload and
 * loads the Studio lazily — the worker, Monaco and the adapter are dynamic
 * chunks, so the page's initial JavaScript is this module alone. Without
 * WebAssembly or module workers, or if anything fails to load, the page keeps
 * its server-rendered read-only files and shows the fallback banner.
 */
import { fallBack, type StudioPayload } from './fallback';

const root = document.querySelector<HTMLElement>('[data-studio]');
const payloadElement = document.getElementById('studio-files');

if (root && payloadElement) {
  const payload = JSON.parse(payloadElement.textContent ?? '{}') as StudioPayload;
  if (typeof WebAssembly !== 'object' || typeof Worker !== 'function') {
    fallBack('This browser has no WebAssembly or Web Worker support.');
  } else {
    root.dataset.studioState = 'loading';
    import('./studio')
      .then(({ mountStudio }) => mountStudio(root, payload))
      .catch((error: unknown) => fallBack(String(error instanceof Error ? error.message : error)));
  }
}
