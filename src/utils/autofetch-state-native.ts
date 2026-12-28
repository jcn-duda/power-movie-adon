/**
 * Ponte temporária dos estados v3 ainda consumidos pelo runner Node.
 * NativeKv é o caminho primário; os fallbacks no cache mantêm compatibilidade
 * com testes/instalações cujo `.node` ainda não exporta estas APIs.
 */
import { requireCore } from './rust-core.js';
import { nativeKv, type NativeKvNapi } from './native-kv.js';

type Core = ReturnType<typeof requireCore> & Partial<BrReadyCore>;
type Suppressed = { id: string; at: number; fails: number; nextAt: number };
/**
 * Portas da evidência de BR-ready (`autofetch:v3:er:<digest>`) no napi. O
 * contrato canônico mora no `rust-autofetch.ts`; fica declarado aqui porque é
 * a ponte quem o consome e o arquivo de tipos tem outro dono.
 */
type BrReadyCore = {
  autofetchV3BrReadyRead(kv: NativeKvNapi, digest: string, nowMs: number): string | null;
};
function core(): Core | null {
  try { return requireCore(); } catch { return null; }
}

function kv() {
  try { return nativeKv(); } catch { return null; }
}

function parse<T>(raw: string | null | undefined): T | null {
  if (!raw) return null;
  try { return JSON.parse(raw) as T; } catch { return null; }
}

export function readObraNative(key: string, now = Date.now()): unknown[] | null | undefined {
  const c = core(); const handle = kv();
  if (!c?.autofetchV3ObraRead || !handle) return undefined;
  try {
    const raw = c.autofetchV3ObraRead(handle, key, now);
    if (raw == null) return null;
    const value = parse<unknown>(raw);
    return value == null ? null : Array.isArray(value) ? value : [];
  }
  catch { return undefined; }
}

export function listObraKeysNative(now = Date.now()): string[] | undefined {
  try { return kv()?.keys('autofetch:v3:o:', now); } catch { return undefined; }
}

export function readSuppressedNative(adapter: string, account: string, hash: string, now = Date.now()): Suppressed | null | undefined {
  const c = core(); const handle = kv();
  if (!c?.autofetchV3SuppressedRead || !handle) return undefined;
  try { return parse<Suppressed>(c.autofetchV3SuppressedRead(handle, adapter, account, hash, now)); }
  catch { return undefined; }
}

export function noteSuppressedNative(adapter: string, account: string, hash: string, id: string, ttl: number, now = Date.now()): boolean | undefined {
  const c = core(); const handle = kv();
  if (!c?.autofetchV3SuppressedNote || !handle) return undefined;
  try { return c.autofetchV3SuppressedNote(handle, adapter, account, hash, id, ttl, now); }
  catch { return undefined; }
}

export function forgetSuppressedNative(adapter: string, account: string, hash: string): boolean | undefined {
  const c = core(); const handle = kv();
  if (!c?.autofetchV3SuppressedForget || !handle) return undefined;
  try { return c.autofetchV3SuppressedForget(handle, adapter, account, hash); }
  catch { return undefined; }
}

export function listSuppressedKeysNative(now = Date.now()): string[] | undefined {
  try { return kv()?.keys('autofetch:v3:sup:', now); } catch { return undefined; }
}

export function remainingNative(key: string, now = Date.now()): number | null | undefined {
  try { const handle = kv(); return handle ? handle.remainingSeconds(key, now) : undefined; } catch { return undefined; }
}

/**
 * BR-ready (`autofetch:v3:er:<digest>`): prova, por OBRA, que um BR ficou ready
 * — é o que permite um fallback que fica pronto DEPOIS reavaliar a evicção.
 * O prefixo é RUST_OWNED: fora daqui só a varredura nativa (`kvKeys`) o alcança.
 */
/** Registro `{ at }` vivo; `null` = ausente/vencido, `undefined` = ponte fora. */
export function readBrReadyNative(digest: string, now = Date.now()): { at?: number } | null | undefined {
  const c = core(); const handle = kv();
  if (!c?.autofetchV3BrReadyRead || !handle) return undefined;
  try { return parse<{ at?: number }>(c.autofetchV3BrReadyRead(handle, digest, now)); }
  catch { return undefined; }
}

/** Grava a evidência no KV nativo; `false` = sem núcleo/handle (nada foi feito). */
