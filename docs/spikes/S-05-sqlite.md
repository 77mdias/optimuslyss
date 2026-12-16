# Spike S-05: SQLite embutido com FTS5 + `sqlite-vec`, e `oly-wf-model` em wasm32

Data: 2026-12-03, revisado em 2026-12-16 (FTS medido na escala certa). Referências: SRS ADR-04, ADR-10, §5, §10.1, §10.6, §12.2 e §15.

## Pergunta

`rusqlite` com SQLite embutido (feature `bundled`), FTS5 e `sqlite-vec` compila e funciona em Linux e Windows? O `oly-wf-model` compila para `wasm32-unknown-unknown` com `wasm-bindgen`? A busca atende às metas da §12.2?

- Texto (FTS5): ≤ 50 ms com 10 mil documentos.
- Semântica top-10: ≤ 200 ms com 50 mil pedaços de 768 dimensões.

## Resposta curta

- **Build:** sim. Linux, Windows (MSVC) e wasm32 compilam no CI.
- **Texto: não atende do jeito ingênuo, atende com recuo.** Pela §10.1 o FTS fica sobre `library_chunks` (pedaços de até ~800 tokens), então 10 mil documentos são ~50 mil pedaços. Nessa escala, `ORDER BY rank LIMIT 20` fica entre 1 e 11 ms no p95 para consultas típicas (termo raro, E de 2–3 termos, frase), mas **passa da meta nas consultas amplas**: termo muito comum (`de`, casa com 100% dos pedaços) p95 de 83 a 96 ms; prefixo de 4 letras amplo p95 de 100 a 121 ms. O recuo medido, sem trocar de biblioteca, deixa tudo abaixo de 17 ms no p95: índice de prefixo (`prefix='3 4'`) mais uma guarda que, quando a consulta casa com ≥ 10% dos pedaços, troca o `bm25` pela ordem `rowid DESC`.
- **Vetor:** atende localmente (p95 de 66 a 77 ms nesta revisão; 87 a 144 ms na primeira medição, com a máquina mais carregada). **A medição na máquina de referência continua pendente antes do M3.** A referência é ~1,5x mais lenta: no pior número local, 144 ms viram ~215 ms estimados, acima da meta. O plano para esse caso é a quantização `int8` do próprio `sqlite-vec` (p95 de 37 a 47 ms aqui).

**Decisão: seguir com SQLite + FTS5 + `sqlite-vec`, adotando o recuo do FTS** (detalhes em "Decisão").

## Método

- Crate `oly-store`: `rusqlite` 0.43 (`bundled`, SQLite 3.54.1) e `sqlite-vec` 0.1.9 ligado estaticamente e registrado com `sqlite3_auto_extension` (`oly_store::register_sqlite_vec`, que devolve erro em vez de entrar em pânico). `oly_store::open` abre o arquivo em WAL, `synchronous=NORMAL`, `foreign_keys=ON` e `busy_timeout` de 5 s.
- Esquema igual ao da §5: `library_chunks`, `library_fts` (FTS5 com conteúdo externo, `unicode61 remove_diacritics 2`) e `library_vec` (`vec0`, `float[768]`, distância L2; com vetores normalizados a ordem é a mesma do cosseno).
- Corpus sintético com semente fixa (`splitmix64`, semente `0x055EED`):
  - **50 mil pedaços de 400 a 800 palavras** (média 599; ~30 milhões de palavras no total).
  - **Vocabulário de 8 mil termos com distribuição de Zipf (s = 1)**: as ~280 palavras reais em português na cabeça (artigos e preposições nas posições mais frequentes, depois palavras de design e produto) e pseudo-palavras de 3 sílabas na cauda. Com isso um termo raro casa com algumas centenas de pedaços, não com todos.
  - 50 mil vetores gaussianos normalizados de 768 dimensões.
- Consultas de texto, `ORDER BY rank LIMIT 20` com `snippet()`, como a interface faria. Cada grupo é medido separado:
  - termo raro (posição ≥ 3000 no vocabulário): 100 consultas;
  - E implícito de 2 a 3 termos de conteúdo: 100;
  - frase de 2 palavras tirada do próprio corpus: 100;
  - prefixo de 4 letras (`abcd*`): 100. As pseudo-palavras vizinhas no ranking compartilham as duas primeiras sílabas, então o prefixo típico cobre ~60 termos e casa com ~60% dos pedaços. É um caso amplo de propósito;
  - termo comum: `de` (casa com os 50 mil pedaços, o pior caso do `ORDER BY rank`) e `projeto` (~30 mil), 30 repetições cada.
  - 5 consultas de aquecimento por grupo.
