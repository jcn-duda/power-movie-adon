import { requireCore } from '../../../src/utils/rust-core.js';
import { nativeKv, type NativeKvNapi } from '../../../src/utils/native-kv.js';
import { assertSafeTestDb } from '../db-guard.js';

assertSafeTestDb('pipeline-oracle/autofetch-state-native');

type TestCore = {
  autofetchV3ObraCommit(kv: NativeKvNapi, key: string, entryJson: string, ttl: number, now: number): boolean;
  autofetchV3SuppressedRetry(kv: NativeKvNapi, adapter: string, account: string, hash: string, ttl: number, now: number): 'missing' | 'scheduled' | 'given-up';
  autofetchV3LotKey(searchKey: string): string;
  autofetchV3LotRead(kv: NativeKvNapi, searchKey: string, now: number): string | null;
  autofetchV3LotWrite(kv: NativeKvNapi, searchKey: string, json: string, ttl: number, now: number): void;
  autofetchV3LotForget(kv: NativeKvNapi, searchKey: string): boolean;
  autofetchV3BrReadyKey(digest: string): string;
  autofetchV3BrReadyRead(kv: NativeKvNapi, digest: string, now: number): string | null;
  autofetchV3BrReadyWrite(kv: NativeKvNapi, digest: string, ttl: number, now: number): void;
  autofetchV3BrReadyForget(kv: NativeKvNapi, digest: string): boolean;
};

function ports() {
  const core = requireCore() as unknown as Partial<TestCore>;
  const kv = nativeKv();
  return { core, kv };
}

function parse<T>(raw: string | null | undefined): T | null {
  if (!raw) return null;
  try { return JSON.parse(raw) as T; } catch { return null; }
}

export function commitObraNative(key: string, entry: unknown, ttl: number, now = Date.now()): boolean {
  const { core, kv } = ports();
  return core.autofetchV3ObraCommit?.(kv, key, JSON.stringify(entry), ttl, now) ?? false;
}

export function retrySuppressedNative(adapter: string, account: string, hash: string, ttl: number, now = Date.now()): 'missing' | 'scheduled' | 'given-up' | undefined {
  const { core, kv } = ports();
  return core.autofetchV3SuppressedRetry?.(kv, adapter, account, hash, ttl, now);
}

export function lotNativeKey(searchKey: string): string | undefined {
  try { return ports().core.autofetchV3LotKey?.(searchKey); } catch { return undefined; }
}

export function readLotNative(searchKey: string, now = Date.now()): unknown | null {
  try { const { core, kv } = ports(); return parse(core.autofetchV3LotRead?.(kv, searchKey, now)); } catch { return null; }
}

export function writeLotNative(searchKey: string, snapshot: unknown, ttl: number, now = Date.now()): boolean {
  try {
    const { core, kv } = ports();
    if (!core.autofetchV3LotWrite) return false;
    core.autofetchV3LotWrite(kv, searchKey, JSON.stringify(snapshot), ttl, now);
    return true;
  } catch { return false; }
}

export function forgetLotNative(searchKey: string): boolean | undefined {
  try { const { core, kv } = ports(); return core.autofetchV3LotForget?.(kv, searchKey); } catch { return undefined; }
}

export function brReadyNativeKey(digest: string): string | undefined {
  try { return ports().core.autofetchV3BrReadyKey?.(digest); } catch { return undefined; }
}

export function readBrReadyNative(digest: string, now = Date.now()): { at?: number } | null {
  try { const { core, kv } = ports(); return parse(core.autofetchV3BrReadyRead?.(kv, digest, now)); } catch { return null; }
}

export function noteBrReadyNative(digest: string, ttl: number, now = Date.now()): boolean {
  try {
    const { core, kv } = ports();
    if (!core.autofetchV3BrReadyWrite) return false;
    core.autofetchV3BrReadyWrite(kv, digest, Math.max(1, Math.trunc(ttl) || 0), now);
    return true;
  } catch { return false; }
}

export function forgetBrReadyNative(digest: string): boolean | undefined {
  try { const { core, kv } = ports(); return core.autofetchV3BrReadyForget?.(kv, digest); } catch { return undefined; }
}
