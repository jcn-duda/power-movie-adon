import { resolvers } from '../src/config/resolvers.js';

// O Docker executa esta sonda fora do shell do entrypoint. Sem CSV explícito,
// ambos precisam assumir todos os resolvers. O Rust também aceita nome:porta.
const ports = resolvers().ports;
const spec = process.env.BR_RESOLVER_RUST || Object.keys(ports).join(',');
const probes = [
  '7000/manifest.json', '7100/manifest.json', '9117/', '8191/', '2019/config/',
  Number(process.env.CRAWL_SIDECAR_PORT || 7077) + '/health',
];
for (const item of spec.split(',')) {
  if (!item.trim()) continue;
  const [name, override] = item.trim().split(':');
  const port = Number(override ?? ports[name as keyof typeof ports]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error('Porta inválida em BR_RESOLVER_RUST');
  }
  probes.push(port + '/health');
}

// Só loopback. O /health dos resolvers não faz busca nem aquece o Flare.
const signal = AbortSignal.timeout(3500);
await Promise.all(probes.map(async (path) => {
  try {
    const response = await fetch('http://127.0.0.1:' + path, {
      signal, redirect: 'manual',
      headers: path === '2019/config/' ? { Origin: 'http://127.0.0.1:2019' } : {},
    });
    await response.body?.cancel();
    if (response.ok || (path === '9117/' && response.status < 400)) return;
    console.error(path, response.status);
  } catch {
    console.error(path, 'indisponível');
  }
  process.exitCode = 1;
}));
