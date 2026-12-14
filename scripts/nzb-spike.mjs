/**
 * Fase 0 — Spike de medição NZBGeek (Newznab) + Usenet (TorBox / Premiumize).
 * Não comite chaves; lê NZBGEEK_API_KEY / TORBOX_API_KEY / PREMIUMIZE_API_KEY do ambiente
 * (ou de E:\POWER-MOVIE\.env apenas para NZBGEEK_* se não estiver no env).
 */
import fs from 'node:fs';
import path from 'node:path';

function loadFallbackEnv(filePath) {
  if (!fs.existsSync(filePath)) return;
  const lines = fs.readFileSync(filePath, 'utf8').split(/\r?\n/);
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const eq = trimmed.indexOf('=');
    if (eq <= 0) continue;
    const k = trimmed.slice(0, eq).trim();
    const v = trimmed.slice(eq + 1).trim();
    if (!process.env[k] && (k === 'NZBGEEK_API_KEY' || k === 'NZBGEEK_BASE_URL')) {
      process.env[k] = v;
    }
  }
}

loadFallbackEnv('E:\\POWER-MOVIE\\.env');

const API_KEY = process.env.NZBGEEK_API_KEY || '';
const BASE_URL = (process.env.NZBGEEK_BASE_URL || 'https://api.nzbgeek.info/api').replace(/\/$/, '');

if (!API_KEY) {
  console.error('NZBGEEK_API_KEY ausente');
  process.exit(1);
}

const PT_BR_RE = /\b(dublado|dual[\s._-]?audio|portuguese|pt[\s._-]?br|legendado|nacional)\b/i;

async function callNewznab(params) {
  const url = new URL(BASE_URL);
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== '') url.searchParams.set(k, String(v));
  }
  url.searchParams.set('apikey', API_KEY);
  const t0 = Date.now();
  const res = await fetch(url.toString(), { signal: AbortSignal.timeout(12000) });
  const text = await res.text();
  const ms = Date.now() - t0;
  return { status: res.status, ms, text, headers: Object.fromEntries(res.headers.entries()) };
}

function parseItems(jsonText) {
  const data = JSON.parse(jsonText);
  const raw = data?.channel?.item;
  if (!raw) return { items: [], attr: data?.channel?.['newznab:response'] || data?.channel?.response || null };
  const items = Array.isArray(raw) ? raw : [raw];
  return { items, attr: data?.channel?.['newznab:response'] || data?.channel?.response || null };
}

function redactKey(str) {
  return String(str || '').split(API_KEY).join('<REDACTED>');
}

async function main() {
  console.log('=== 1. t=caps ===');
  const caps = await callNewznab({ t: 'caps', o: 'json' });
  console.log(`status=${caps.status} ms=${caps.ms}`);
  console.log(redactKey(caps.text.slice(0, 800)));

  const samples = [
    { label: 'Movie: Inception (tt1375666)', params: { t: 'movie', imdbid: '1375666', o: 'json' } },
    { label: 'Movie: Interstellar (tt0816692)', params: { t: 'movie', imdbid: '0816692', o: 'json' } },
    { label: 'Movie: Inside Out 2 (tt22022452)', params: { t: 'movie', imdbid: '22022452', o: 'json' } },
    { label: 'Movie: Deadpool & Wolverine (tt6263850)', params: { t: 'movie', imdbid: '6263850', o: 'json' } },
    { label: 'Movie: Cidade de Deus (tt0317248)', params: { t: 'movie', imdbid: '0317248', o: 'json' } },
    { label: 'Movie: Ainda Estou Aqui (tt14961016)', params: { t: 'movie', imdbid: '14961016', o: 'json' } },
    { label: 'Movie: Dune Part Two (tt15239678)', params: { t: 'movie', imdbid: '15239678', o: 'json' } },
    { label: 'TV imdbid+S+E: Breaking Bad S01E01 (tt0903747)', params: { t: 'tvsearch', imdbid: '0903747', season: 1, ep: 1, o: 'json' } },
    { label: 'TV imdbid+S+E: The Last of Us S01E01 (tt3581920)', params: { t: 'tvsearch', imdbid: '3581920', season: 1, ep: 1, o: 'json' } },
    { label: 'TV imdbid+S+E: House of the Dragon S02E01 (tt11198330)', params: { t: 'tvsearch', imdbid: '11198330', season: 2, ep: 1, o: 'json' } },
    { label: 'TV q= fallback: Breaking Bad S01E01', params: { t: 'tvsearch', q: 'Breaking Bad S01E01', o: 'json' } },
  ];

  console.log('\n=== 2. Amostra de buscas (10+ títulos) ===');
  let sampleGuid = null;
  for (const s of samples) {
    const r = await callNewznab(s.params);
    let count = 0;
    let ptbr = 0;
    let first = null;
    try {
      const parsed = parseItems(r.text);
      count = parsed.items.length;
      for (const it of parsed.items) {
        const title = it?.title || '';
        if (PT_BR_RE.test(title)) ptbr++;
      }
      if (parsed.items[0]) {
        first = {
          title: parsed.items[0].title,
          guid: redactKey(parsed.items[0].guid?.['#text'] || parsed.items[0].guid),
          link: redactKey(parsed.items[0].link),
          size: parsed.items[0].enclosure?.['@attributes']?.length || parsed.items[0].size || null,
          pubDate: parsed.items[0].pubDate,
        };
        if (!sampleGuid) {
          const rawGuid = parsed.items[0].guid?.['#text'] || parsed.items[0].guid || '';
          sampleGuid = String(rawGuid).split('/').pop() || String(rawGuid);
        }
      }
    } catch (e) {
      console.log(`${s.label}: status=${r.status} ms=${r.ms} PARSE_ERR=${e.message} body=${redactKey(r.text.slice(0, 200))}`);
      continue;
    }
    console.log(`${s.label} => status=${r.status} ms=${r.ms} total=${count} ptbr=${ptbr}`);
    if (first) console.log('   first:', JSON.stringify(first));
  }

  if (sampleGuid) {
    console.log('\n=== 3. Teste t=get (download .nzb) ===');
    // Testar se guid é ID puro ou URL
    const idOnly = sampleGuid.replace(/^.*id=/, '').replace(/&.*$/, '');
    const getRes = await callNewznab({ t: 'get', id: idOnly });
    console.log(`t=get id=${redactKey(idOnly)} => status=${getRes.status} ms=${getRes.ms} bytes=${getRes.text.length} startsWithNzb=${getRes.text.includes('<nzb')}`);
    console.log('   headers:', JSON.stringify({ 'content-type': getRes.headers['content-type'], 'content-disposition': getRes.headers['content-disposition'] }));
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
