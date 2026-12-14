import { setTimeout as sleep } from 'node:timers/promises';

export const groups = { recent: 30, classic: 20, series: 20, anime: 15, br: 15 };
export function validate(titles) {
  if (titles.length !== 100 || new Set(titles.map(t => t.id.split(':')[0])).size !== 100
    || new Set(titles.map(t => t.title.trim().toLowerCase())).size !== 100)
    throw new Error('Esperados 100 IMDb distintos');
  for (const [group, n] of Object.entries(groups)) {
    const list = titles.filter(t => t.group === group);
    const series = ['series', 'anime'].includes(group);
    if (list.length !== n || list.some(t => !t.title || !Number.isInteger(t.year)
      || (group === 'recent' && (t.year < 2023 || t.year > 2026))
      || (group === 'classic' && t.year >= 2010)
      || t.type !== (series ? 'series' : 'movie')
      || !(series ? /^tt\d{7,10}:1:1$/ : /^tt\d{7,10}$/).test(t.id)))
      throw new Error('Amostra inválida em ' + group);
  }
}

// Uma única leitura da conta. Ausência no inventário não é veredito negativo de cache.
async function inventory() {
  const env = process.env;
  if (env.DEBRID_SERVICE?.trim().toLowerCase() !== 'alldebrid' || !env.DEBRID_API_KEY?.trim()
    || ((env.DEBRID_ALLOW_ENV_KEY || 'true') !== 'true' && env.DEBRID_OPERATOR_ENV_ACCOUNT !== 'true'))
    return null;
  try {
    const r = await fetch('https://api.alldebrid.com/v4.1/magnet/status?agent=stremio-adom', {
      headers: { Authorization: 'Bearer ' + env.DEBRID_API_KEY.trim() },
      redirect: 'error', signal: AbortSignal.timeout(12000),
    });
    if (!r.ok) return null;
    const list = (await r.json()).data?.magnets;
    if (!Array.isArray(list)) return null;
    return new Set(list.filter(m => m.status === 'Ready').map(m => m.hash.toLowerCase()));
  } catch { return null; }
}

export function analyze(item, streams, ready) {
  const seen = new Set();
  const row = { count: 0, dub: 0, national: 0, claimOnly: 0, hd: 0, uhd: 0,
    dubHd: 0, dubUhd: 0, duplicates: 0, review: 0, notices: 0,
    ready: ready ? 0 : null, sources: Object.create(null) };
  for (const s of streams) {
    if (!s.infoHash) {
      if (s.url?.includes('/resolve')) throw new Error('debrid');
      row.notices++;
      continue;
    }
    const hash = s.infoHash.toLowerCase();
    if (!/^[a-f0-9]{40}$/.test(hash)) throw new Error('hash');
    if (seen.has(hash)) { row.duplicates++; continue; }
    seen.add(hash);
    const lines = String(s.title || '').split('\n');
    const title = lines[0];
    const details = String(s.name || '').split('\n').at(-1).replace(/^📦 · /, '').split(' · ')[0];
    const dub = /\b(DUB|DUAL)\b/.test(details);
    const national = /\bNAC\b/.test(details);
    const hd = /\b1080p\b/i.test(details);
    const uhd = /\b(4K|2160p)\b/i.test(details);
    const tracker = lines.at(-1).match(/⚙️?\s*(.+)$/u)?.[1]?.trim();
    const source = tracker && /^[\p{L}\d ._()+-]{1,60}$/u.test(tracker) ? tracker : 'indefinida';
    const stats = row.sources[source] ??= { count: 0, dub: 0 };
    stats.count++;
    stats.dub += +dub;
    row.count++;
    row.dub += +dub;
    row.national += +national;
    row.hd += +hd;
    row.uhd += +uhd;
    row.dubHd += +(hd && dub);
    row.dubUhd += +(uhd && dub);
    if (ready?.has(hash)) row.ready++;
    if (!dub && !national && /\b(dublad[ao]s?|dual audio|pt[ .-]?br)\b/i.test(title)) row.claimOnly++;
    // Triagem conservadora. Nunca declarar falso positivo só por ano, nem reprovar packs.
    const years = [...title.matchAll(/\b(?:19|20)\d{2}\b/g)].map(m => Number(m[0]));
    const ep = title.match(/\bS(\d{1,2})E(\d{1,3})\b/i);
    if (item.type === 'movie' ? years.length === 1 && Math.abs(years[0] - item.year) > 1
      : ep && (+ep[1] !== 1 || +ep[2] !== 1) && !/pack|complete|temporada|E\d+[-E]/i.test(title))
      row.review++;
  }
  return row;
}

