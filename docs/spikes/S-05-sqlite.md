# Spike S-05: SQLite embutido com FTS5 + `sqlite-vec`, e `oly-wf-model` em wasm32

Data: 2026-12-03. Referências: SRS ADR-04, ADR-10, §5, §10.1, §10.6, §12.2 e §15.

## Pergunta

`rusqlite` com SQLite embutido (feature `bundled`), FTS5 e `sqlite-vec` compila e funciona em Linux e Windows? O `oly-wf-model` compila para `wasm32-unknown-unknown` com `wasm-bindgen`? A busca atende às metas da §12.2?

- Texto (FTS5): ≤ 50 ms com 10 mil documentos.
- Semântica top-10: ≤ 200 ms com 50 mil pedaços de 768 dimensões.

## Resposta curta

Sim nas três partes. FTS5 fica muito abaixo da meta (p95 de 8 a 12 ms). A busca vetorial `float[768]` do `sqlite-vec` (força bruta) atende, mas com folga moderada: p95 de 87 a 144 ms na máquina local, que é mais forte que a de referência. **Decisão: seguir**, com a quantização `int8` do próprio `sqlite-vec` como recuo já medido.

## Método

- Crate `oly-store`: `rusqlite` 0.43 (`bundled`, SQLite 3.54.1) e `sqlite-vec` 0.1.9 ligado estaticamente e registrado com `sqlite3_auto_extension` (`oly_store::register_sqlite_vec`). `oly_store::open` abre o arquivo em WAL, `synchronous=NORMAL`, `foreign_keys=ON`.
- Esquema igual ao da §5: `library_chunks`, `library_fts` (FTS5 com conteúdo externo, `unicode61 remove_diacritics 2`) e `library_vec` (`vec0`, `float[768]`, distância L2; com vetores normalizados a ordem é a mesma do cosseno).
- Corpus sintético com semente fixa (`splitmix64`, semente `0x055EED`):
  - 10 mil documentos de 120 a 320 palavras em português, vocabulário de ~280 palavras com distribuição enviesada (palavras comuns aparecem muito, raras pouco).
  - 50 mil vetores gaussianos normalizados de 768 dimensões.
- Consultas:
  - Texto: 300 consultas (frase entre aspas, prefixo `abcd*` e E implícito de 1 a 3 termos), `ORDER BY rank LIMIT 20` com `snippet()`. 20 de aquecimento.
  - Vetor: 100 vetores aleatórios, `MATCH ? AND k = 10`. 5 de aquecimento.
- Cache quente (o arquivo cabe no cache de páginas do SO). Inserção numa transação só por tabela.
- Comando reproduzível:

  ```sh
  cargo run --release -p oly-store --example s05_bench -- <pasta> [--quantized]
  ```

  `--quantized` cria também `int8[768]` (`vec_quantize_int8(…, 'unit')`) e `bit[768]` (`vec_quantize_binary`) a partir dos vetores float e mede a busca neles.

- Teste de unidade `fts5_and_vec0_work_in_wal` (`cargo test -p oly-store`): WAL ativo, FTS5 com remoção de acentos (`animacao` acha `animação`) e KNN no `vec0`.

## Ambiente

| Item | Valor |
|---|---|
| CPU | AMD Ryzen 5 4600G (6 núcleos / 12 threads) |
| RAM | 15 GiB (cerca de 4 GiB livres durante o teste) |
| SO | Fedora 45, kernel 7.3.4, x86_64 |
| Rust | 1.100.0 (Fedora), perfil `release` |
| Disco | SSD (não verificado se NVMe) |
| Carga | **máquina ocupada**: outros agentes compilavam ao mesmo tempo, load average entre 11 e 18 em 12 threads |

A máquina de referência da §12.1 (i5-10210U ou Ryzen 5 3500U, SSD SATA) é mais lenta por núcleo. Cada consulta do SQLite usa um núcleo só, então `taskset -c 0-3` limita a concorrência disponível, mas não reproduz a velocidade por núcleo da referência.

## Números

SQLite 3.54.1, `sqlite-vec` v0.1.9. Tempos em ms.

### Busca

| Busca | Execução | p50 | p95 | máx |
|---|---|---|---|---|
| FTS5 top-20 + snippet, 10 mil docs | 12 threads | 3,62 | 8,91 | 23,82 |
| FTS5 top-20 + snippet, 10 mil docs | `taskset -c 0-3` | 3,02 | 7,70 | 21,95 |
| FTS5 top-20 + snippet, 10 mil docs | `taskset -c 0-3`, só float | 3,88 | 8,86 | 22,01 |
| `vec0` float[768] top-10, 50 mil | 12 threads | 92,91 | 143,83 | 225,01 |
| `vec0` float[768] top-10, 50 mil | `taskset -c 0-3` | 80,72 | 101,72 | 120,74 |
| `vec0` float[768] top-10, 50 mil | `taskset -c 0-3`, só float | 73,64 | 87,08 | 115,23 |
| `vec0` int8[768] top-10, 50 mil | 12 threads | 43,61 | 47,74 | 52,20 |
| `vec0` int8[768] top-10, 50 mil | `taskset -c 0-3` | 47,36 | 48,84 | 50,49 |
| `vec0` bit[768] top-10, 50 mil | 12 threads | 3,62 | 4,62 | 4,71 |
| `vec0` bit[768] top-10, 50 mil | `taskset -c 0-3` | 3,24 | 4,35 | 4,63 |

