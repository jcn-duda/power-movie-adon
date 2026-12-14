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

## Primeira resposta de 100 obras

```powershell
node --test scripts/bench/stream-audit.test.mjs
node scripts/bench/run-stream-audit.mjs
$report = Get-ChildItem .tmp-stream-audit-*.json | Sort-Object LastWriteTime -Descending | Select-Object -First 1
node scripts/bench/audit-summary.mjs $report.FullName --markdown
```

O comando executa buscas reais pelo gateway do container, duas por vez, com 500 ms
de intervalo por trabalhador. Há tráfego nos indexadores e efeitos normais de busca
como gravação de cache e pausa do crawler durante atividade. Não limpa o cache.
A auditoria lê `GET /autofetch` na admin de loopback antes e depois das buscas.
O campo `channel` mede a variação dos contadores do processo durante a rodada,
incluindo tráfego concorrente e trabalho anterior. `downloadsAccepted` soma
aceites imediatos e do dreno, sem contar limpezas ou garantir conclusão.
`deferred`, `retried` e `rejected` medem entradas na reserva, reenvios e
recusas na publicação. `pendingBefore` e `pendingAfter` medem só a reserva.
Sem leitura válida, com worker inativo ou queda de contador, o resultado é
`null`. Reiniciar o gateway zera os contadores. Descarte medições que cruzem
um reinício. A amostra P2P desliga o Chupim por busca e não força saturação.

O relatório local fica em `.tmp-stream-audit-<timestamp>.json`. Havendo falha HTTP,
timeout ou resposta inválida, o comando grava o relatório e termina com código 1.
O resumo sai no terminal. A opção `--markdown` também grava as tabelas por obra,
grupo e fonte ao lado do JSON, com a extensão adicional `.md`.

São 30 filmes de 2023 a 2026, 20 anteriores a 2010, 20 séries, 15 animes e 15 filmes
brasileiros. Séries e animes usam S01E01. Os anos seguem o catálogo Cinemeta e
podem diferir da estreia no país de origem. A amostra fixa permite repetir a comparação.

- `ms` mede até o recebimento e leitura do primeiro JSON, incluindo eventuais acertos
  de cache. O resumo calcula p50 e p95 por posição ordenada nas respostas válidas.
  As contagens por grupo representam obras, o bloco `streams` conta resultados.
- A consulta P2P desliga debrid e autofetch na configuração da requisição. Quando
  a conta AllDebrid do operador está habilitada, um único GET de inventário no início
  permite contar hashes já prontos na conta (`ready`). Zero coincidências não exclui
  cache global. Sem inventário o campo é nulo. Não há upload, exclusão ou play.
- `dub` usa os selos DUB e DUAL do addon. NAC é separado. `claimOnly` sinaliza textos
  como Dublado, Dual Audio e PT-BR sem selo. Não há inspeção das faixas de áudio.
- Atribuição por fonte exibida no resultado após os filtros e as cotas. `exclusive`
  indica obras nas quais só essa fonte apareceu. A contagem de duplicatas usa o
  mesmo hash na obra. `review` indica divergência de ano ou episódio para conferência,
  sem concluir que o arquivo está errado. Avisos não contam como streams.

### Reconsultar apenas as obras sem resultado

```powershell
node scripts/bench/run-stream-audit.mjs --retry-empty $report.FullName
$retry = Get-ChildItem .tmp-stream-retry-*.json | Sort-Object LastWriteTime -Descending | Select-Object -First 1
node scripts/bench/audit-summary.mjs $report.FullName --markdown $retry.FullName
```

Se a primeira rodada não tiver obras vazias, dispense as duas últimas linhas.
A reconsulta mantém a configuração e não inclui erros de transporte. Pode aproveitar
o cache e o trabalho de fundo. O resultado sozinho não distingue os dois efeitos.
O resumo agrupa fontes que só diferem por caixa, espaços, pontos, hífens ou sublinhados.
