// Estado POR SITE que o card do painel lê (Fase 8 multi-site).
//
// O motor que raspa é o sidecar Rust (`adom-crawl`): escolha de site, cursor,
// cerca de passo e recuperação moram lá. Aqui sobra o que a fachada do Node
// ainda guarda por site — pausa manual e automática, teto horário, custo,
// ciclo e a janela de ociosidade — e que o `crawler.status()` monta no card.
import { CrawlPausePolicy, type AutoPauseReason } from './crawl-pauses.js';
import { freshCycle, type CycleCounters } from './crawl-cycle.js';

/** Pausa automática de um site (o motivo viaja para o painel). */
export interface SiteAutoPause {
  reason: AutoPauseReason;
  at: number;
  detail: string;
}

export interface SiteRuntime {
  id: string;
  /** Rótulo do adaptador (o card do painel usa). `''` antes de resolver. */
  label: string;
  /** `false` enquanto o adaptador do site não resolveu. */
  ready: boolean;
  /** Pausa MANUAL do site: não persiste (restart volta ao `.env`). */
  paused: boolean;
  /** Pausa automática (streak de erro / canário de layout): só `resumeSite`. */
  autoPause: SiteAutoPause | null;
  /** Rodada de descoberta+páginas aberta; `null` = nenhuma. */
  openRunId: number | null;
  /** Próxima descoberta agendada (epoch ms); 0 = devida. */
  nextDiscoverAt: number;
  /** Última vez que o site serviu uma requisição. */
  lastActiveAt: number;
  /** Política de pausa automática (streak/canário) DO SITE. */
  policy: CrawlPausePolicy;
  /** Contadores da rodada corrente. */
  cycle: CycleCounters;
  /**
   * Janela de OCIOSIDADE medida: quantos ticks o site estava DEVENDO trabalho
   * (`attempts`) e quantos o freio de tráfego segurou (`trafficBlocks`).
   * Sem isso o ETA do painel divide a pendência por um teto horário que só é
   * verdade com o app 100% ocioso — e foi exatamente o que prometeu "12 h" numa
   * VPS que passou a noite esperando a janela de 10 min.
   */
  attempts: number;
  trafficBlocks: number;
}

export function createSiteRuntime(id: string): SiteRuntime {
  return {
    id,
    label: '',
    ready: false,
    paused: false,
    autoPause: null,
    openRunId: null,
    nextDiscoverAt: 0,
    lastActiveAt: 0,
    policy: new CrawlPausePolicy(),
    cycle: freshCycle(),
    attempts: 0,
    trafficBlocks: 0,
  };
}

/**
 * Fração de ociosidade OBSERVADA do site, ou `null` sem amostra. Duas janelas
 * mínimas de tentativas: com uma só, "0 bloqueios" seria otimismo, não
 * medição — e o ETA do painel precisa poder dizer "indisponível".
 */
export function idleFractionOf(rt: SiteRuntime): number | null {
  if (rt.attempts < 2) return null;
  const free = Math.max(0, rt.attempts - rt.trafficBlocks) / rt.attempts;
  // Piso de 5%: fração zero transformaria a demanda em ETA infinito, que
  // também é mentira — o relatório honesto nesse caso é o piso + a fração.
  return Math.max(0.05, Math.min(1, Math.round(free * 1000) / 1000));
}

/** Mapa de runtimes por id de site. */
export type SiteRuntimeMap = Map<string, SiteRuntime>;

/** Runtime do site, criado na primeira vez. */
export function ensureRuntime(runtimes: SiteRuntimeMap, id: string): SiteRuntime {
  const existing = runtimes.get(id);
  if (existing) return existing;
  const created = createSiteRuntime(id);
  runtimes.set(id, created);
  return created;
}

/** Pausa o site: zera a automática junto (consentimento do operador, como o global). */
export function pauseSite(rt: SiteRuntime, value: boolean): void {
  rt.paused = Boolean(value);
  if (!rt.paused) rt.autoPause = null;
}
