# Spike S-06: um comando, dois transportes, o mesmo tipo

## Pergunta
Dá para definir um comando uma vez no `oly-api` e servi-lo pelo IPC do Tauri (com capabilities por nome) e pelo WebSocket JSON-RPC do servidor, com o mesmo tipo TypeScript gerado por `specta`? (SRS §15, ADR-03)

Critério de saída: um comando de ponta a ponta no Tauri e no WebSocket, mesmo tipo.

## O que foi construído
- **Catálogo em `crates/oly-api`** (`src/lib.rs`): um macro declarativo `catalog!` recebe a lista `"app.hello" => app_hello(HelloParams) -> Hello;`. Dessa única lista saem:
  - `COMMANDS`: nome JSON-RPC, nome do comando Tauri, nomes dos tipos;
  - `dispatch(ctx, method, params)`: o roteador JSON-RPC usado pelo servidor;
  - `types()`: os tipos `specta` para o gerador;
  - `oly_api::tauri_commands!()`: macro exportado que, **expandido no crate do hospedeiro**, gera um `#[tauri::command]` por comando e `invoke_handler()`.
- **Comando de exemplo:** `app.hello` (`{protocol_version, client}` → `{name, version, protocol_version}`), forma reduzida do `app.hello` do SRS §7.2; recusa versão de protocolo mais nova com `protocol_unsupported`. Erros seguem o formato do §7.1 (`ApiError {code, message_key, params, retryable}`).
- **Desktop (`apps/desktop`):** casca Tauri v2 2.13. `build.rs` lê `oly_api::COMMANDS` e gera as permissões `allow-<comando>`/`deny-<comando>` (`tauri_build::AppManifest::commands`). `capabilities/main.json` libera `allow-app-hello` só para a janela `main`.
- **Servidor (`apps/server`):** axum 0.8, `GET /rpc` com WebSocket, JSON-RPC 2.0; o erro leva o `ApiError` em `error.data` (códigos -32700 para JSON inválido, -32600 para requisição inválida, -32601, -32602, -32000). Cada requisição roda numa tarefa própria e as respostas saem por um único canal de escrita, que os eventos vão reusar. A tarefa reserva a vaga da resposta antes de começar: no máximo 32 rodando ou esperando escrita por conexão; acima disso a requisição recebe na hora o erro `busy` (-32000, `retryable`). O socket continua sendo lido mesmo cheio, então a desconexão é percebida e aborta as tarefas em andamento (`JoinSet`). Escuta em `127.0.0.1:7878` (`OLY_SERVER_ADDR`); endereço fora do loopback dá erro até o M7 trazer autenticação.
- **Token de desenvolvimento (M1, depois do b4):** com o núcleo real atrás do socket, o `oly-server` só sobe em build de debug (o M1 não empacota o servidor, S-20) e exige um token. Na inicialização ele gera 128 bits aleatórios, imprime o token uma vez e grava em `<dir de dados>/server-token` (0600), para o dev server da interface ler. O cliente oferece dois subprotocolos, `Sec-WebSocket-Protocol: oly.v1, oly.token.<token>`; o servidor compara o token em tempo constante e responde escolhendo `oly.v1`. Sem token válido o upgrade dá 401, venha ou não `Origin`. Token na URL não vale (iria para logs e histórico). A sessão de verdade (SRV-01) substitui isso no M7.
- **Checagem de `Origin` (CSWSH):** o navegador não aplica CORS a WebSocket, então o upgrade é recusado (403) quando o `Origin` vem e não está na lista: a origem do próprio servidor (`http://127.0.0.1:<porta>`, `http://localhost:<porta>`) e, só em build de debug, a do Vite em dev (`http://localhost:5173`, `http://127.0.0.1:5173`). `OLY_SERVER_ALLOWED_ORIGINS` (lista separada por vírgula) substitui o padrão. Sem `Origin` (cliente que não é navegador) a conexão é aceita: esse cliente já alcança a porta em loopback; a autenticação chega no M7 (SRV-01).
- **Contexto da chamada:** todo comando recebe `&CallContext` do hospedeiro (vazio por enquanto; vai levar transporte, sessão/principal, instância, cancelamento e o canal de eventos).
- **Bindings:** `cargo run -p oly-api --example export_bindings` escreve `web/src/api/bindings.ts` com os tipos (`specta-typescript` 0.0.15) e `commands(transport)`, que dá uma função tipada por comando (`appHello`). `web/src/api/client.ts` tem `TauriTransport` (`invoke`) e `WsTransport` (JSON-RPC com correlação por `id`; rejeita com `ApiError`, inclusive `transport_closed`).
- **CI:** job `bindings` regenera e falha com `git diff --exit-code`; o job `rust` instala `libwebkit2gtk-4.1-dev`, `libxdo-dev`, `librsvg2-dev` para compilar o desktop.

