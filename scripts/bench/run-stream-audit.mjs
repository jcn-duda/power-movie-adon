import { readFileSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { validate, emptyIds } from './stream-audit.mjs';

const load = name => readFileSync(new URL(name, import.meta.url), 'utf8');
const titles = JSON.parse(load('titles-100.json'));
validate(titles);
if (process.argv.length !== 2 && (process.argv[2] !== '--retry-empty' || process.argv.length !== 4))
  throw new Error('Uso: node scripts/bench/run-stream-audit.mjs [--retry-empty relatório.json]');
const retry = process.argv[3] ? emptyIds(JSON.parse(readFileSync(process.argv[3], 'utf8'))) : null;
if (retry && !retry.length) { console.log('Nenhuma obra vazia para repetir.'); process.exit(0); }
if (retry?.some(id => !titles.some(t => t.id === id))) throw new Error('Amostra diferente da atual');
// Executa no próprio addon. Não copia arquivos para o volume nem traz a chave para o host.
const proc = spawn('docker', ['exec', '-i', 'stremio-adom', 'node', '--input-type=module', '-'],
  { stdio: ['pipe', 'pipe', 'inherit'] });
proc.stdin.end(load('stream-audit.mjs') + '\nconsole.log(JSON.stringify(await audit('
  + JSON.stringify(titles) + ',' + JSON.stringify(retry) + ')));');
let data = '';
proc.stdout.setEncoding('utf8');
proc.stdout.on('data', chunk => { data += chunk; });
proc.on('close', code => {
  if (code !== 0) { process.exitCode = 1; return; }
  const report = JSON.parse(data);
  if (report.rows.length !== (retry?.length ?? titles.length)) throw new Error('Auditoria incompleta');
  const out = (retry ? '.tmp-stream-retry-' : '.tmp-stream-audit-') + Date.now() + '.json';
  if (retry) console.log('Obras recuperadas: ' + report.rows.filter(r => r.count > 0).length + '/' + retry.length);
  writeFileSync(out, JSON.stringify(report, null, 2) + '\n', { flag: 'wx' });
  console.log(out);
  if (report.rows.some(r => r.error)) process.exitCode = 1;
});
