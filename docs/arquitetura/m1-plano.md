# Plano técnico do M1: primeiro agente

| Campo | Valor |
|---|---|
| Status | Proposto |
| Data | 2026-12-16 |
| Dono | Arquitetura (titan-arquitetura) |
| Base | `04-ROADMAP-MVP.md` (M1), `01-PRD.md` (HUB-01, HUB-02, HUB-05, CUS-01, CUS-02), `02-SRS.md` (§2–§8, §11, §12.2), `docs/design/m1-primeiro-agente.md` (PR #21), `docs/seguranca/ameacas-m1.md`, spikes S-05 e S-06 |
| Contratos | PR `feat/m1-contracts`: `crates/oly-domain`, `crates/oly-providers/src/lib.rs`, `crates/oly-api/src/*`, `web/src/api/bindings.ts` |

O contrato vem antes do código. O PR de contratos declara todos os comandos e eventos do M1 com corpo `not_implemented`, os tipos compartilhados e o trait de provedor. Depois dele, três fatias andam em paralelo, cada uma no seu worktree, sem editar arquivo da outra. Mudança de contrato durante o build volta para um PR próprio de contrato (regra do time), e as fatias rebaseiam.

## 1. Fatias e dependências

```mermaid
flowchart LR
  C["PR de contratos<br/>(este)"] --> A["(a) dados<br/>gaia-dados"]
  C --> B1["(b1) oly-secrets"]
  C --> B2["(b2) oly-catalog"]
  C --> B3["(b3) oly-providers"]
  C --> I["(c) interface<br/>nova-frontend"]
  A --> B4["(b4) núcleo: runtime,<br/>comandos, hospedeiros"]
  B1 --> B4
  B2 --> B4
  B3 --> B4
  B4 --> E["integração + demo do M1<br/>argus, sage, sentinel"]
  I --> E
```

| Fatia | Dono | Branch | Crates/pastas | Começa | Bloqueia |
|---|---|---|---|---|---|
| (a) dados | `gaia-dados` | `feat/store-m1` | `crates/oly-store` | já | b4 |
| (b) núcleo | `kepler-backend` (b4 com `halley-dispositivos` na casca) | `feat/secrets-m1`, `feat/catalog-m1`, `feat/providers-m1`, `feat/core-m1` | `oly-secrets`, `oly-catalog`, `oly-providers`, `oly-core`, `oly-agents` (runtime), corpos em `oly-api`, `apps/*` | já (b1–b3); b4 depois de (a) PR 1 | integração |
| (c) interface | `nova-frontend` | `feat/web-m1` | `web/` menos `web/src/api/bindings.ts` (gerado) | já, contra o transporte simulado | integração |

Ordem dentro de (b): b1, b2 e b3 não dependem entre si e podem ir em PRs separados. O b4 junta tudo e precisa do primeiro PR de (a) (`Store::open/read/write` + migration). Estimativa: (a) ≈ 1 semana; (b) ≈ 3–4 semanas; (c) ≈ 3 semanas; integração e medição ≈ 1 semana.

### (a) Dados: `oly-store`

**Expõe** (assinatura combinada; os nomes dos repositórios podem mudar, os tipos de entrada e saída não sem avisar o b4):

```rust
pub struct Store; // Clone (Arc por dentro)
impl Store {
    /// Cria o diretório com 0700 (corrige se estiver mais aberto), cria o arquivo com 0600,
    /// faz o backup se houver migration pendente num banco existente, migra e sobe o escritor.
    pub fn open(dir: &Path) -> Result<Store, StoreError>;
    /// Executa no escritor único, numa transação.
    pub async fn write<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Transaction) -> rusqlite::Result<T> + Send + 'static) -> Result<T, StoreError>;
    /// Executa num leitor do pool (spawn_blocking).
    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static) -> Result<T, StoreError>;
}
```

Repositórios como funções sobre `&Connection`/`&Transaction`, em `oly_store::repo::{instance, secrets, providers, agents, threads, messages, tasks, usage}`: `instance::id`, `secrets::{insert, get, replace, delete, find_by_dedup_mac}`, `providers::{insert, get, list, set_status, delete}` (apaga o segredo na mesma transação), `agents::ensure_default`, `threads::{create, list_page, rename, delete}`, `messages::{insert, page}`, `tasks::{insert, set_status, fail_running_at_start}`, `usage::{insert, summary}`. Só SQL com parâmetros; o `group_by` do resumo vem do enum `UsageGroup` mapeado para colunas fixas (S-22).

**Migration `0001_m1`**: o DDL do SRS §5 para `instance_meta`, `settings`, `secrets`, `providers`, `catalog_state`, `projects`, `agents`, `threads`, `messages`, `tasks`, `usage_events`, com quatro mudanças (decisões D7–D9, D12): `threads.title TEXT` (renomear, L1); `secrets.dedup_mac TEXT` (detecção de chave duplicada sem decifrar, D12); índice `usage_by_at ON usage_events(at)` no lugar de `usage_by_day` (dia local, L7); `usage_daily`, `messages_fts` e `fx_rates` não entram no M1. As demais tabelas entram nas migrations dos marcos que as usam.

**Escritor e leitores** (ADR-04): uma thread dona da conexão de escrita recebe fechamentos por canal limitado e responde por oneshot; 2 a 4 leitores. PRAGMAs: `journal_mode=WAL`, `foreign_keys=ON`, `synchronous=NORMAL`, `busy_timeout=5000`.

**Backup antes de migrar** (RNF 7.3): só quando o banco já existe e há migration pendente; `VACUUM INTO data/backups/oly-<UTC>-v<de>.db` sobre um arquivo vazio pré-criado com 0600; mantém os 3 mais novos; se o backup falhar, não migra e `open` devolve erro.

**Corpo das mensagens** (`messages.body`, JSON): `{"v":1,"text":…,"reasoning_text"?:…,"turn"?:{…}}`, onde `turn` tem os campos do tipo `Turn` de `oly-api` (modelo, raciocínio, estado, erro, uso, cobrança, custo, versão de preço, duração). O custo de verdade continua em `usage_events`; a mensagem guarda o retrato para exibir.

**Testes:** migra do zero e reabre sem migrar; backup só em banco existente com migration pendente, mantém 3, falha de backup aborta; escritas concorrentes serializadas; permissões 0700/0600 no diretório, banco, `-wal`, `-shm` e backup (S-21, Linux); `usage::summary` corta o dia na meia-noite local (fuso −180 min) e soma os cinco baldes de tokens; `thread.delete` mantém `usage_events`; `group_by` desconhecido recusado.

**Cobre:** CUS-01 (registro), RNF 7.3 (backup), requisitos 21, 22 e 23 do modelo de ameaças.

### (b) Núcleo

**b1 `oly-secrets`** (ADR-08): a fonte da chave mestra é o enum `MasterKeySource` (já no PR de contratos), escolhido pelo hospedeiro na abertura:

| Fonte | Onde | Como |
|---|---|---|
| `OsKeyring` | desktop | `keyring` com o armazenamento de plataforma fixado no `Cargo.toml` (Credential Manager, Secret Service), nunca o mock em memória (req. 1) |
| `Password` | desktop Linux sem Secret Service | senha pedida a cada abertura, nunca guardada; chave por Argon2id `m=64 MiB, t=3, p=1` com sal por instância em `instance_meta` e verificador (AEAD de um valor fixo) para dizer "senha errada" sem tentar decifrar segredos (D-1, req. 3) |
| `File(path)` | servidor/headless | `OLY_MASTER_KEY_FILE`, arquivo injetado em tempo de execução por um gerenciador de segredos (Docker secret em `/run/secrets`); recusa arquivo legível por outros usuários |
| `Env` | servidor/headless, último recurso | `OLY_MASTER_KEY`, lido e apagado (`remove_var`) no `main`, **antes** de subir o runtime `tokio`, enquanto o processo tem uma thread só (no Rust 2024 o `remove_var` é `unsafe` por isso; `allow` local com comentário `SAFETY`); os filhos já nascem com `env_clear` no sandbox |

Exemplo de uso no servidor com o CriptEnv: `criptenv run -e <env> -p <id> -- oly-server` (padrão do Jean com Docker secrets). O código não depende do CriptEnv: qualquer gerenciador que entregue o arquivo ou a variável serve. No M1 só `OsKeyring` e `Password` precisam funcionar; `File` e `Env` ficam definidos no contrato e implementados no M7 se não couberem. Estado `Ready | Locked | KeyLost` (cofre trancado nunca gera chave nova; `NoEntry` com segredos gravados vira `key_lost`, req. 2); envelope XChaCha20-Poly1305 com chave por HKDF e AAD `v1 ‖ instance_id ‖ secret_id ‖ kind ‖ key_version ‖ bound_origin` (req. 4, 5); `secrecy`/`zeroize`, sem `Debug`/`Display`/`Serialize` nos tipos de segredo (req. 6); `Redactor` (Aho-Corasick sobre valores carregados + formas base64, URL e JSON + padrões conhecidos), com camada de `tracing`, *panic hook* e um redator com estado para os deltas (guarda o rabo de até `max_len − 1` caracteres até o próximo lote ou o fim do turno) (req. 8). **Teste canário** no CI: uma chave falsa passa por log, erro IPC, evento, banco e export e não aparece em nenhum (req. 10, critério de saída do M1). Sem chave de recuperação no M1 (D-5): perdeu a chave mestra, o provedor fica `key_lost` e o usuário cola a chave de novo; nada é apagado sem confirmação.

**b2 `oly-catalog`**: formato e verificação na seção 5; `price(vendor, model)`, `model_meta` (rótulo, janela, níveis de raciocínio e como cada nível vai no fio), `terms(vendor, case)` e `cost_musd(usage, price) -> Option<u64>` com `checked_mul` (estouro vira `None` e o erro `cost_unavailable`, req. 18).

**b3 `oly-providers`**: implementa `ModelProvider` (seção 4) para três formatos de fio, com `reqwest` + `rustls`, raízes do SO, TLS ≥ 1.2, `redirect::Policy::none()`, `without_url()` nos erros (req. 9, 11, 14); `BaseUrl` validada (só `https`, ou `http` em loopback e IPs privados com aviso, D-3, sem *userinfo*, *query* nem fragmento, link-local recusado; resolvedor contra *rebinding*, req. 12); descoberta local (seção 6). Testes contra um servidor HTTP local com respostas SSE gravadas e saneadas por fornecedor (`crates/oly-providers/tests/fixtures/<vendor>/`), cobrindo deltas, uso, cada `ProviderErrorKind`, timeout de primeiro byte e de ociosidade, retry só antes do primeiro byte, nenhum redirecionamento seguido.

**Regra de dependência (SRS §4):** hospedeiros → `oly-api` → `oly-core` → `oly-domain`. O núcleo nunca depende de `oly-api`: `ApiError`, `CoreEvent`, `EventData`, `EventSink` e `VaultStatus` moram em `oly-domain` (com `specta` onde a interface precisa) e o `oly-api` só os reexporta. A aresta `oly-api → oly-core` já está declarada no PR de contratos, então um `oly-core → oly-api` futuro é erro de ciclo do Cargo.

**Cofre na interface (b1 + b4):** comandos `vault.status`, `vault.unlock {password}` e `vault.set_password {password}`, e o evento `vault.status`. Estados (`VaultState`): `unlocked`; `locked` (modo senha, espera `vault.unlock`); `needs_password` (desktop sem Secret Service e sem senha ainda: `vault.set_password` cria a chave; mínimo de 12 caracteres, senão `weak_password`); `keyring_unavailable` (cofre do SO não respondeu: tentar de novo, nunca gerar chave nova); `key_lost`. Senha errada: `wrong_password` com `params.retry_after_seconds`, espera que dobra a cada erro (1 s, 2 s, 4 s… teto 60 s), contada no núcleo. Durante a espera, `vault.unlock` recusa na hora com `retry_after_seconds`, sem `sleep` e sem rodar o Argon2; o Argon2id (`m=64 MiB, t=3`) roda em `spawn_blocking`, um pedido por vez, nunca num worker do runtime. Com o cofre fora de `unlocked`, comandos que precisam de segredo devolvem `vault_locked`.

**b4 núcleo e hospedeiros**: `oly-core::Core::start(config)` abre o store, o cofre, o catálogo e o `EventHub`; o `CallContext` ganha `core: Arc<Core>` (o macro passa a pedir `tauri::State<Arc<Core>>` e o servidor guarda o `Core` no estado do axum; os bindings não mudam). Corpos dos comandos de `oly-api`; runtime do turno em `oly-agents::native` (histórico inteiro da conversa, só texto, sem compactação no M1); agente padrão criado no primeiro `start`; tarefas `running` na abertura viram `failed` com `interrupted`. Casca: confirmação nativa para comandos ★ (`provider.remove`) e `app.open_external` (plugin de diálogo e *opener* do Tauri; no servidor, `confirmation_unavailable` até o M7); o `app.open_external` aceita só `http`/`https`, recusa *userinfo* e mostra na confirmação o host em punycode (contra domínios parecidos em Unicode); CSP da SRS §11.2 + `base-uri 'none'; form-action 'none'` + `freezePrototype` com teste (req. 20), `umask(077)` e `PR_SET_DUMPABLE=0` no início do processo (req. 21, 25), passo de CI que falha se `oly-desktop` depender de `axum` (req. 22), validação de argumentos (chave 8–512 ASCII imprimíveis sem espaço, `label` ≤ 100, req. 19).

**Testes b4:** `chat.send` → `task.stream` em lotes → `task.updated(done)` → `usage.recorded` com custo, contra um `ModelProvider` falso; cancelamento no meio grava o parcial e o uso informado; trocar de modelo no meio mantém o histórico; local com custo 0; metered sem preço com custo `None`; os dois transportes entregam os mesmos eventos (Tauri com `MockRuntime`, WS com `tokio-tungstenite`).

**Cobre:** HUB-01, HUB-02, HUB-05 (troca por mensagem), CUS-01, CUS-02 (núcleo); requisitos 1–6, 8–20, 22, 25.

### (c) Interface

Telas do `docs/design/m1-primeiro-agente.md` (casca, primeira abertura, provedores, adicionar chave, locais, remover, conversa, custos, configurações mínimas) contra `web/src/api/bindings.ts`. Para não esperar o núcleo: um `MockTransport implements Transport` (em `web/src/api/mock.ts`, ligado por `VITE_MOCK_CORE=1` e usado nos testes) que responde aos comandos e emite `CoreEvent` com o mesmo formato, inclusive lotes de streaming a cada 16–33 ms.

Regras do contrato para a interface:
- chamar `appSubscribe` na abertura com as famílias `task.stream`, `task.updated`, `usage.recorded`, `provider.status`, `vault.status`; chamar de novo é seguro (a nova assinatura substitui a anterior da mesma janela ou conexão, então o StrictMode do React e a reconexão não duplicam deltas);
- lacuna de `seq` num tópico: recarregar pelo comando correspondente (`provider.list`, `usage.summary`); **no meio de um turno** (`task.stream:<id>`), parar de aplicar deltas daquela tarefa, mostrar "recebendo…", esperar o `task.updated` dela e então recarregar `chat.history`;
- deltas de cada tarefa num buffer fora do React; um `requestAnimationFrame` aplica o buffer, então no máximo uma renderização por quadro;
- modelo da conversa nova = `last_model` da primeira conversa de `thread.list` (decisão do Atlas: modelo por conversa no M1);
- custo sempre em USD no M1, com `prices_as_of` ao lado; `billing = local` mostra "Grátis (local)"; `metered` sem custo mostra "sem preço" e não soma zero;
- Markdown sem HTML, `urlTransform` com lista de esquemas, imagens do modelo não carregadas, links só por `appOpenExternal` (req. 16);
- tema e idioma ficam no `localStorage` da interface (sem `settings.*` no M1); fontes do sistema.

**Tela que falta no design: cofre.** Mesma linguagem visual (tokens e componentes do design, cor de destaque azul-petróleo). Aparece no lugar da casca enquanto `vault.status` não for `unlocked`:
- `needs_password`: título "Proteja suas chaves com uma senha", texto curto explicando que o sistema não tem chaveiro e que a senha será pedida a cada abertura e não pode ser recuperada (sem ela, as API keys são cadastradas de novo); dois campos (senha e confirmação, mínimo 12, medidor simples), botão "Criar senha"; `weak_password` embaixo do campo, `role="alert"`.
- `locked`: "Digite a senha do Optimuslyss", um campo, botão "Destrancar"; `wrong_password` mostra "Senha errada. Tente de novo em {{seconds}} s." e desabilita o botão pelo tempo; link "Esqueci a senha" explica o recadastro das chaves (nada é apagado sem confirmação).
- `keyring_unavailable`: "O cofre do sistema não respondeu", com a dica de desbloquear o GNOME Keyring/KWallet (Linux) ou conferir o Gerenciador de Credenciais (Windows) e botão "Tentar de novo" (`vault.status`).
- `key_lost`: faixa na tela de Provedores, não bloqueante: "A chave mestra sumiu do cofre do sistema. As conversas e o histórico continuam; cole de novo a chave de cada provedor." Cada provedor `key_lost` tem "Colar a chave de novo", que abre o diálogo de adicionar com `provider_id` preenchido (vendor e URL travados).
- Campos de senha com `autocomplete="new-password"`/`"current-password"`, foco inicial no campo, Enter envia; o valor sai do estado do React logo depois do envio.

**Testes:** Vitest com o transporte simulado; E2E (Playwright) e acessibilidade da lista da seção 16 do design; o teste de bindings sem campo de segredo já está no PR de contratos; uma medição em modo dev do atraso delta → pintura (`performance.now()` contra `CoreEvent.at`) para a meta p95 ≤ 100 ms.

**Cobre:** telas de HUB-01, HUB-02, HUB-05, CUS-02; requisito 16; acessibilidade WCAG 2.1 AA.

## 2. Comandos do M1 (§7.2, no PR de contratos)

| Comando | Params → resultado | Notas |
|---|---|---|
| `app.hello` | `HelloParams` → `Hello` | do M0 |
| `app.subscribe` (stream) | `SubscribeParams` → `Subscription` | seção 3 |
| `app.open_external` | `OpenExternalParams` → `Empty` | novo; confirmação nativa |
| `catalog.status` | `Empty` → `CatalogStatus` | `catalog.refresh` fica fora (D4) |
| `provider.list` | `Empty` → `ProviderList` | |
| `provider.add_api_key` | `AddApiKeyParams` → `Provider` | testa com a lista de modelos; salva só se der certo; com `provider_id`, recola a chave daquele provedor mantendo a origem (`key_lost`, rotação) |
| `provider.detect_local` | `DetectLocalParams` → `ProviderList` | seção 6 |
| `provider.test` | `ProviderRef` → `Provider` | novo (L6); também confirma um local `detected` |
| `provider.remove` ★ | `ProviderRef` → `Empty` | apaga provedor e segredo; uso fica |
| `model.list` | `ProviderRef` → `ModelList` | lista ao vivo + catálogo |
| `chat.send` | `ChatSendParams` → `ChatSent` | `model` obrigatório (D1) |
| `chat.history` | `ChatHistoryParams` → `MessagePage` | mensagem com `Turn` (L3) |
| `thread.list` / `thread.rename` / `thread.delete` | → `ThreadPage` / `Empty` / `Empty` | novos (L1); nome `thread.*`, não `chat.threads` |
| `task.cancel` | `TaskRef` → `Empty` | |
| `usage.summary` | `UsageSummaryParams` → `UsageSummary` | `utc_offset_minutes` (L7) |
| `vault.status` / `vault.unlock` / `vault.set_password` | `Empty` / `VaultPasswordParams` → `VaultStatus` | novos (D-1) |

Mudanças em relação ao SRS §7.2, todas aditivas: `provider.test`, `thread.*`, `app.open_external`, `vault.*`. `app.unsubscribe` e o `since` do `app.subscribe` ficam para o M7 (reconexão do WebSocket).

## 3. Canal de eventos nos dois transportes

O S-06 só tinha pedido e resposta. O contrato agora tem um grupo `streams` no `catalog!`:

- **Comando de stream:** `app.subscribe {topics}`. No Tauri o macro gera o comando com um segundo argumento `on_event: tauri::ipc::Channel<CoreEvent>` (`onEvent` no JS) e monta `CallContext::with_events(EventSink)` sobre ele. No WebSocket todo pedido recebe o `EventSink` da conexão, que vira notificação `{"jsonrpc":"2.0","method":"event","params":CoreEvent}` (SRS §7.5). O `Transport` do TS ganhou `stream()`: o Tauri cria um `Channel`, o WebSocket registra o ouvinte das notificações.
- **Envelope:** `CoreEvent {topic, seq, at, data}`; `data` é um enum marcado por `kind` (`task_stream`, `task_updated`, `usage_recorded`, `provider_status`). Tópicos: `task.stream:<task_id>`, `task.updated`, `usage.recorded`, `provider.status`. A assinatura é por família (`task.stream` casa com `task.stream:*`), então a interface assina uma vez na abertura e não há corrida entre `chat.send` e a assinatura.
- **`seq`:** por tópico, `u32`. Lacuna = eventos perdidos → recarregar pelo comando (SRS §7.3).
- **Pressão:** `EventSink::send` nunca bloqueia. No WebSocket a fila é de 256 mensagens por conexão; cheia, o evento é descartado (vira lacuna de `seq`); conexão fechada devolve `false` e o hub tira o assinante.
- **Uma assinatura por janela ou conexão:** todo `EventSink` tem uma chave, `tauri:<rótulo da webview>` (o macro lê o rótulo do `Webview` do comando) ou `ws:<id da conexão>`. O hub guarda no máximo uma assinatura por chave; um `app.subscribe` novo com a mesma chave **substitui** a anterior. Assim o StrictMode do React, uma recarga da webview e uma reconexão não duplicam eventos.
- **Assinante morto depois de recarregar a webview:** o `Channel::send` do Tauri não falha quando a página antiga some (ele só agenda um *eval* na webview), então o hub não pode contar com isso. Duas defesas: a página nova assina de novo com a mesma chave e substitui a velha; e o hospedeiro registra `Builder::on_page_load` e, em `PageLoadEvent::Started`, chama `hub.unsubscribe("tauri:<rótulo>")`, para não mandar deltas a uma página que nunca assinou de novo. No WebSocket a desconexão fecha a fila e o próximo `send` devolve `false`.
- **Hub (b4):** `EventHub` no `oly-core` com um mapa `chave → (famílias, EventSink)` e o contador de `seq` por tópico; publica para quem casa e remove quem devolve `false`. **Testes:** assinar duas vezes com a mesma chave entrega cada evento uma vez, só ao segundo *sink*; chaves diferentes recebem cada uma; `unsubscribe(chave)` para a entrega; *sink* que devolve `false` some do mapa; no desktop, com `MockRuntime`, disparar o `on_page_load` da janela `main` remove `tauri:main`. O PR de contratos já testa que a chave do WebSocket é estável numa conexão e diferente entre conexões.
- **Lotes (meta §12.2, p95 ≤ 100 ms, lote 16–33 ms):** um agrupador por tarefa no runtime. O primeiro delta de um lote abre uma janela de 16 ms; o lote sai no fim da janela, ou antes se passar de 8 KiB, e sempre antes do `task.updated` final. Deltas seguidos do mesmo `kind` se juntam. `at` do lote = hora em que chegou o primeiro delta dele, para medir delta → pintura. O redator com estado roda no lote antes do envio. Na interface, um quadro de animação aplica o que chegou.
- **Cancelamento:** cancelar uma **chamada** é largar o *future*: o WebSocket aborta as tarefas da conexão ao desconectar (S-06) e todo comando tem tempo máximo (teste de chave: 15 s). O **turno** não fica preso à chamada: `chat.send` responde na hora e o turno roda numa tarefa própria com um `CancellationToken` (`tokio-util`); `task.cancel` dispara o token, o runtime larga o stream do provedor (o que fecha a conexão HTTP), grava o parcial e emite `task.updated(cancelled)` e `usage.recorded` com o último uso que o provedor informou. Recarregar a webview não cancela o turno. Por isso o `CallContext` não carrega token no M1 (D3).

## 4. Trait de provedor

Contrato em `crates/oly-providers/src/lib.rs`: `ModelProvider { list_models(), stream(TurnRequest) }`, eventos `TextDelta | ReasoningDelta | Usage | Finish`, erro `ProviderError {kind, status, detail, retry_after_ms}`. `list_models` é o teste da chave (gratuito nos cinco fornecedores; o S-11 vale para a URL). `detail` é texto do fornecedor e passa pelo redator antes de qualquer saída; o `Display` não o mostra.

**Formatos de fio (ADR-09):** Anthropic Messages (`/v1/messages` com `stream: true`); OpenAI-compatível (`/v1/chat/completions` com `stream: true` e `stream_options.include_usage`) para OpenAI, OpenRouter, Ollama, LM Studio e `openai_compat`; Gemini (`streamGenerateContent?alt=sse`, chave só no header `x-goog-api-key`). A Responses API da OpenAI fica fora do M1: com Chat Completions a OpenAI não devolve texto de raciocínio, só a contagem (D10).

**Tempos e retry** (S-14):

| Item | Valor |
|---|---|
| conexão | 10 s |
| primeiro byte | 120 s (modelos de raciocínio demoram para começar) |
| ociosidade entre eventos | 60 s |
| lista de modelos / teste | 15 s no total |
| corpo de erro lido | até 64 KiB, campos extraídos e cortados em 300 caracteres |
| retry | até 3 tentativas, só antes do primeiro byte, só `retryable()`; espera 0,5 s × 2ⁿ com *jitter*, teto 8 s; `Retry-After` respeitado até 30 s |
| `max_tokens` | sempre enviado: o do catálogo para o modelo, senão 8.192 |

**Uso normalizado** (`TokenUsage`, baldes disjuntos; custo = soma): `input` = entrada fora do cache; `cache_read`/`cache_write` = entrada lida/gravada no cache; `output` = toda saída cobrada, **com** raciocínio; `reasoning` = parte de `output` (informativa, não soma de novo).

| Fornecedor | input | cache_read | cache_write | output | reasoning |
|---|---|---|---|---|---|
| Anthropic | `input_tokens` (já exclui cache) | `cache_read_input_tokens` | `cache_creation_input_tokens` | `output_tokens` (inclui raciocínio) | `min(output_tokens_details.thinking_tokens, output_tokens)`, só informativo; 0 se ausente |
| OpenAI/compat | `prompt_tokens − cached_tokens − cache_write_tokens` | `prompt_tokens_details.cached_tokens` | `prompt_tokens_details.cache_write_tokens` (a OpenAI cobra a escrita de cache; 0 se ausente) | `completion_tokens` | `completion_tokens_details.reasoning_tokens` |
| Gemini | `promptTokenCount − cachedContentTokenCount` | `cachedContentTokenCount` | 0 | `candidatesTokenCount + thoughtsTokenCount` | `thoughtsTokenCount` |
| Ollama/LM Studio | como OpenAI, quando informam | 0 | 0 | idem | idem |

Os nomes de campo são conferidos contra as fixtures gravadas no b3; o que divergir muda a tabela aqui, não o tipo.

**Raciocínio (HUB-05):** o `ReasoningEffort` (`off/low/medium/high`) não é traduzido no código por fornecedor. O catálogo declara, por modelo, os níveis aceitos e o que cada um vira no fio (por exemplo, nos Claude atuais `thinking: {type: "adaptive", display: "summarized"}` + `output_config.effort`; em modelos que não desligam o raciocínio, `off` simplesmente não está na lista; OpenAI `reasoning_effort`; Gemini `thinkingConfig`). Motivo: as APIs mudaram isso várias vezes em 2025–2026 (o `budget_tokens` da Anthropic hoje dá 400 em vários modelos), e o catálogo atualiza sem nova versão (D11). `ReasoningDelta` sai de `thinking_delta` (Anthropic, só com `display: "summarized"`), das partes `thought` do Gemini e do campo de raciocínio do OpenRouter/Ollama quando vier; sem raciocínio visível, a interface não mostra o bloco (L5).

**Erros → `ApiError.code`** (adota a tabela da seção 9 do design, L9):

| Origem | `code` | `retryable` |
|---|---|---|
| `Auth` | `invalid_api_key` | não |
| `Forbidden` | `permission_denied` | não |
| `InsufficientQuota` | `insufficient_quota` | não |
| `RateLimited` | `rate_limited` (`params.seconds`) | sim |
| `Network` (antes do 1º byte) | `network_unreachable`; em local, `local_unreachable` | sim |
| `Timeout` | `timeout` | sim |
| `Tls` | `tls_error` | não |
| `Overloaded`, `Server` | `provider_unavailable` (`params.status`) | sim |
| `NotFound` | `model_not_found` (ou `not_openai_compatible` ao adicionar) | não |
| `ContextTooLong` | `context_length_exceeded` | não |
| `InvalidRequest` | `invalid_request` | não |
| `Protocol` | `not_openai_compatible` ao adicionar; senão `provider_protocol` | não |
| `Network`/`Timeout` depois do 1º byte | `stream_interrupted` (parcial mantido) | sim |
| `Finish(ContentFilter)` | `content_blocked` (tarefa `failed`) | não |
| validação | `invalid_params`, `invalid_base_url`, `duplicate_provider`, `local_no_models` | não |
| cofre | `vault_locked` (trancado), `wrong_password`, `key_lost`, `vault_wrong_state` (comando fora do estado do cofre, ex.: `vault.set_password` sem `needs_password`), `source_unsupported` (fonte da chave mestra ainda não implementada: `File`/`Env` no M1) | sim / não |
| catálogo e custo | `catalog_signature_invalid`, `cost_unavailable` | não |
| conversa | `thread_busy`, `interrupted` | não |
| genérico | `internal` (o design chama de `unknown`; fica `internal`, que já existe) | não |

`params` nunca leva segredo nem URL completa: só `vendor`, `host`, `status`, `seconds`, `model`, `window`, `label`.

## 5. Catálogo assinado no M1 (HUB-05, §8.4)

- **Formato:** `crates/oly-catalog/catalog/catalog.json` (fonte no repositório; fica dentro do crate, não no `catalog/` da raiz que o SRS §4 desenha, para o `include_bytes!` e o `build.rs` ficarem no próprio crate) com `schema: 1`, `seq` (inteiro monotônico), `version` (`2026.12.16-1`), `published_at` e as seções `vendors` (`console_url`, L8), `models` (por vendor: id, rótulo, janela, `max_output`, níveis de raciocínio e o mapeamento no fio, preço em micro-USD por milhão de tokens com fonte e data) e `terms` (formato do §8.4). As seções de CLI entram no M3.
- **Assinatura:** minisign (Ed25519) sobre os **bytes** do arquivo, `catalog.json.minisig`, verificada com `minisign-verify` (MIT) **antes** do `serde_json`; o comentário confiável carrega `seq` e `published_at`, que precisam bater com o JSON (req. 18).
- **Chave pública:** constante no binário (`crates/oly-catalog/keys/`), duas chaves (atual e reserva) para rotação. A privada fica com o Jean, fora do CI, cifrada com senha, com a reserva já gerada; o CI só tem as públicas (D-4, aceita pelo Jean). O Jean assina o `catalog.json` embutido antes de cada release que mude preços.
- **Cópia embutida:** `include_bytes!` do `catalog.json` e da assinatura no `oly-catalog`, verificada na carga como qualquer outra; o CI verifica a assinatura da cópia embutida. É a base e o piso de `seq`; o piso de um catálogo guardado também é o maior `seq` já aplicado (persistido à parte).
- **Até a assinatura de produção (M1):** sem `catalog.json.minisig` commitado, o `build.rs` assina com uma chave descartável, válida só para a cópia embutida (nunca para catálogo baixado). Build `release` nesse estado falha, salvo com `OLY_CATALOG_DEV=1` (usado no `desktop-build` até o Jean assinar). Detalhes em `crates/oly-catalog/keys/README.md`.
- **Sem catálogo válido:** nunca fica sem catálogo. Ordem: o último baixado válido em `catalog_state` (verificado de novo a cada carga), senão o embutido. Um embutido que não verifica é erro de build (teste no CI), não estado de execução.
- **Busca na rede fica fora do M1** (D4): `catalog.refresh`, o interruptor "uma vez por dia" e a linha na política de privacidade entram no M2. No M1 a tela de configurações mostra só `catalog.status` e o aviso de catálogo com mais de 30 dias.
- **Preços:** só do catálogo; `0 ≤ preço ≤ teto`; a conta usa `checked_mul` em micro-USD; o `price_version` (= `version` do catálogo) vai em cada `usage_event`. Faixas por tamanho de prompt (Gemini e outros acima de 200 mil tokens) ficam fora do M1: o custo usa a faixa base e pode sair abaixo do real em prompts enormes (risco aceito, anotado no painel).

## 6. Descoberta do Ollama e do LM Studio (HUB-02)

- Automática só em `127.0.0.1` e `[::1]`, literais (sem resolver `localhost`), portas 11434 (Ollama, `GET /api/version` e `/api/tags`) e 1234 (LM Studio, `GET /v1/models`); nunca varre a LAN; 1,5 s por sonda, em paralelo.
- Quando: ao abrir o app, ao entrar em Provedores e em "Procurar de novo" (L10). Sem sondagem periódica. Um turno que falha com `local_unreachable` publica `provider.status`.
- Endereço manual (`DetectLocalParams.endpoint`) segue as regras da `BaseUrl`.
- Nenhuma chave em provedor local; `billing = local`, preço zero.
- Confirmação (S-16) **só quando o dono do socket não é o mesmo usuário ou não dá para saber**: no Linux o núcleo confere o UID em `/proc/net/tcp{,6}`; igual → `connected` direto, como pede o design; diferente → `detected` com "serviço de outro usuário", e `provider.test` confirma. No Windows o UID não é conferido no M1, então todo local detectado entra como `detected` e pede uma confirmação (D6).

## 7. Requisitos do modelo de ameaças por fatia

| Fatia | Requisitos (`docs/seguranca/ameacas-m1.md` §3) |
|---|---|
| (a) dados | 21 (permissões do banco, WAL, SHM, backup), 22 (só parâmetros, `group_by` fechado), 23 |
| (b1) secrets | 1, 2, 3 (com `vault.*`), 4, 5, 6, 8, 10 |
| (b2) catalog | 18 |
| (b3) providers | 9, 11, 12, 14, 15, 17 |
| (b4) núcleo/casca | 7 (export: não há export no M1; o teste canário cobre o que existir), 13 (D2), 19, 20, 22, 24 (política de privacidade: só no que o M1 envia; sem cotação), 25 |
| (c) interface | 16 |
| contratos (feito) | 19 em parte: capabilities iguais ao catálogo (teste de igualdade), comandos novos negados fora da janela `main`, bindings sem campo de segredo |

## 8. Decisões tomadas onde o SRS era ambíguo

| # | Decisão | Por quê |
|---|---|---|
| D1 | Modelo por conversa no M1: `chat.send.model` é obrigatório; padrão da conversa nova = último usado. O núcleo cria um agente padrão invisível para satisfazer `tasks.agent_id` | Decisão do Atlas; agentes entram no M2 sem mudar `chat.send` (o campo fica opcional e cai no modelo do agente) |
| D2 | Trocar a URL base exige colar a chave de novo; não há `provider.update` no M1 | Chave ligada à origem por criptografia (S-12, D-2 do modelo de ameaças) |
| D3 | `CallContext` sem token de cancelamento; turno cancelado por `task.cancel` | A chamada já é cancelável largando o *future*; o turno vive além da chamada |
| D4 | Catálogo só embutido no M1; busca na rede no M2 | Precisa do interruptor, da política de privacidade e da custódia da chave privada |
| D5 | Custo só em USD no M1; sem `fx_rates` | Decisão do Atlas: câmbio exigiria mais uma saída de rede |
| D6 | Local na mesma conta de usuário (Linux) entra conectado sem confirmação; outro UID ou Windows pedem uma confirmação. **Aceita pelo Atlas e pelo Jean** | Concilia o design ("nenhuma ação necessária") com a S-16; segurança vence onde não dá para verificar |
| D7 | `threads.title` na migration do M1 | Renomear conversa (L1); a migration ainda não existe em lugar nenhum |
| D8 | Dias do painel no fuso local da interface (`utc_offset_minutes`); índice por `at` em vez de `substr(at,1,10)` | O dia UTC corta às 21 h no Brasil; horário de verão não existe hoje no Brasil, o erro em outros fusos é de 1 h por ano |
| D9 | Sem `usage_daily` no M1; o resumo consulta `usage_events` | Volume de um usuário por 13 meses cabe; a agregação volta com a retenção (M6) já com os cinco baldes |
| D10 | OpenAI pela Chat Completions no M1 | Um formato para todos os compatíveis; raciocínio da OpenAI só como contagem |
| D11 | Mapeamento de raciocínio por modelo no catálogo | As APIs mudam isso com frequência; atualizar sem release |
| D12 | Duplicata de chave (L11): `secrets.dedup_mac` = HMAC-SHA256 da chave com uma subchave da chave mestra (HKDF, rótulo `dedup-v1`) e a origem; ao adicionar, compara o MAC, sem decifrar nada. Com `key_lost` a chave mestra é outra, os MACs antigos não batem e não há falso positivo; recolar com `provider_id` regrava o MAC | Não depende de abrir uma chave perdida; o MAC não revela a chave sem a chave mestra |
| D13 | Totais em `u64` no Rust e `number` no TS (`specta(type = u32)`), exatos até 2^53 | O specta proíbe `u64`; nenhum total de uma instância chega perto |
| D14 | `ContentFilter` encerra o turno como `failed` com `content_blocked` | O design trata como erro com ação "Trocar modelo" |
| D15 | Tema e idioma no `localStorage` da interface; sem `settings.*` no M1 | Preferência de exibição; a moeda saiu (D5) |

## 9. Fora do M1

Busca do catálogo na rede e `catalog.refresh` (M2); conversão de moeda e `fx_rates`; `app.unsubscribe` e `since` (M7); ferramentas do agente, permissões e `tool_call`/`tool_result` no stream (M2); estúdio de agentes e `agent.*` (M2); compactação de contexto (M2); anexos e referências da biblioteca no `chat.send` (M4); busca nas conversas (`messages_fts`); faixas de preço por tamanho de prompt; Responses API da OpenAI; CLIs por assinatura (M3); OAuth (pós-MVP); rotação da chave mestra pela interface (o formato já entra); modo servidor ligado (M7); orçamentos e alertas (M6).

| D16 | Custo de um turno: soma exata de `tokens × preço` (preço em µUSD por milhão, `3_000_000` = US$ 3/Mtok) nos quatro baldes cobrados (`input`, `output`, `cache_read`, `cache_write`; `reasoning` já está em `output` e não soma), dividida por 1.000.000 uma vez, arredondada para cima a partir de meio | Arredondar por balde somaria erro; uma regra só para todos |

## 10. Decisões do Jean já aplicadas (2026-12-16)

Aplicadas: D-1 (cofre do SO no desktop; senha a cada abertura sem Secret Service; servidor com a chave injetada por gerenciador de segredos), D-2 (trocar URL base pede a chave de novo), D-3 (`http` só em loopback e IPs privados, com aviso; internet sempre `https`), D-4 (chave privada do catálogo com o Jean, reserva gerada, CI só com a pública), D-5 (sem chave de recuperação no M1), cor de destaque azul-petróleo (design).

D6 aceita. Nenhuma pergunta aberta para o M1.

## 11. Riscos

- **Mudança de contrato no meio do build:** o PR de contratos tenta cobrir as lacunas do design; o que faltar volta como PR de contrato próprio, e as três fatias rebaseiam.
- **Nomes de campo de uso e de raciocínio** podem ter mudado nas APIs; as fixtures do b3 decidem e a tabela da seção 4 se ajusta.
- **Memória ociosa:** o M1 traz `reqwest`, `rustls` e o runtime de streaming para o processo; a folga do S-02 é de ~40–100 MiB. Medir com `scripts/measure-rss.sh` no fim do b4, não só no fim do marco.
- **Lotes e o redator com estado** somam latência; medir delta → pintura no WebKitGTK antes de fechar o b4.
- **Cancelamento:** o uso de um turno cancelado é o último que o provedor informou; na OpenAI ele só chega no fim, então um turno cancelado registra tokens de saída por baixo (custo estimado para menos). Anotado no painel como "parcial".
