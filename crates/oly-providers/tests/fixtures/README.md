# Fixtures de contrato dos CLIs (spike S-04)

Saída real de cada CLI, gravada uma vez por versão em `<cli>/<versão>/` e sanitizada. Os testes (`tests/cli_contracts.rs`) só leem estes arquivos; o CI nunca chama um CLI.

- `*.jsonl` de `claude`: as linhas do stdout de `claude -p --output-format stream-json --verbose`, como vieram.
- `*.jsonl` de `codex`, `opencode` e `agy`: cada linha é `{"dir": "send" | "recv", "msg": {...}}`, na ordem da conversa JSON-RPC.
- Todas as gravações rodaram dentro do Landlock (`oly-sandbox`, exemplo `s03_run`), com ambiente limpo.

## Gravar uma versão nova

Só na máquina de quem já está logado no CLI, com poucas chamadas curtas ("Responda só OK."). O script não lê credenciais; quem faz login é o próprio CLI.

```sh
OLY_FIXTURE_STRIP=/pasta/onde/o/cli/rodou \
  python3 capture.py ndjson  claude/<versão>/print-basic.jsonl -- claude -p "Responda só OK." --output-format stream-json --verbose
python3 capture.py jsonrpc codex/<versão>/app-server-turns.jsonl --script passos.json -- codex app-server
```

O script troca caminho da home, e-mails, UUIDs (por falsos estáveis), ids opacos do fornecedor, tokens longos e campos de conta e organização; descarta notificações que só ecoam a configuração do usuário (servidores MCP, hooks, marketplaces) e corta a lista de comandos do ACP. **Revise o arquivo à mão antes do commit.**

Nos arquivos de prompt do `agy` e do `opencode` gravados antes da última versão do script, ids legíveis (métodos de login, modos) aparecem como `id_000N`; os valores reais estão em `acp-init.jsonl`.