O máximo de 225 ms (1 de 100 consultas float, rodada de 12 threads) coincide com o pico de carga da máquina; o p95 ficou dentro da meta em todas as rodadas.

### Inserção e tamanho

| Inserção | 12 threads (s) | `taskset -c 0-3` (s) |
|---|---|---|
| 10 mil docs (tabela + FTS5) | 0,36 | 0,39 |
| 50 mil vetores float[768] | 9,64 | 8,83 |
| `int8` a partir do float (`INSERT … SELECT`) | 27,85 | 25,89 |
| `bit` a partir do float (`INSERT … SELECT`) | 23,40 | 28,71 |

| Arquivo após `wal_checkpoint(TRUNCATE)` | MiB |
|---|---|
| Texto + float[768] | 166,5 |
| Texto + float + int8 + bit | 210,1 |

## Build cruzado

| Alvo | Como foi verificado | Resultado |
|---|---|---|
| Linux x86_64 (GCC) | local e job `rust` do CI | `cargo test -p oly-store` passa |
| Windows x86_64 (MSVC) | job `rust-windows` (`windows-latest`), sem máquina Windows | `cargo test -p oly-store` passa: SQLite `bundled` e `sqlite-vec.c` compilam com MSVC e o teste de FTS5 + `vec0` roda |
| `wasm32-unknown-unknown` | passo `cargo build -p oly-wf-model --target wasm32-unknown-unknown` no job `rust` | compila. Localmente não deu para testar: o Rust do Fedora não tem o `std` de wasm32 e não há `rustup` |

`oly-wf-model` exporta `validateDocument(json)` via `wasm-bindgen`. Depende só de `wasm-bindgen` e `serde_json`, sem I/O nem `oly-store`. O erro é `String` (não `JsError`) para que o núcleo nativo chame a mesma função; `JsError` entra em pânico fora do wasm.

## Licenças e auditoria

- `cargo-deny check licenses` passou sem exceção nova: `libsqlite3-sys` é MIT; o SQLite (domínio público) não aparece como licença separada no metadado do crate; `sqlite-vec` declara `MIT/Apache-2.0`. Nenhuma mudança em `deny.toml`.
- `cargo-deny check advisories` **falhou** com `rusqlite` 0.40 / `libsqlite3-sys` 0.38 (SQLite 3.53.2): RUSTSEC-2026-0459 (CVE-2026-119375). SQLite antes do 3.54.0 pode devolver memória não inicializada ao abrir um banco junto de um `-wal` com tamanho de página diferente. Correção: `rusqlite` 0.43 / `libsqlite3-sys` 0.40 (SQLite 3.54.1). **Consequência:** o `rusqlite` 0.41+ declara Rust 1.89, então o MSRV do workspace subiu de 1.88 para 1.89.

## Decisão: seguir

- FTS5 no SQLite embutido atende com folga, cerca de 5x abaixo da meta no p95.
- `sqlite-vec` float[768] por força bruta atende com folga moderada: p95 entre 87 e 144 ms contra 200 ms, numa máquina mais rápida por núcleo e ocupada.
- Recuo, sem trocar de biblioteca:
  - `int8[768]`: p95 de cerca de 48 ms, estável, 1/4 do espaço.
  - `bit[768]` como pré-filtro e reordenação em float dos ~100 melhores: p95 abaixo de 5 ms, com perda de recall.

  Só adotar o recuo se a medição na máquina de referência passar de 200 ms; o recall do `int8` e do `bit` não foi medido.
- ADR-04 fica como está, com uma correção: `rusqlite` ≥ 0.41 e MSRV 1.89.

## Riscos e pendências

1. **Meta vetorial sem medição na máquina de referência.** Pela diferença de velocidade por núcleo, a estimativa é que o p95 do float fique perto de 150 ms, mas isso não foi medido. Rodar `s05_bench` num i5-10210U ou Ryzen 5 3500U com SSD SATA antes do M3 (biblioteca). A busca é linear: com 100 mil pedaços o tempo dobra e a meta deixa de ser atendida sem quantização.
2. **Cache frio não medido.** São cerca de 150 MiB de vetores. A primeira busca depois de abrir o app lê tudo do disco, e num SSD SATA isso leva centenas de ms. Avaliar `PRAGMA mmap_size` ou um aquecimento em segundo plano.
3. **Recall do `int8` e do `bit` não medido.** Os vetores do teste são aleatórios. Medir com embeddings reais (Ollama) se o recuo for necessário.
4. **`sqlite-vec` é 0.1.x (pré-1.0).** O formato do `vec0` pode mudar. A §10.6 já prevê recriar `library_vec`, então o risco é baixo.
5. **Inserção vetorial lenta:** cerca de 9 s para 50 mil linhas. Indexar em segundo plano pelo escritor único (ADR-04), em lotes, para não segurar a fila de escrita.
6. **`unsafe`:** o registro do `sqlite-vec` usa `transmute` do ponto de entrada (caminho documentado pelo crate), com `#[allow(unsafe_code)]` local. Ele não aparece em outro lugar do workspace.
7. **wasm só no CI.** O build local de wasm32 precisa do `rustup` ou do pacote `rust-std-static-wasm32-unknown-unknown` do Fedora.