- Recuos medidos sobre as mesmas consultas (`--fts-variants`):
  - **guarda ≥ 10%:** antes da busca, `SELECT 1 … MATCH ? LIMIT 1 OFFSET 4999` diz se a consulta casa com pelo menos 10% dos pedaços (percorre só rowids, sem `bm25`). Se casa, a busca usa `ORDER BY rowid DESC LIMIT 20`, que o FTS5 lê direto da lista de documentos; senão, `ORDER BY rank LIMIT 20`. O tempo medido inclui a sondagem;
  - **`prefix='3 4'`:** tabela FTS5 igual, com índice de prefixos de 3 e 4 caracteres;
  - **`detail=column`:** tabela FTS5 sem posições (sem consulta de frase).
- Vetor: 100 vetores aleatórios, `MATCH ? AND k = 10`. 5 de aquecimento. `--quantized` cria também `int8[768]` (`vec_quantize_int8(…, 'unit')`) e `bit[768]` (`vec_quantize_binary`) a partir dos vetores float.
- Cache quente (o arquivo cabe no cache de páginas do SO). Inserção numa transação só por tabela. Cada consulta do SQLite roda numa thread só; sem `taskset`.
- Comando reproduzível:

  ```sh
  cargo run --release -p oly-store --example s05_bench -- <pasta> --fts-variants --quantized
  ```

- Teste de unidade `fts5_and_vec0_work_in_wal` (`cargo test -p oly-store`): WAL e `busy_timeout` ativos, FTS5 com remoção de acentos (`animacao` acha `animação`) e KNN no `vec0`.

## Ambiente

| Item | Valor |
|---|---|
| CPU | AMD Ryzen 5 4600G (6 núcleos / 12 threads) |
| RAM | 15 GiB (~8 GiB disponíveis durante o teste) |
| SO | Fedora 45, kernel 7.3.8, x86_64 |
| Rust | 1.100.0 (Fedora), perfil `release` |
| Disco | SSD (não verificado se NVMe); banco em `target/`, fora do tmpfs |
| Carga | outros agentes compilavam ao mesmo tempo. `uptime` (load average de 1 min): rodada 1 de 5,6 no início a 11,9 no fim; rodada 2 de 12,2 a 6,3 |

A máquina de referência da §12.1 (i5-10210U ou Ryzen 5 3500U, SSD SATA) é ~1,5x mais lenta por núcleo.

## Números

SQLite 3.54.1, `sqlite-vec` v0.1.9. Tempos em ms, p95 e máximo das duas rodadas (a menor e a maior). "Casam" é a mediana de pedaços que casam com a consulta.

### Texto: `library_fts` como na §5, `ORDER BY rank LIMIT 20` + `snippet`

| Consulta | Casam | p50 | p95 | máx |
|---|---|---|---|---|
| termo raro | 568 | 1,0–1,1 | 1,5 | 1,6–2,2 |
| E implícito, 2–3 termos | 174 | 1,5 | 3,3–3,4 | 8,0–8,1 |
| frase de 2 palavras | 6 | 1,5 | 9,7–10,2 | 19,7–20,6 |
| prefixo de 4 letras | 30 006 | 35–41 | **100–121** | 165–191 |
| termo comum `de` | 50 000 | 76 | **83–96** | 84–109 |
| termo comum `projeto` | 29 823 | 26–27 | 26–27 | 27 |

O custo está no `bm25`: com `ORDER BY rank` o FTS5 calcula a nota de todo pedaço que casa antes de devolver os 20 melhores, e o `LIMIT` não corta esse trabalho. Consultas que casam com quase tudo passam da meta.

### Recuos

| Variante | Consulta | p95 | máx |
|---|---|---|---|
| guarda ≥ 10% | termo raro / E / frase | 1,5–1,7 / 3,9–4,2 / 15,3–15,4 | 2,1 / 6,1 / 27–29 |
| guarda ≥ 10% | prefixo de 4 letras | **55–59** | 110–138 |
| guarda ≥ 10% | `de` / `projeto` | 1,7–3,5 / 1,0–2,0 | 3,9 / 2,4 |
| `prefix='3 4'`, sem guarda | prefixo de 4 letras | 64–66 | 85–130 |
| `prefix='3 4'`, sem guarda | `de` | 82–129 | 83–136 |
| **`prefix='3 4'` + guarda ≥ 10%** | termo raro / E / frase | 1,6–1,8 / 3,8–5,7 / 14,8–16,8 | 1,9 / 8,2 / 32–39 |
| **`prefix='3 4'` + guarda ≥ 10%** | prefixo de 4 letras | **1,4** | 1,5 |
| **`prefix='3 4'` + guarda ≥ 10%** | `de` / `projeto` | 1,7–2,3 / 1,0 | 2,4 / 1,1 |
| `detail=column`, sem guarda | termo raro / prefixo / `de` | 18–25 / 1255–1539 / 1111–1374 | 34 / 2474 / 1543 |
| `detail=column` + guarda ≥ 10% | prefixo de 4 letras | 41–46 | 75–79 |

