/**
 * The Phero Lang Studio language-service worker (ADR 0015, ST4).
 *
 * It hosts the real `phero-lsp` server compiled to wasm (`phero-lsp-wasm`,
 * ST3). The glue and the `.wasm` are not bundled: they are a release asset
 * that `pnpm sync-studio` installs into `public/studio/`, so the worker loads
 * them by URL at run time. Instantiating the module is what needs
 * `'wasm-unsafe-eval'` in the page's CSP.
 *
 * The protocol with the page is three messages in, three out:
 *
 *   in   { type: 'init', glue, wasm, files }   seed the server's MemoryFs
 *        { type: 'lsp', message }              one JSON-RPC message
 *   out  { type: 'ready' }
 *        { type: 'error', message }            the worker cannot serve
 *        { type: 'lsp', messages }             what the server produced
 *
 * `Studio.handle` is synchronous and returns every notification the message
 * provoked plus its response, so the worker never interleaves two messages.
 */

interface StudioServer {
  handle(message: string): string;
}

interface StudioGlue {
  default(options: { module_or_path: string }): Promise<unknown>;
  Studio: new (files: string) => StudioServer;
}

type Inbound =
  | { type: 'init'; glue: string; wasm: string; files: Record<string, string> }
  | { type: 'lsp'; message: unknown };

const scope = self as unknown as {
  onmessage: ((event: MessageEvent<Inbound>) => void) | null;
  postMessage(message: unknown): void;
};

let server: StudioServer | undefined;

scope.onmessage = (event) => {
  const data = event.data;
  if (data.type === 'init') {
    void start(data.glue, data.wasm, data.files);
    return;
  }
  if (!server) {
    scope.postMessage({ type: 'error', message: 'the language service is not running' });
    return;
  }
  try {
    const messages = JSON.parse(server.handle(JSON.stringify(data.message))) as unknown[];
    scope.postMessage({ type: 'lsp', messages });
  } catch (error) {
    server = undefined;
    scope.postMessage({ type: 'error', message: String(error) });
  }
};

async function start(glueUrl: string, wasmUrl: string, files: Record<string, string>) {
  try {
    const glue = (await import(/* @vite-ignore */ glueUrl)) as StudioGlue;
    await glue.default({ module_or_path: wasmUrl });
    server = new glue.Studio(JSON.stringify(files));
    scope.postMessage({ type: 'ready' });
  } catch (error) {
    scope.postMessage({ type: 'error', message: String(error) });
  }
}