const config = Buffer.from(JSON.stringify({ ds: '', dk: '', dc: false, ab: false, st: true, ns: 'full' })).toString('base64url');
export async function measure(item, ready) {
  const start = performance.now();
  try {
    const r = await fetch('http://127.0.0.1:7000/' + config + '/stream/' + item.type + '/' + item.id + '.json',
      { redirect: 'error', signal: AbortSignal.timeout(15000) });
    if (!r.ok) return { ...item, error: 'HTTP ' + r.status };
    const { streams } = await r.json();
    const ms = Math.round(performance.now() - start);
    if (!Array.isArray(streams)) return { ...item, error: 'schema' };
    return { ...item, ms, ...analyze(item, streams, ready) };
  } catch (e) {
    if (e.message === 'debrid') throw new Error('Listagem inesperada com debrid, auditoria interrompida');
    return { ...item, error: e.name === 'TimeoutError' ? 'timeout' : 'invalid' };
  }
}

export function emptyIds(previous) {
  validate(previous.rows);
  return previous.rows.filter(row => !row.error && row.count === 0).map(row => row.id);
}

// Somente contadores do processo. Nunca devolver a resposta administrativa crua.
async function channelSnapshot() {
  const env = process.env;
  const token = env.STREAM_STORE_ADMIN_TOKEN || env.DEBRID_INTERNAL_TOKEN || env.JACKETT_TEST_TOKEN;
  if (!token) return null;
  try {
    const r = await fetch('http://127.0.0.1:8711/autofetch', {
      headers: { 'X-Indexer-Test-Token': token }, redirect: 'error', signal: AbortSignal.timeout(2000),
    });
    if (!r.ok) return null;
    const { status } = await r.json();
    return status?.phase === 'active' ? status.channel : null;
  } catch { return null; }
}

export function channelDelta(before, after) {
  const delta = {};
  for (const key of ['deferred', 'retried', 'rejected', 'downloadsAccepted']) {
    if (![before?.[key], after?.[key]].every(n => Number.isSafeInteger(n) && n >= 0)
      || after[key] < before[key]) return null;
    delta[key] = after[key] - before[key];
  }
  if (![before.pending, after.pending].every(n => Number.isSafeInteger(n) && n >= 0)) return null;
  return { ...delta, pendingBefore: before.pending, pendingAfter: after.pending };
}

export async function audit(titles, retry = null) {
  validate(titles);
  const started = new Date().toISOString();
  const ready = await inventory();
  const before = await channelSnapshot();
  const rows = [];
  // Intercalar os grupos para não concentrar lentidão de uma fonte em uma categoria.
  const buckets = Object.keys(groups).map(g => titles.filter(t => t.group === g));
  const queue = Array.from({ length: 30 }, (_, i) => buckets.map(b => b[i])).flat()
    .filter(item => item && (!retry || retry.includes(item.id)));
  const total = queue.length;
  async function worker() {
    while (queue.length) {
      const row = await measure(queue.shift(), ready);
      rows.push(row);
      if (rows.length % 10 === 0 || rows.length === total) console.error(rows.length + '/' + total);
      await sleep(500);
    }
  }
  await Promise.all([worker(), worker()]);
  const channel = channelDelta(before, await channelSnapshot());
  return { channel, started, finished: new Date().toISOString(), inventory: ready !== null, rows };
}
