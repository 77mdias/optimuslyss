# Fixtures de contrato dos CLIs (spike S-04)

Saída real de cada CLI, gravada uma vez por versão em `<cli>/<versão>/` e sanitizada. Os testes (`tests/cli_contracts.rs`) só leem estes arquivos; o CI nunca chama um CLI.

- `*.jsonl` de `claude`: as linhas do stdout de `claude -p --output-format stream-json --verbose`, como vieram.
- `*.jsonl` de `codex`, `opencode` e `agy`: cada linha é `{"dir": "send" | "recv", "msg": {...}}`, na ordem da conversa JSON-RPC.
- Valores de plano, cota e expiração de login foram trocados por valores sintéticos plausíveis.
- `steps/`: os passos usados em cada gravação (entrada do `capture.py`).
- `tests/fixture_privacy.rs` falha se aparecer o usuário, a `$HOME` ou o hostname da máquina que roda o teste, ou um UUID não sintético. A checagem vale para o texto cru e para as strings concatenadas por campo, porque os deltas em streaming picam um caminho em pedaços.

## Gravar uma versão nova

1. Use uma **conta Unix descartável** (por exemplo, `useradd -m olyrec`), com `HOME` próprio e sem nada pessoal. Faça login nos CLIs nessa conta, pelo fluxo de cada CLI. O nome de usuário, a home e o hostname aparecem na saída dos CLIs de jeitos que nenhuma lista de sanitização pega por inteiro.
2. Rode dentro do sandbox (`oly-sandbox`, exemplo `s03_run`), numa pasta curta, por exemplo `/tmp/w/work` e `/tmp/w/outside`.
3. Faça poucas chamadas curtas: no máximo 5 prompts por CLI. O script não lê credenciais; quem usa o login é o próprio CLI.

```sh
export OLY_WORK=/tmp/w/work OLY_OUTSIDE=/tmp/w/outside OLY_FIXTURE_STRIP=/tmp/w
python3 capture.py ndjson claude/<v>/print-basic.jsonl -- \
  claude -p "Responda só OK." --output-format stream-json --verbose --include-partial-messages
python3 capture.py ndjson claude/<v>/stream-input-two-turns.jsonl --stdin steps/claude-stdin-two-turns.jsonl -- \
  claude -p --input-format stream-json --output-format stream-json --verbose
python3 capture.py jsonrpc codex/<v>/app-server-turns.jsonl --script steps/codex-app-server-turns.json -- codex app-server
python3 capture.py jsonrpc agy/<v>/acp-prompt.jsonl --script steps/acp-prompt.json -- agy acp --disable-telemetry
```

O script troca caminhos (home, `OLY_FIXTURE_STRIP`), e-mails, UUIDs (por falsos estáveis), ids opacos do fornecedor, tokens longos e campos de conta e organização. Também descarta notificações que só ecoam a configuração do usuário (servidores MCP, hooks, marketplaces) e corta a lista de comandos do ACP. A sanitização funciona por lista de negação e **não é suficiente sozinha**. Depois de gravar:

- rode `cargo test -p oly-agents --test fixture_privacy`;
- leia o arquivo à mão, inclusive o texto das respostas;
- troque plano, cota e datas de reset por valores sintéticos.

Nos arquivos de prompt do `agy` e do `opencode`, ids legíveis (métodos de login, modos) aparecem como `id_000N` (gravados com uma versão anterior do script); os valores reais estão em `acp-init.jsonl`.
