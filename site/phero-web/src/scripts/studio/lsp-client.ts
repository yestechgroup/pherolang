/**
 * A minimal JSON-RPC client over the Studio worker.
 *
 * Requests resolve with their result (or reject with the server's error);
 * notifications from the server — `textDocument/publishDiagnostics` is the
 * only one it sends — go to `onNotification`. The server never sends a
 * request of its own, so there is no client-side request handling.
 */

export interface RpcMessage {
  jsonrpc: '2.0';
  id?: number;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code: number; message: string };
}

export class LspClient {
  private nextId = 0;
  private readonly pending = new Map<
    number,
    { resolve: (value: unknown) => void; reject: (error: Error) => void }
  >();
  private failure: Error | undefined;

  constructor(
    private readonly worker: Worker,
    private readonly onNotification: (method: string, params: unknown) => void,
    private readonly onFailure: (message: string) => void,
  ) {
    worker.addEventListener('message', (event: MessageEvent) => {
      const data = event.data as { type: string; messages?: RpcMessage[]; message?: string };
      if (data.type === 'lsp') {
        for (const message of data.messages ?? []) this.dispatch(message);
      } else if (data.type === 'error') {
        this.fail(data.message ?? 'the language service stopped');
      }
    });
    worker.addEventListener('error', (event) => this.fail(event.message || 'worker error'));
  }

  request<T>(method: string, params: unknown): Promise<T> {
    if (this.failure) return Promise.reject(this.failure);
    const id = ++this.nextId;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
      this.worker.postMessage({ type: 'lsp', message: { jsonrpc: '2.0', id, method, params } });
    });
  }

  notify(method: string, params: unknown): void {
    if (this.failure) return;
    this.worker.postMessage({ type: 'lsp', message: { jsonrpc: '2.0', method, params } });
  }

  private dispatch(message: RpcMessage) {
    if (message.id !== undefined && !message.method) {
      const pending = this.pending.get(message.id);
      if (!pending) return;
      this.pending.delete(message.id);
      if (message.error) pending.reject(new Error(message.error.message));
      else pending.resolve(message.result ?? null);
    } else if (message.method) {
      this.onNotification(message.method, message.params);
    }
  }

  private fail(message: string) {
    if (this.failure) return;
    this.failure = new Error(message);
    for (const pending of this.pending.values()) pending.reject(this.failure);
    this.pending.clear();
    this.onFailure(message);
  }
}

/**
 * Starts the worker and resolves once the server is seeded, or rejects with
 * the reason it cannot start (a missing release asset, no WebAssembly, a
 * CSP refusal).
 */
export function startWorker(
  base: string,
  files: Record<string, string>,
  timeoutMs = 20_000,
): Promise<Worker> {
  const worker = new Worker(new URL('./lsp.worker.ts', import.meta.url), {
    type: 'module',
    name: 'phero-lsp',
  });
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      worker.terminate();
      reject(new Error('the language service did not start in time'));
    }, timeoutMs);
    const settle = (event: MessageEvent) => {
      const data = event.data as { type: string; message?: string };
      if (data.type !== 'ready' && data.type !== 'error') return;
      clearTimeout(timer);
      worker.removeEventListener('message', settle);
      if (data.type === 'ready') resolve(worker);
      else {
        worker.terminate();
        reject(new Error(data.message ?? 'the language service failed to start'));
      }
    };
    worker.addEventListener('message', settle);
    worker.addEventListener('error', (event) => {
      clearTimeout(timer);
      worker.terminate();
      reject(new Error(event.message || 'the language service worker failed to load'));
    });
    worker.postMessage({
      type: 'init',
      glue: new URL(`${base}/phero_lsp_wasm.js`, location.href).href,
      wasm: new URL(`${base}/phero_lsp_wasm_bg.wasm`, location.href).href,
      files,
    });
  });
}
