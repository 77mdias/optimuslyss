# Spike S-04: contratos de cada CLI

Data: 2026-12-16. Referências: SRS ADR-09, §8.2, §8.3, §8.6, §15 e §16 (D5, D6); parecer `05` §2.

## Pergunta

Como o núcleo conversa com cada CLI de forma programática e estável?

- `claude -p` em stream-json;
- `codex app-server`;
- ACP do `opencode` e do `agy`.

O que cada um informa de tokens, custo e cota? Como saber se está logado **sem ler arquivos de credenciais**?

Critério (SRS §15): testes de contrato gravados por versão.

## Resposta curta

Os quatro têm um canal estável por stdio, com uma mensagem JSON por linha. O formato de evento interno do ADR-09 (`AgentEvent`) cobre texto, raciocínio, ferramentas, aprovação, tokens, janela de contexto (`usage_update` do ACP), cota (Claude e Codex no fluxo; `agy` pelo comando `agy usage`), fim de turno normalizado (`StopReason`, com o texto original) e erros do CLI. Ficam fora: as novas tentativas do Claude (`system/api_retry`), o custo por modelo (`modelUsage`), o título de sessão do ACP e a lista de comandos. Elas aparecem nas listas `IGNORED` de cada parser.

**D5 e D6 melhoram:**

- Os três CLIs de assinatura informam a **cota** pelo próprio CLI:
  - Claude, no evento `rate_limit_event`;
  - Codex, em `account/rateLimits/*`;
  - `agy`, no comando `agy usage --json`.
- O Claude tem **`claude auth status --json`**, que verifica o login sem gastar cota. Nenhum CLI precisou de leitura de credencial.

Entregues:

- `oly-agents::cli` (ADR-09: adaptador de CLI é só `AgentRuntime`), com os parsers `claude`, `codex`, `acp` e `agy`:
  - entrada uniforme: uma linha em, `Result<Vec<AgentEvent>, ParseError>` fora;
  - campo obrigatório ausente vira erro tipado;
  - cada parser lista os tipos de mensagem que trata (`HANDLED`) e os que ignora de propósito (`IGNORED`);
- 11 fixtures sanitizadas em `crates/oly-agents/tests/fixtures/<cli>/<versão>/`. Plano, cota e expiração de login foram trocados por valores sintéticos;
- 13 testes de contrato (`tests/cli_contracts.rs`), que só leem as fixtures. Eles conferem os valores de cota pelos parsers e falham se aparecer um tipo de mensagem que não está em nenhuma das duas listas;
- o teste `tests/fixture_privacy.rs`: falha se aparecer o usuário, a `$HOME` ou o hostname da máquina, ou um UUID não sintético, inclusive nas strings concatenadas por campo (os deltas picam o texto);
- o script de gravação `tests/fixtures/capture.py`, com os passos versionados em `tests/fixtures/steps/`.

Todas as gravações rodaram dentro do Landlock do S-03.

## Método

- Fontes:
  - `--help` de cada CLI;
  - o esquema JSON que o próprio Codex gera (`codex app-server generate-json-schema --out DIR`);
  - a saída real.
  Nenhum código de terceiros foi consultado. **Não contém material do OpenBot.**
- Chamadas reais (prompts curtos, "Responda só OK." e um teste de ferramenta):

  | CLI | Prompts | Observação |
  |---|---|---|
  | Claude | 4 | 2 tentativas anteriores não chegaram à API: rede bloqueada, 0 tokens |
  | Codex | 2 | |
  | OpenCode | 1 | sem provedor, sem custo |
  | `agy` | 3 | |

- Sanitização (`capture.py`):
  - home → `/home/user`;
  - pasta de trabalho → `/work`;
  - e-mails;
  - UUIDs trocados por falsos estáveis, para manter a correlação;
  - ids opacos do fornecedor (`msg_…`, `toolu_…`, `ses_…`) → `id_000N`;
  - `request_id`;
  - campos de conta e organização → `<redacted>`;
  - tokens longos;
  - notificações que só ecoam a configuração do usuário (MCP, hooks, marketplaces) descartadas;
  - lista de comandos do ACP cortada em 5.
  Depois, revisão à mão.
