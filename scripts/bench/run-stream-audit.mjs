import { readFileSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { validate } from './stream-audit.mjs';

const load = name => readFileSync(new URL(name, import.meta.url), 'utf8');
const titles = JSON.parse(load('titles-100.json'));
validate(titles);
// Executa no próprio addon. Não copia arquivos para o volume nem traz a chave para o host.
const proc = spawn('docker', ['exec', '-i', 'stremio-adom', 'node', '--input-type=module', '-'],
  { stdio: ['pipe', 'pipe', 'inherit'] });
proc.stdin.end(load('stream-audit.mjs') + '\nconsole.log(JSON.stringify(await audit('
  + JSON.stringify(titles) + ')));');
let data = '';
proc.stdout.setEncoding('utf8');
proc.stdout.on('data', chunk => { data += chunk; });
proc.on('close', code => {
  if (code !== 0) { process.exitCode = 1; return; }
  const report = JSON.parse(data);
  if (report.rows.length !== titles.length) throw new Error('Auditoria incompleta');
  const out = '.tmp-stream-audit-' + Date.now() + '.json';
  writeFileSync(out, JSON.stringify(report, null, 2) + '\n', { flag: 'wx' });
  console.log(out);
  if (report.rows.some(r => r.error)) process.exitCode = 1;
});
