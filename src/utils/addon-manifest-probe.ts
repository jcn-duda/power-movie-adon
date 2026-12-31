// Confere o manifest de um addon ANTES de entrar num pacote: traz o nome que a
// pessoa vai ler no app e diz se é adulto. A URL vem do operador, mas o fetch
// sai do servidor: cada salto passa pela guarda SSRF.
import { isSafeDownloadUrl } from './net-safety.js';

const TIMEOUT_MS = 8_000;
const MAX_BYTES = 1_000_000;
const MAX_HOPS = 3;

export type ManifestProbe =
  | { ok: true; name: string; adult: boolean }
  | { ok: false; reason: 'unreachable' | 'invalid' };

interface ProbeDeps {
  fetchImpl?: typeof fetch;
  isSafe?: (url: string) => boolean;
}

/** Lê o corpo com teto: `content-length` pode faltar ou mentir. */
async function readCapped(res: Response): Promise<string | null> {
  const reader = res.body?.getReader();
  if (!reader) return '';
  const chunks: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > MAX_BYTES) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
  return Buffer.concat(chunks).toString('utf8');
}

export async function probeManifest(url: string, deps: ProbeDeps = {}): Promise<ManifestProbe> {
  const fetchImpl = deps.fetchImpl ?? fetch;
  const isSafe = deps.isSafe ?? ((target: string) => isSafeDownloadUrl(target));
  const signal = AbortSignal.timeout(TIMEOUT_MS);
  let target = url;
  try {
    for (let hop = 0; hop <= MAX_HOPS; hop++) {
      if (!isSafe(target)) return { ok: false, reason: 'unreachable' };
      const res = await fetchImpl(target, { redirect: 'manual', signal, headers: { accept: 'application/json' } });
      if (res.status >= 300 && res.status < 400) {
        const next = res.headers.get('location');
        await res.body?.cancel();
        if (!next) return { ok: false, reason: 'unreachable' };
        target = new URL(next, target).toString();
        continue;
      }
      if (!res.ok) {
        await res.body?.cancel();
        return { ok: false, reason: 'unreachable' };
      }
      const body = await readCapped(res);
      if (body === null) return { ok: false, reason: 'invalid' };
      let manifest: any;
      try {
        manifest = JSON.parse(body);
      } catch {
        // Página de desafio em HTML não prova que o addon é inválido: do
        // aparelho da pessoa ele pode responder.
        return { ok: false, reason: body.trimStart().startsWith('<') ? 'unreachable' : 'invalid' };
      }
      if (!manifest || typeof manifest.id !== 'string' || typeof manifest.name !== 'string') {
        return { ok: false, reason: 'invalid' };
      }
      return { ok: true, name: manifest.name, adult: manifest.behaviorHints?.adult === true };
    }
    return { ok: false, reason: 'unreachable' };
  } catch {
    return { ok: false, reason: 'unreachable' };
  }
}