- **Incidente:** a primeira versão do PR publicou, nos deltas `item/agentMessage/delta` do Codex, um caminho real da máquina, picado em tokens. A sanitização trabalhava string por string e não o pegou. As fixtures foram corrigidas e o histórico do branch foi reescrito. Desde então existe o teste `fixture_privacy`, e o README pede uma conta Unix descartável para gravar.
- CI: os testes não chamam CLI nenhum.

## Contratos

### Claude Code 2.1.347 (`ClaudeCliAdapter`)

- **Chamada:**

  ```sh
  claude -p --input-format stream-json --output-format stream-json --verbose \
    [--include-partial-messages] [--session-id <uuid> | --resume <id>] \
    [--append-system-prompt …] [--mcp-config … --strict-mcp-config] \
    [--permission-mode …] [--setting-sources project,local] [--safe-mode]
  ```

  As gravações usaram sempre `--verbose`.
- **Entrada** (`--input-format stream-json`): uma linha por mensagem do usuário, `{"type":"user","message":{"role":"user","content":[{"type":"text","text":"…"}]}}`. Cada linha vira um turno (fixture `stream-input-two-turns`: dois `result` no mesmo processo). O processo termina quando o stdin fecha.
- **Saída:** um objeto por linha, com `type`:

  | `type` | Conteúdo |
  |---|---|
  | `system`/`init` | `session_id`, `model`, `tools`, `permissionMode`, `apiKeySource`, `claude_code_version`, `sandbox_enabled` |
  | `system`/`status`, `system`/`api_retry` | estado; novas tentativas com `attempt`, `max_retries`, `retry_delay_ms` e `error` |
  | `stream_event` | eventos SSE da API (`message_start`, `content_block_delta` com `text_delta`…). Só com `--include-partial-messages` |
  | `assistant` | mensagem completa com blocos `text` e `tool_use` (`id`, `name`, `input`) e `usage` |
  | `user` | blocos `tool_result` (`tool_use_id`, `content`, `is_error`) |
  | `rate_limit_event` | `rate_limit_info`: `status`, `resetsAt`, `rateLimitType`, `unifiedWindows.{five_hour,seven_day}.{utilization,resetsAt,status}`, estado de excedente |
  | `result` | `subtype`, `is_error`, `result` (texto final), `stop_reason`, `session_id`, `total_cost_usd`, `usage`, `modelUsage.<modelo>.{costUSD,contextWindow}`, `permission_denials`, `terminal_reason` |

- **Sessão:** `--session-id <uuid>` escolhe o id. `--resume <id>` continua: a fixture `resume-bash-tool` retomou a sessão de `stream-input-two-turns`.
- **Uso, custo e cota:**
  - tokens por turno (entrada, saída, leitura e criação de cache);
  - `total_cost_usd` também com assinatura: é o preço de tabela (`costBasis: "list"`), não cobrança;
  - **% da cota** em `unifiedWindows` (5 h e 7 dias, de 0 a 1) com horário de reset.
- **Login:** `claude auth status --json` devolve `loggedIn`, `authMethod`, `subscriptionType` e `planTier`. Não gasta cota. A resposta traz `email`, `orgId` e `orgName`: o núcleo não deve registrar nem exibir esses campos sem necessidade.

### Codex 0.175.0 (`CodexAppServerAdapter`)

- **Chamada:** `codex app-server` (stdio é o padrão; `--listen stdio://`). JSON-RPC 2.0, uma mensagem por linha. O `--help` marca o subcomando como **`[experimental]`**.
- **Esquema:** `codex app-server generate-json-schema --out DIR` gera o contrato da versão instalada: 110 métodos do cliente, 88 notificações e 10 pedidos do servidor. Dá para comparar o esquema entre versões no catálogo.
- **Fluxo gravado:**

  ```text
  initialize {clientInfo:{name,version}}
  initialized                      (notificação)
  account/read
  account/rateLimits/read
  thread/start {cwd, sandbox, approvalPolicy}
  turn/start {threadId, input:[{type:"text",text}]}
  ```

  - Notificações do turno: `turn/started`, `item/started`, `item/agentMessage/delta`, `item/completed` (`agentMessage`, `commandExecution` com `command`, `aggregatedOutput` e `exitCode`), `thread/tokenUsage/updated`, `account/rateLimits/updated` e `turn/completed` (`turn.status`).
  - Retomada: `thread/resume`.
  - Aprovação, como pedidos do servidor: `item/commandExecution/requestApproval`, `item/fileChange/requestApproval` e `item/permissions/requestApproval`.