### Por que o macro gera o código no hospedeiro (ADR-01)
O `oly-api` não depende do Tauri nem do axum. O macro `tauri_commands!` só **emite tokens** `::tauri::command`; eles são resolvidos no crate `oly-desktop`, que é quem depende do Tauri. O roteador JSON-RPC não precisa de nada do axum (é `serde_json::Value` → `Result`), então mora no `oly-api` e o servidor só faz o transporte. Um proc-macro não foi preciso: o `macro_rules!` com uma lista única é mais simples, compila mais rápido e cobre o ADR-03 (um `#[tauri::command]` por comando, capabilities por nome). Se a lista crescer para ~100 comandos com documentação e atributos por comando (★ confirmação, eventos), um proc-macro de atributo pode substituir o `catalog!` sem mudar os hospedeiros.

## Ambiente
Fedora 45, Rust 1.100.0, Node 24.16, pnpm 11.5.1; Tauri 2.13.0, tauri-build 2.8.0, specta 2.0.0-rc.28, specta-typescript 0.0.15, specta-serde 0.0.15, axum 0.8.9. Máquina local de 12 threads e 15 GB, mais forte que a de referência (SRS §12.1).

## Resultados
| Verificação | Como | Resultado |
|---|---|---|
| Ponta a ponta no Tauri | teste `app_hello_over_ipc` (runtime mock do Tauri, ACL real do `generate_context!`) | ok |
| Capability por nome | teste `other_windows_are_denied`; e, à mão, removendo `allow-app-hello`: `app_hello not allowed. Permissions associated with this command: allow-app-hello` | negado fora da `main` e sem a permissão |
| Capability cobre o catálogo | teste `capability_grants_every_catalog_command` | ok |
| Ponta a ponta no WebSocket | teste `app_hello_over_websocket` (servidor axum real em porta efêmera + cliente tungstenite) | ok |
| Mesmo tipo nos dois transportes | `web/src/api/client.test.ts`: `commands(t).appHello` com `TauriTransport` e `WsTransport` devolve o mesmo `Hello` | ok |
| Bindings em dia | job `bindings` do CI | ok |
| Latência IPC, só o lado do hospedeiro (ACL + roteamento + serde + comando) | `cargo test -p oly-desktop --release -- --ignored --nocapture ipc_latency`, 2000 chamadas | p50 0,014 ms; p95 0,019 ms; p99 0,045 ms |
| Latência IPC pela webview real (WebKitGTK) | app real (release), 1000 chamadas `appHello` em sequência, 3 execuções | média 0,385 / 0,468 / 0,422 ms; p95 ≤ 1 ms (resolução do relógio) |

Como foi medido pela webview: `VITE_IPC_BENCH=1 tauri build --no-bundle` faz a tela inicial rodar 1000 chamadas ao abrir e mostrar o resultado; o app rodou no Xvfb (`GDK_BACKEND=x11`) e a tela foi capturada com `import`. O WebKitGTK arredonda `performance.now()` para 1 ms, por isso p50 aparece como 0 e p95 como 1 ms; a média (tempo total ÷ 1000) é o número confiável. A meta do SRS 12.2 (p95 ≤ 5 ms local) passa com folga, mesmo considerando que a máquina local é mais forte que a de referência. Não medido: Wayland e WebView2 (Windows).

## Decisão
**Seguir** com o ADR-03 como escrito: catálogo único no `oly-api`, macro gerando o comando Tauri no hospedeiro, roteador JSON-RPC no `oly-api`, `specta-typescript` para os tipos e o cliente com dois transportes. Não precisamos de `tauri-specta`.

## Riscos e pendências
- **specta em release candidate** (2.0.0-rc.28, specta-typescript 0.0.15): fixados com `=` no `Cargo.toml`. A API mudou entre RCs (`TypeCollection` virou `Types`, o `Format` do `specta-serde` passou a ser obrigatório). Subir de versão de propósito, regenerando os bindings.
- **Contexto da chamada (§7.1) ainda vazio:** o `CallContext` já está na assinatura, mas não leva `principal` nem `instance`. Os campos entram com o `oly-core` (Tauri: `State`; servidor: sessão).
- **Servidor sem sessão:** só em debug, em loopback e com o token de desenvolvimento acima; a sessão (SRV-01) entra no M7.
- **Tipos no `catalog!` só como nome simples** (`HelloParams`, não `Vec<T>`, `()` nem caminhos): o macro do Tauri prefixa `::oly_api::` e o gerador escreve o nome como tipo TS. Comando sem parâmetros usa uma struct vazia. Aceitar tipos compostos pede mapear o nome TS no gerador; fazer quando o primeiro comando precisar.
- **JSON-RPC sem lote e sem notificação do cliente:** os dois recebem -32600.
- **Eventos (`tauri::ipc::Channel` e notificações JSON-RPC)** não foram cobertos; o formato `{topic, seq, data}` fica para quando o primeiro tópico existir.
- **Nomes de argumento no Tauri:** o comando recebe um único argumento `params`; o cliente chama `invoke(cmd, { params })`. Manter assim para que os dois transportes levem o mesmo objeto.
- `rust-version`: o `oly-desktop` pedia 1.92 (Tauri 2.13) e os crates do núcleo 1.88; depois do S-05 e do `specta` RC (`fmt::from_fn`), todo o workspace, inclusive o `oly-desktop`, está em **1.93**.
