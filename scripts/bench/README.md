# Diagnósticos locais do Adom

Execute na raiz do projeto, com Node 22 e o container `stremio-adom` ativo.

## Fila de portões

```powershell
node --test scripts/bench/gate-audit.test.mjs
Get-Content -Raw -Encoding utf8 scripts/bench/gate-audit.mjs | docker exec -i stremio-adom node --input-type=module -
```

A leitura usa uma única transação SQLite em modo somente leitura. O limiar de 31 dias
é calculado sobre `crawl_url.checked_at`. Uma linha antiga ainda precisa do veredito
de expiração do resolver. A elegibilidade mede a seleção SQL antes dos freios por
tráfego, ocupação do Flare e cota. O prazo estimado supõe uma tentativa por item
sem novas entradas, reaproveitamento de pagamentos ou falhas.