- **Uso e cota:**
  - `tokenUsage.last` e `.total`: `inputTokens`, `cachedInputTokens`, `cacheWriteInputTokens`, `outputTokens`, `reasoningOutputTokens`, mais `modelContextWindow`;
  - sem custo em dinheiro;
  - cota em `rateLimits.primary` (janela de 300 min) e `.secondary` (10080 min), com `usedPercent`, `resetsAt`, `planType` e `credits`.
- **Login:** `account/read` devolve `account` (`type: "chatgpt"`, `email`, `planType`, ou `null`) e `requiresOpenaiAuth`. Para entrar, `account/login/start` (não exercido). Em texto, `codex login status` responde "Logged in using ChatGPT".
- **Atenção:**
  - o app-server carrega os servidores MCP e os hooks do usuário (`~/.codex`) em cada thread;
  - emite `configWarning` sobre o bubblewrap (ver S-03);
  - o comando de shell roda no shell de login do usuário (`zsh -lc`).

### OpenCode 2.0.5 (`AcpAdapter`)

- **Chamada:** `opencode acp`, ACP com `protocolVersion: 1`.
- **`initialize`:**
  - `agentCapabilities`: `loadSession`, `mcpCapabilities.http`, `promptCapabilities` e `sessionCapabilities` (`close`, `delete`, `fork`, `list`, `resume`);
  - `authMethods`: `[{id: "opencode-login", description: "Run \`opencode auth login\` in the terminal"}]`.
- **`session/new {cwd, mcpServers: []}`:** devolve `sessionId` e `configOptions`. O modelo padrão é `opencode/deepseek-v4.1-flash-fast`, hospedado pelo OpenCode, que exige login. Também chega a notificação `available_commands_update`.
- **Prompt sem provedor:** erro JSON-RPC `-32603`, "Model unavailable", `data.errorName: "provider.no-route"`. Não houve turno, então uso e eventos de ferramenta do OpenCode **não foram gravados**.
- **Login:** `opencode auth list` ("No authenticated integrations" nesta máquina). O `initialize` não informa o estado do login; a falta de provedor só aparece no prompt.
- **Cota:** o OpenCode não informa a própria. Herda a do provedor por trás.

### Antigravity 1.5.28 (`AcpAdapter`)

- **Chamada:** `agy acp --disable-telemetry`, ACP com `protocolVersion: 1`.
- **`initialize`:**
  - `authMethods`: `oauth-personal`, `oauth-business`, `gemini-api-key` e `agent-platform`;
  - `_meta.antigravity` (`tier`, `systemPrompt.append`, `autoReview`);
  - capacidades repetidas em camelCase e snake_case.
- **`session/new`:**
  - `sessionId` (UUID), `models`, `configOptions`;
  - `modes`: `default`, `accept-edits`, `auto` e `plan`;
  - `_meta.antigravity.tier` (nome do plano).
- **Notificações `session/update`:**

  | `sessionUpdate` | Conteúdo |
  |---|---|
  | `agent_message_chunk` | `content.text`, `messageId` |
  | `agent_thought_chunk` | raciocínio |
  | `tool_call` | `toolCallId`, `title`, `kind`, `name`, `args`, `rawInput`, `status` |
  | `tool_call_update` | `pending`, depois `in_progress`, depois `completed`, com `content` e `rawOutput` |
  | `usage_update` | `used` e `size` da janela de contexto |
  | `session_info_update` | `title` |
  | `available_commands_update` | lista de comandos |

  - O pedido `session/request_permission` traz as opções `allow` (`allow_once`) e `deny` (`reject_once`).
  - A resposta do `session/prompt` traz `stopReason` e `usage` (`inputTokens`, `outputTokens`, `cachedReadTokens`, `cachedWriteTokens`, `thoughtTokens`, `totalTokens`).