- A guarda sozinha resolve o termo comum, mas não o prefixo amplo: juntar as listas de ~60 termos na sondagem e na busca ainda custa.
- O índice de prefixo sozinho não resolve: o prefixo vira uma lista só, mas o `bm25` sobre 30 mil pedaços continua caro.
- Os dois juntos deixam todo grupo abaixo de 17 ms no p95. O máximo isolado fica em 39 ms (frase), dentro da meta.
- `detail=column` piora: o `bm25` precisa de contagem de ocorrências, que sem posições no índice é feita retokenizando o texto de cada pedaço. Também perde a busca por frase. Descartado.

### Vetor

| Busca | p50 | p95 | máx |
|---|---|---|---|
| `vec0` float[768] top-10, 50 mil | 62 | 66–77 | 68–125 |
| `vec0` int8[768] top-10, 50 mil | 36–37 | 37–47 | 38–54 |
| `vec0` bit[768] top-10, 50 mil | 2,7–4,4 | 2,8–6,1 | 3,2–10,1 |

Na primeira medição (2026-12-03, load average entre 11 e 18), o float ficou com p95 de 87 a 144 ms e máximo de 225 ms. O vetor não mudou entre as revisões; a diferença é a carga da máquina.

### Inserção e tamanho

| Inserção | tempo (s) |
|---|---|
| 50 mil pedaços (tabela + FTS5), 1 transação | 11,1–17,2 |
| 50 mil vetores float[768], 1 transação | 6,8–7,0 |
| `library_fts_pfx` (`prefix='3 4'`, `rebuild`) | 11,6–12,0 |
| `library_fts_col` (`detail=column`, `rebuild`) | 4,8–5,4 |
| `int8` a partir do float (`INSERT … SELECT`) | 16,6–21,9 |
| `bit` a partir do float (`INSERT … SELECT`) | 15,6–25,8 |

| Arquivo após `wal_checkpoint(TRUNCATE)` | MiB |
|---|---|
| Texto + FTS5 (`detail=full`) | 276,7 |
| Índice de prefixo `prefix='3 4'` (a mais) | +154,2 |
| `detail=column` (tabela a mais) | +49,8 |
| Tudo (texto, 3 FTS, float, int8, bit) | 670,2 |

## Build cruzado

| Alvo | Como foi verificado | Resultado |
|---|---|---|
| Linux x86_64 (GCC) | local e job `rust` do CI | `cargo test -p oly-store` passa |
| Windows x86_64 (MSVC) | job `rust-windows` (`windows-latest`), sem máquina Windows | `cargo test -p oly-store` passa: SQLite `bundled` e `sqlite-vec.c` compilam com MSVC e o teste de FTS5 + `vec0` roda |
| `wasm32-unknown-unknown` | passo `cargo build -p oly-wf-model --target wasm32-unknown-unknown` no job `rust` | compila. Localmente não deu para testar: o Rust do Fedora não tem o `std` de wasm32 e não há `rustup` |
| MSRV 1.89 (depois 1.93) | job `msrv` do CI (`cargo check --workspace --exclude oly-desktop --locked`) | ver CI |

`oly-wf-model` exporta `validateDocument(json)` via `wasm-bindgen`, que só entra como dependência em `cfg(target_arch = "wasm32")`: o núcleo nativo depende só de `serde_json`, sem I/O nem `oly-store`. O erro é `String` (não `JsError`) para que o núcleo nativo chame a mesma função; `JsError` entra em pânico fora do wasm.

## Licenças e auditoria

