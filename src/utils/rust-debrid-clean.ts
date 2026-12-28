/**
 * Decisão "este hash pode sair da conta?", em Rust (`debridMayDelete`). O Node
 * executa o apagamento; inventário ausente, hold e knownBefore entram como
 * fatos e fecham o fail-safe na regra do núcleo. O TS da regra saiu do branch
 * (oráculo no `esm`).
 */
type CleanCore = {
  debridMayDelete(inventoryLoaded: boolean, knownBefore: boolean, protectedHash: boolean): boolean;
};

export type { CleanCore };