- **Cota:** `agy usage --json`, sem gastar cota. Traz grupos de modelos com janelas semanal e de 5 h: `remaining_fraction` e `reset_time`.
- **Login:** não há comando de status. `agy usage --json` com `status: "SUCCESS"`, ou um `session/new` sem erro, indica login.

## Resumo para o SRS

| CLI | Canal | Sessão | Tokens | Custo | Cota | Verificar login sem ler credencial |
|---|---|---|---|---|---|---|
| Claude 2.1.347 | `-p` stream-json | `--session-id` / `--resume` | sim | estimativa (preço de tabela) | **sim** (5 h e 7 dias, %) | `claude auth status --json` (sem custo) |
| Codex 0.175.0 | `app-server` JSON-RPC (experimental) | `thread/start` / `thread/resume` | sim | não | **sim** (primária e secundária, %) | `account/read` |
| OpenCode 2.0.5 | `acp` | `session/new` / `session/load` | não gravado | não | não (do provedor) | `opencode auth list` |
| Antigravity 1.5.28 | `acp` | `session/new` / `session/load` | sim | não | **sim** (`agy usage --json`) | `agy usage --json` |

- **D5 (cota em %)**: disponível nos três CLIs de assinatura, pela saída do próprio CLI. Basta "não disponível" para OpenCode e para CLIs com API key.
- **D6 (detectar login)**: nenhuma chamada de modelo é necessária. O Claude tem comando de status, e o texto da §8.2 ("senão, uma chamada mínima") pode sair.

## Decisão por CLI

| CLI | Decisão | Por quê |
|---|---|---|
| Claude Code | **seguir** | stream-json completo, com cota e login por comando. Fixar `--setting-sources` (ver S-03, risco 1) |
| Codex | **seguir** | o app-server cobre turno, aprovação, cota e login, e gera o próprio esquema. Risco: subcomando "experimental" |
| OpenCode | **seguir, condicionado a gravar um turno com provedor logado** | `initialize` e `session/new` estáveis; turno, uso, ferramenta e permissão do OpenCode ainda sem fixture |
| Antigravity | **seguir** (ACP) | ACP completo, com uso por turno e cota por comando. Uso via ACP permitido de forma expressa (parecer 2.5) |

Os parsers ficam em `oly-agents::cli`, longe dos clientes HTTP (`ModelProvider`, em `oly-providers`), como pede o ADR-09. `codex::thread_start_params(cwd, level)` liga a aprovação automática do Codex só com Landlock `Full` (ver S-03).

## Riscos e pendências

1. **`codex app-server` é experimental.** Comparar o esquema gerado a cada versão nova do catálogo e bloquear versões que quebrem o contrato (HUB-05).
2. **OpenCode sem turno gravado.** Gravar com um provedor logado: uso, ferramenta e permissão.
3. **Dados pessoais nas respostas** de `auth status`, `account/read` e `agy usage` (e-mail, organização, plano). O núcleo só deve ler o booleano e a cota, e passar o resto pela redação de segredos (ADR-08).
4. **Configuração do usuário entra nos eventos.** Codex e `agy` anunciam os servidores MCP, hooks, skills e plugins do usuário (no `agy`, centenas de comandos). Não registrar essas listas na auditoria nem na telemetria.
5. **`stream-json` sem `--verbose` não foi testado.** Manter `--verbose` no adaptador.
6. **Retentativas do Claude** (`system/api_retry`, até 10) ainda não entram no `AgentEvent`. Avaliar um evento "aguardando" para a interface.
7. **Fixtures valem por versão.** A cada versão nova do CLI, gravar de novo com `capture.py` numa conta Unix descartável (3 a 5 prompts curtos), rodar `fixture_privacy`, revisar à mão e manter as antigas enquanto a versão estiver no catálogo.