- `cargo-deny check licenses` passou sem exceção nova: `libsqlite3-sys` é MIT; o SQLite (domínio público) não aparece como licença separada no metadado do crate; `sqlite-vec` declara `MIT/Apache-2.0`. Nenhuma mudança em `deny.toml`.
- `cargo-deny check advisories` **falhou** com `rusqlite` 0.40 / `libsqlite3-sys` 0.38 (SQLite 3.53.2): RUSTSEC-2026-0459 (CVE-2026-119375). SQLite antes do 3.54.0 pode devolver memória não inicializada ao abrir um banco junto de um `-wal` com tamanho de página diferente. Correção: `rusqlite` 0.43 / `libsqlite3-sys` 0.40 (SQLite 3.54.1). **Consequência:** o `rusqlite` 0.41+ declara Rust 1.89, então o MSRV do workspace subiu de 1.88 para 1.89, agora verificado no CI. Ao juntar com o S-06, o job pegou o `specta` (RC) usando `fmt::from_fn`, estável só no Rust 1.93: o MSRV do workspace ficou em **1.93** (o `oly-desktop` pedia 1.92 e passou a herdar o do workspace).

## Decisão: seguir, com recuo no FTS

- **Texto:** FTS5 fica, mas não como `ORDER BY rank` puro. A busca da biblioteca deve:
  1. criar `library_fts` com `prefix='3 4'` (muda a §5; custa ~150 MiB a mais por 50 mil pedaços, ~55% do tamanho do texto + FTS);
  2. sondar a amplitude (`LIMIT 1 OFFSET <10% dos pedaços>`) e, se a consulta for ampla, ordenar por `rowid DESC` (os pedaços mais novos) em vez de `bm25`. Com o termo em 10% ou mais dos pedaços o `bm25` quase não diferencia os resultados; a interface pode sugerir refinar a busca.

  Se os ~150 MiB do índice de prefixo pesarem, a alternativa é limitar o prefixo na interface (mínimo de 5 letras) e manter só a guarda; não foi medido.
- **Vetor:** `float[768]` por força bruta atende localmente. Com a referência ~1,5x mais lenta, a estimativa vai de ~100 ms (carga baixa) a ~215 ms (pior número local, máquina carregada). Medir na referência antes do M3; se passar de 200 ms, usar `int8[768]` (p95 até 47 ms aqui, 1/4 do espaço) ou `bit[768]` como pré-filtro com reordenação em float dos ~100 melhores. O recall de `int8` e `bit` não foi medido.
- ADR-04 fica, com duas correções: `rusqlite` ≥ 0.43 (RUSTSEC-2026-0459) e MSRV 1.93 (ver acima); e a §5 ganha `prefix='3 4'` em `library_fts` com a guarda de amplitude na busca.

## Riscos e pendências

1. **Meta vetorial sem medição na máquina de referência.** Rodar `s05_bench` num i5-10210U ou Ryzen 5 3500U com SSD SATA antes do M3 (biblioteca). A busca é linear: com 100 mil pedaços o tempo dobra e a meta deixa de ser atendida sem quantização.
2. **FTS também sem medição na referência.** O recuo deixa folga de ~3x no p95 (≤ 17 ms contra 50 ms), o que cobre o fator de 1,5x estimado.
3. **Corpus sintético.** Zipf com 8 mil termos e pseudo-palavras não é texto real: a amplitude dos prefixos depende de como o vocabulário se agrupa. Repetir com um corpus real de `DESIGN.md` quando existir.
4. **Ordem do recuo para consultas amplas.** `rowid DESC` devolve os pedaços mais novos, não os mais relevantes. Validar com o produto (`orion-produto`) se essa ordem serve, ou se a interface deve pedir uma busca mais específica.
5. **Cache frio não medido.** São ~150 MiB de vetores e ~280 MiB de texto + FTS. A primeira busca depois de abrir o app lê do disco, e num SSD SATA isso leva centenas de ms. Avaliar `PRAGMA mmap_size` ou um aquecimento em segundo plano.
6. **Recall do `int8` e do `bit` não medido.** Os vetores do teste são aleatórios. Medir com embeddings reais (Ollama) se o recuo for necessário.
7. **`sqlite-vec` é 0.1.x (pré-1.0).** O formato do `vec0` pode mudar. A §10.6 já prevê recriar `library_vec`, então o risco é baixo.
8. **Inserção lenta:** 11 a 17 s para 50 mil pedaços de texto e ~7 s para 50 mil vetores. Indexar em segundo plano pelo escritor único (ADR-04), em lotes, para não segurar a fila de escrita.
9. **`unsafe`:** o registro do `sqlite-vec` usa `transmute` do ponto de entrada (caminho documentado pelo crate), com `#[allow(unsafe_code)]` local. Ele não aparece em outro lugar do workspace.
10. **wasm só no CI.** O build local de wasm32 precisa do `rustup` ou do pacote `rust-std-static-wasm32-unknown-unknown` do Fedora.
