import { readFileSync, writeFileSync } from 'node:fs';
import { groups, validate, emptyIds } from './stream-audit.mjs';

const { rows, started, finished, inventory, channel } = JSON.parse(readFileSync(process.argv[2], 'utf8'));
validate(rows);
const ok = rows.filter(r => !r.error);
function summary(list) {
  const has = k => list.filter(r => r[k] > 0).length;
  const times = list.map(r => r.ms).sort((a, b) => a - b);
  const percentile = p => times[Math.ceil(times.length * p) - 1] ?? null;
  return { valid: list.length, withStreams: has('count'), dub: has('dub'), national: has('national'),
    claimWithoutProof: list.filter(r => r.claimOnly && !r.dub && !r.national).length,
    hd: has('hd'), uhd: has('uhd'), dubHd: has('dubHd'), dubUhd: has('dubUhd'),
    ready: inventory ? has('ready') : null, review: has('review'), duplicates: has('duplicates'),
    p50ms: percentile(0.5), p95ms: percentile(0.95), over10s: list.filter(r => r.ms > 10000).length };
}

const sources = new Map();
for (const row of ok) {
  const perTitle = new Map();
  for (const [name, data] of Object.entries(row.sources)) {
    const key = name.toLowerCase().replace(/[ ._-]/g, '');
    const merged = perTitle.get(key) ?? { name, count: 0, dub: 0 };
    merged.count += data.count;
    merged.dub += data.dub;
    perTitle.set(key, merged);
  }
  for (const [key, data] of perTitle) {
    const entry = sources.get(key) ?? { name: data.name, titles: 0, streams: 0, dub: 0, exclusive: 0 };
    entry.titles++;
    entry.streams += data.count;
    entry.dub += data.dub;
    if (data.count === row.count) entry.exclusive++;
    sources.set(key, entry);
  }
}
const sum = key => ok.reduce((total, r) => total + r[key], 0);
const result = {
  started, finished, inventory, channel: channel ?? null, total: summary(ok),
  groups: Object.fromEntries(Object.keys(groups).map(g => [g, summary(ok.filter(r => r.group === g))])),
  streams: Object.fromEntries(['count', 'dub', 'national', 'claimOnly', 'hd', 'uhd', 'duplicates', 'review', 'notices']
    .map(k => [k, sum(k)])),
  sources: [...sources.values()].sort((a,b) => b.titles - a.titles),
  errors: rows.filter(r => r.error).map(r => [r.title, r.error]),
  empty: ok.filter(r => !r.count).map(r => r.title),
  review: ok.filter(r => r.review).map(r => r.title),
};
const retryPath = process.argv[4];
const retries = new Map();
if (retryPath) {
  const retry = JSON.parse(readFileSync(retryPath, 'utf8'));
  const expected = emptyIds({ rows });
  for (const row of retry.rows) retries.set(row.id, row);
  if (retry.started < finished || retry.rows.length !== expected.length || !expected.every(id => retries.has(id)))
    throw new Error('Reconsulta incompatível com a primeira rodada');
  result.retry = { total: expected.length, recovered: retry.rows.filter(r => r.count > 0).length,
    empty: retry.rows.filter(r => r.count === 0).length, errors: retry.rows.filter(r => r.error).length };
}
console.log(JSON.stringify(result, null, 2));

if (process.argv[3] === '--markdown') {
  const names = { recent: 'Filmes recentes', classic: 'Clássicos', series: 'Séries', anime: 'Animes', br: 'Brasil' };
  const local = iso => new Date(iso).toLocaleString('pt-BR', { timeZone: 'America/Sao_Paulo' });
  const lines = ['# Adom | Auditoria de 100 obras', '',
    local(started) + ' até ' + local(finished) + ' (Brasília). Primeira resposta P2P, com cache local preservado.',
    '', '## Cobertura por obra', '',
    '| Grupo | Respostas válidas | Com resultados | DUB/DUAL | NAC | Indício sem selo | 1080p | 4K | Prontos na conta | Mediana (ms) | P95 (ms) |',
    '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|'];
  const tableRow = cells => lines.push('| ' + cells.map(x => String(x ?? '—').replaceAll('|', '\\|')).join(' | ') + ' |');
  for (const [group, r] of Object.entries({ ...result.groups, total: result.total })) {
    tableRow([names[group] ?? 'Total', r.valid, r.withStreams, r.dub, r.national, r.claimWithoutProof,
      r.hd, r.uhd, r.ready, r.p50ms, r.p95ms]);
  }
  lines.push('', 'DUB e DUAL são selos do addon. NAC indica produção nacional. Não houve reprodução nem análise das faixas.',
    'O inventário mostra só itens prontos na conta AllDebrid no início da rodada. O traço indica dado indisponível.',
    'As colunas de resolução podem se sobrepor. Séries e animes usam o primeiro episódio da primeira temporada.',
    '', '## Fontes exibidas', '', 'Exclusiva significa que a fonte foi a única exibida naquela obra após as cotas e os filtros.',
    '', '| Fonte | Obras | Resultados | DUB/DUAL | Obras exclusivas |', '|---|---:|---:|---:|---:|');
  for (const r of result.sources) tableRow([r.name, r.titles, r.streams, r.dub, r.exclusive]);
  lines.push('', '## Resultados por título', '',
    'Contagens por hash único. Revisar indica possível divergência de ano ou episódio, sujeita a conferência.',
    'Indícios incluem menções a Dual Audio, PT-BR ou dublagem sem selo de confirmação.',
    '', '| Obra | Ano | ms | Resultados | DUB/DUAL | NAC | Indícios | 1080p | 4K | Prontos | Duplicatas | Revisar |',
    '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|');
  for (const r of rows.sort((a,b) => a.title.localeCompare(b.title, 'pt-BR'))) {
    tableRow([r.title, r.year, r.error ?? r.ms, r.count, r.dub, r.national, r.claimOnly, r.hd, r.uhd,
      r.ready, r.duplicates, r.review]);
  }
  lines.push('', '## Chupim durante a amostra', '', channel
    ? `Contadores globais do worker no intervalo. Downloads aceitos ${channel.downloadsAccepted}, ` +
      `trabalhos adiados ${channel.deferred}, reenviados ${channel.retried}, recusados ${channel.rejected}. ` +
      `Reserva no início e no fim de ${channel.pendingBefore} para ${channel.pendingAfter}. ` +
      'Inclui outras buscas e lotes anteriores.'
    : 'Contadores indisponíveis.');
  if (result.retry) {
    lines.push('', '## Segunda consulta das obras sem resultados', '',
      result.retry.recovered + ' de ' + result.retry.total + ' retornaram resultados na segunda consulta. ' +
      'As contagens acima continuam restritas à primeira resposta.', '',
      '| Obra | Resultados na segunda consulta | ms |', '|---|---:|---:|');
    for (const row of retries.values()) tableRow([row.title, row.error ?? row.count, row.ms]);
  }
  writeFileSync(process.argv[2] + '.md', lines.join('\n') + '\n');
}
