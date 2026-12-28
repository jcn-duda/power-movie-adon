import { requireCore } from '../../../src/utils/rust-core.js';
import * as metrics from '../../../src/utils/metrics.js';
import type {
  AutofetchCapture,
  AutofetchCore,
  AutofetchInputNapi,
  AutofetchPick,
  AutofetchRawStream,
  AutofetchStreamIn,
  EnqueueGatesIn,
} from '../../../src/utils/rust-autofetch.js';

/** Portões abertos: a seleção não avalia lock, slot, obra ou budget. */
function openGates(): EnqueueGatesIn {
  return {
    isPaused: false,
    isDead: false,
    isCached: false,
    markerActive: false,
    lockAcquired: true,
    slotAcquired: true,
    obraCapGranted: true,
    accountBlocked: false,
    budgetGranted: true,
  };
}

function toStreamIn(s: AutofetchRawStream): AutofetchStreamIn {
  const out: AutofetchStreamIn = {
    infoHash: s.infoHash || null,
    title: s.title || null,
    name: s.name || null,
    quality: s._quality || null,
    seeders: s._seeders ?? null,
    sizeBytes: s._size ?? null,
    packBytes: s._packBytes ?? null,
    isBr: Boolean(s._br),
    isDubbed: Boolean(s._dubbed),
    isDubClaim: Boolean(s._dubClaim),
    isBankDub: Boolean(s._bankDub),
    isLied: Boolean(s._lied),
    isCached: false,
    fromFallback: Boolean(s._fromFallback),
    fallbackFetchable: Boolean(s._fallbackFetchable),
    viable: !Boolean(s._seedFloorWaived),
  };
  for (const k of Object.keys(out) as (keyof AutofetchStreamIn)[]) {
    if (out[k] === null) delete out[k];
  }
  return out;
}

function buildInput(c: AutofetchCapture): AutofetchInputNapi {
  return {
    streams: c.streams.map(toStreamIn),
    options: {
      ...(c.season == null ? {} : { season: c.season }),
      minSeeders: Number(c.live.autoFetchMinSeeders) || 0,
      ptFirst: Boolean(c.live.autoFetchSeedsPtFirst),
      autoFetchMax: Number(c.live.autoFetchMax) || 0,
      queueDepth: Number(c.queueDepth) || 0,
      topSeedsMax: Number(c.live.autoFetchTopSeedsMax) || 0,
      rareMax: Number(c.live.autoFetchRareMax) || 0,
      rareThreshold: Number(c.live.autoFetchRareThreshold) || 0,
      rareMaxSeeders: Number(c.live.autoFetchRareMaxSeeders) || 0,
      autoFetchBr: Boolean(c.autoFetchBr),
      adapterCacheCheck: Boolean(c.adapter?.cacheCheck),
      adapterAutofetchSource: Boolean(c.adapter?.autofetchSource),
      anyDubbed: Boolean(c.live.autoFetchAnyDubbed),
      topSeeds: Boolean(c.live.autoFetchTopSeeds),
      seedsBlocked: Boolean(c.seedsBlocked),
    },
    seedsPolicy: {
      dubbedOnly: Boolean(c.policy.dubbedOnly),
      cachedOnly: Boolean(c.policy.cachedOnly),
      maxSizeGb: Number(c.policy.maxSizeGb) || 0,
      seedsMaxGb: Number(c.policy.seedsMaxGb) || 0,
      seedsMaxQuality: String(c.policy.seedsMaxQuality || ''),
    },
    gates: openGates(),
    obraEntries: [],
    pendingReservations: [],
  };
}

/** Ponte preservada para os testes do oráculo de decisão. */
export function decideAutofetch<S extends AutofetchRawStream>(
  capture: AutofetchCapture & { streams: S[] },
): AutofetchPick<S> {
  const byHash = new Map<string, S>();
  for (const stream of capture.streams) {
    const hash = String(stream.infoHash || '').toLowerCase();
    if (hash && !byHash.has(hash)) byHash.set(hash, stream);
  }
  metrics.count('rust.autofetch.calls');
  const core = requireCore() as unknown as AutofetchCore;
  const decision = core.evaluateAutofetchCandidates(buildInput(capture));
  const find = (hash: string): S => {
    const stream = byHash.get(String(hash || '').toLowerCase());
    if (!stream) throw new Error(`hash fora da lista viva: ${hash}`);
    return stream;
  };
  const slot = (n: number | null | undefined) => (n == null ? {} : { slotLimit: n });
  return {
    immediate: (decision.immediates || []).map((candidate) => ({
      stream: find(candidate.infoHash), pool: candidate.pool, rare: Boolean(candidate.rare), ...slot(candidate.slotLimit),
    })),
    queue: (decision.queue || []).map((candidate) => ({
      stream: find(candidate.infoHash), pool: candidate.pool, rare: Boolean(candidate.rare), ...slot(candidate.slotLimit),
    })),
  };
}
