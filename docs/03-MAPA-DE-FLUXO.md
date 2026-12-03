# 03. Mapa de fluxo

| Campo | Valor |
|---|---|
| Status | Proposto (fase 1) |
| Versão | 0.1, 2026-12-03 |
| Autor | Principal Systems Architect |
| Base | `02-SRS.md` v0.1 (as seções citadas entre parênteses são do SRS), `01-PRD.md` v0.3, `05-PARECER-POLITICAS.md` |

Os diagramas mostram o caminho feliz e os desvios que mudam o desenho. Nomes de comandos, eventos e códigos de erro são os do SRS (seção 7). "Núcleo" é o `oly-core`, no desktop ou na VPS.

---

## 1. Autenticação multiprovedor

### 1.1 Visão geral: que caminho cada provedor segue

```mermaid
flowchart TD
  START["Usuário abre o Hub de provedores"] --> KIND{"Tipo de provedor"}
  KIND -->|"API key<br/>Anthropic, OpenAI, Gemini,<br/>OpenRouter, compatível"| APIK["1.2 API key"]
  KIND -->|"Local<br/>Ollama, LM Studio"| LOCAL["1.3 Detecção local"]
  KIND -->|"CLI<br/>Claude Code, Codex,<br/>OpenCode, Antigravity, ACP"| CLI["1.4 CLI oficial"]
  KIND -->|"OAuth<br/>Google, GitHub (pós-MVP)"| OAUTH["1.5 OAuth com PKCE"]
  APIK --> CAT["Catálogo assinado:<br/>modelos, preços, termos"]
  LOCAL --> CAT
  CLI --> CAT
  OAUTH --> CAT
  CAT --> READY["Provedor 'conectado'<br/>modelos listados<br/>termos exibidos por caso de uso"]
```

### 1.2 API key (HUB-01)

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Interface
  participant C as Núcleo
  participant P as API do provedor
  participant V as Cofre (chave mestra)
  participant DB as SQLite
  U->>UI: cola a chave e escolhe o provedor
  UI->>C: provider.add_api_key {vendor, label, key}
  Note over C: a chave entra no redator de segredos antes de qualquer log
  C->>P: chamada barata (listar modelos)
  alt chave válida
    P-->>C: 200 + modelos
    C->>V: obtém a chave mestra
    C->>DB: grava secrets (cifrado) + providers + models
    C-->>UI: conectado, modelos, frase dos termos com data
  else chave inválida ou sem crédito
    P-->>C: 401, 403 ou 429
    C-->>UI: erro do provedor em linguagem simples
    Note over C,DB: nada é gravado
  end
```

### 1.3 Modelos locais (HUB-02)

```mermaid
sequenceDiagram
  autonumber
  participant UI as Interface
  participant C as Núcleo
  participant O as Ollama :11434
  participant L as LM Studio :1234
  UI->>C: provider.detect_local (ao abrir o Hub)
  par sondagens em paralelo, 800 ms cada
    C->>O: GET /v1/models
    O-->>C: modelos instalados ou sem resposta
  and
    C->>L: GET /v1/models
    L-->>C: modelos carregados ou sem resposta
  end
  C-->>UI: locais detectados, custo R$ 0
  opt usuário informa host e porta
    UI->>C: provider.detect_local {host, port}
    C-->>UI: resultado da sondagem
  end
```

### 1.4 CLI oficial (HUB-03, parecer 2.6)

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Interface
  participant C as Núcleo
  participant CAT as Catálogo assinado
  participant X as CLI (processo filho em sandbox)
  U->>UI: abre o Hub
  UI->>C: provider.detect_clis
  C->>C: procura no PATH e nos locais padrão (não instala nada)
  C->>X: --version
  C->>C: SHA-256 do executável
  C->>CAT: manifesto da versão, lista de bloqueio, termos
  alt hash diverge do manifesto oficial ou versão bloqueada
    C-->>UI: bloqueado (cli_modified ou blocked_version)
  else verificado ou não verificável
    C-->>UI: detectado + versão + integridade + termo em uma frase
    U->>UI: liga o CLI e confirma que leu o termo
    alt Claude Code com assinatura
      UI-->>U: "rode claude num terminal e use /login"
      Note over UI,C: o app nunca dispara o login do Claude
      U->>UI: "já entrei, verificar"
      UI->>C: provider.cli_verify
      C->>X: checagem de login do próprio CLI
      X-->>C: logado ou não
    else Codex ou Antigravity
      UI->>C: provider.cli_login_start {method: device_code}
      C->>X: inicia o login do próprio CLI
      X-->>C: URL de verificação + código
      C-->>UI: mostra URL e código
      U->>U: conclui no site do provedor
      X-->>C: login concluído
    else OpenCode ou ACP genérico
      UI-->>U: entre pelo próprio CLI
      UI->>C: provider.cli_verify
      C->>X: initialize (ACP)
      X-->>C: estado de autenticação
    end
    C-->>UI: provider.status = connected ou logged_out
  end
  Note over C: o núcleo nunca abre os arquivos de credencial do CLI.<br/>A lista de negação vale para ferramentas, export, backup e sincronização.
```

### 1.5 OAuth com PKCE (HUB-04, pós-MVP)

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Interface
  participant C as Núcleo
  participant B as Navegador do sistema
  participant AS as Servidor OAuth do provedor
  UI->>C: oauth.start {provider}
  C->>C: gera code_verifier, state e porta de loopback
  C->>B: abre URL de autorização com code_challenge S256
  U->>AS: entra e autoriza
  AS->>C: redirect para 127.0.0.1:porta com code e state
  C->>C: confere state, fecha o listener
  C->>AS: troca code + code_verifier por tokens (sem client secret)
  AS-->>C: access_token + refresh_token
  C->>C: grava cifrado (envelope)
  C-->>UI: conectado
  Note over C: renovação automática em segundo plano. "Desconectar" revoga no provedor quando a API permitir.
```

### 1.6 Login na instância da VPS (SRV-01)

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant BR as Navegador
  participant S as oly-server
  participant DB as SQLite da VPS
  Note over S: primeira subida sem admin: imprime um token de setup no log
  U->>BR: abre https://vps
  BR->>S: POST /auth/setup {setup_token, usuário, senha}
  S->>DB: cria admin (Argon2id)
  S-->>BR: QR do TOTP
  BR->>S: POST /auth/setup/totp {código}
  S-->>BR: códigos de recuperação (uma vez) e sessão
  Note over U,S: nas próximas vezes
  BR->>S: POST /auth/login {usuário, senha}
  alt limite de tentativas excedido
    S-->>BR: 429 com espera crescente
  else senha correta
    S-->>BR: sessão parcial
    BR->>S: POST /auth/login/totp {código}
    S->>DB: cria sessão (guarda só o hash)
    S-->>BR: cookie __Host- HttpOnly Secure SameSite=Strict
  end
```

---

## 2. Execução de uma equipe multiagente (HUB-06, PRJ-03)

### 2.1 Sequência

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Interface
  participant C as Núcleo (fila e portão)
  participant K as Coordenador (API key, runtime nativo)
  participant A as Arquiteto (Codex por assinatura)
  participant R as Revisor (Antigravity via ACP)
  participant M as Ponte MCP
  U->>UI: "crie a página de preços" no projeto
  UI->>C: project.request {project_id, text}
  C->>C: grava tarefa raiz (principal = owner, depth 0)
  C->>C: portão 8.5: termos, principal, orçamento, vaga
  C->>K: inicia turno com instruções, memórias core e referências do projeto
  K->>C: team_delegate {member: Arquiteto, instructions}
  C->>C: tarefa filha (depth 1, mesmo principal e mesma raiz)
  C->>C: portão: Codex por assinatura exige principal owner e vaga no semáforo (padrão 2)
  C->>A: codex app-server, sessão nova, MCP aponta para a ponte com token da sessão
  K->>C: team_delegate {member: Revisor, instructions}
  C->>R: agy acp session/new com mcpServers
  K->>C: team_wait {task_ids}
  par trabalho em paralelo
    A->>M: library_find e memory_find
    M->>C: checagem de permissão e principal
    C-->>M: resultados com envelope de origem
    A-->>C: resultado + uso de tokens
  and
    R-->>C: resultado + uso de tokens
  end
  C->>C: usage_events, task_steps, timeline
  C-->>UI: task.step e task.stream em tempo real
  C->>K: acorda com os dois resultados (origem, modelo, tokens, custo)
  K-->>C: resposta consolidada
  C-->>UI: tarefa raiz concluída, custo total da árvore
```

### 2.2 Desvios que o núcleo trata

```mermaid
flowchart TD
  D["team_delegate"] --> G1{"Profundidade ≤ 3 e<br/>delegações da raiz ≤ 20?"}
  G1 -->|não| E1["team_limit_reached<br/>volta ao coordenador"]
  G1 -->|sim| G2{"Membro é ancestral<br/>na mesma cadeia?"}
  G2 -->|sim| E2["delegation_cycle"]
  G2 -->|não| G3{"Provedor do membro é<br/>assinatura de CLI?"}
  G3 -->|não| G6
  G3 -->|sim| G4{"principal = owner?"}
  G4 -->|"não (convidado, webhook)"| E3["subscription_owner_only<br/>sugere agente com API key"]
  G4 -->|sim| G5{"Termos do caso de uso<br/>(catálogo)"}
  G5 -->|blocked| E4["terms_blocked"]
  G5 -->|"uncertain no modo servidor<br/>sem aceite gravado"| E5["server_subscription_needs_ack"]
  G5 -->|"allowed, ou uncertain com aceite"| G6{"Orçamento do escopo<br/>esgotado com pausa?"}
  G6 -->|sim| E6["budget_exhausted"]
  G6 -->|não| G7{"Vaga no semáforo<br/>da assinatura?"}
  G7 -->|não| W1["waiting_slot<br/>slot.usage na tela"]
  G7 -->|sim| RUN["running"]
  RUN --> Q{"CLI devolveu erro de cota?"}
  Q -->|sim| W2["waiting_quota até o reset<br/>nunca troca de conta"]
  Q -->|"provedor fora do ar"| F1["failed: provider_unavailable<br/>oferece tentar de novo ou trocar o modelo"]
  Q -->|não| OK["done"]
```

### 2.3 Estados de uma tarefa

```mermaid
stateDiagram-v2
  [*] --> queued
  queued --> waiting_slot: sem vaga na assinatura
  waiting_slot --> running: vaga liberada
  queued --> running: portão aprovado
  running --> waiting_approval: ação destrutiva
  waiting_approval --> running: aprovada
  waiting_approval --> failed: recusada ou expirada
  running --> waiting_quota: cota da assinatura
  waiting_quota --> queued: reset da cota
  running --> paused: usuário pausa ou orçamento com pausa
  paused --> queued: retomar
  running --> interrupted: crash ou reinício
  interrupted --> queued: retomada segura
  interrupted --> waiting_approval: havia efeito colateral pela metade
  running --> done
  running --> failed
  queued --> cancelled
  running --> cancelled
  done --> [*]
  failed --> [*]
  cancelled --> [*]
```

---

## 3. Agente manipulando o canvas (WF-02)

### 3.1 Do pedido ao fluxo na tela

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Canvas (React + oly-wf-model WASM)
  participant C as Núcleo (ator do workflow)
  participant AG as Agente
  U->>UI: "quando chegar e-mail com PDF, resuma e salve na pasta X"
  UI->>C: chat.send {agent_id, text, workflow_id}
  C->>AG: turno com ferramentas canvas_*
  AG->>C: canvas_inspect {detail: outline}
  C-->>AG: documento compacto, rev 41
  AG->>C: canvas_catalog {category: triggers, files, agents}
  C-->>AG: tipos de nó, portas, esquemas de config
  AG->>C: canvas_apply {base_rev 41, intent, ops}
  C->>C: aplica numa cópia e valida (mesmo código do WASM)
  alt lote inválido
    C-->>AG: ok false, errors com op_index, code, hint (nada aplicado)
    AG->>C: canvas_apply corrigido
  end
  C->>C: layout incremental (só nós novos, fixados ficam)
  C->>C: grava wf_batches (rev 42, review pending), inversa, auditoria
  C-->>AG: ok, rev 42, mapa ref para id
  C-->>UI: wf.batch {ops, layout_moves, actor agente}
  UI->>UI: anima nós e arestas e destaca o lote
  AG->>C: canvas_check
  C-->>AG: avisos semânticos (ex.: pasta X sem permissão)
  AG-->>U: explica o fluxo e o que falta configurar
  alt usuário aceita
    U->>UI: Aceitar
    UI->>C: wf.batch_review {accept}
  else usuário desfaz o lote
    U->>UI: Desfazer lote
    UI->>C: wf.batch_review {undo}
    C->>C: aplica a inversa só nos campos que ainda pertencem ao lote
    C-->>UI: wf.batch_reviewed {reverted_ops, kept_ops}
  else usuário pede ajuste
    U->>UI: "troque o resumo por tópicos"
    UI->>C: chat.send
    Note over C,AG: novo ciclo com canvas_inspect {since_rev 42}
  end
  opt agente quer rodar
    AG->>C: canvas_request_run
    C-->>UI: approval.requested (o agente nunca roda sozinho)
  end
```

### 3.2 Conflito com a edição do usuário

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant UI as Canvas
  participant C as Núcleo (ator do workflow)
  participant AG as Agente
  U->>UI: abre o inspetor do nó "Resumo"
  UI->>C: wf.presence {editing: [n_resumo]} (renova a cada 5 s)
  AG->>C: canvas_apply {base_rev 42, node.set n_resumo}
  C-->>AG: ok false, node_busy_user em n_resumo
  U->>UI: muda o prompt do nó e fecha o inspetor
  UI->>C: wf.apply {actor user, base_rev 42} gera rev 43
  C-->>UI: wf.batch rev 43
  AG->>C: canvas_apply {base_rev 42, node.set n_resumo e node.add}
  C->>C: rebase: n_resumo mudou depois da rev 42
  C-->>AG: ok false, stale_conflict com o estado atual de n_resumo
  AG->>C: canvas_inspect {since_rev 42}
  C-->>AG: diferenças desde a rev 42
  AG->>C: canvas_apply {base_rev 43, só node.add}
  C-->>AG: ok, rev 44
  Note over C,AG: se o usuário alterar um elemento de um lote pendente, o lote vira partly_superseded<br/>e o agente recebe aviso no próximo turno. O usuário sempre vence.
```

### 3.3 Ciclo de vida de um lote do agente

```mermaid
stateDiagram-v2
  [*] --> pending: canvas_apply aceito
  pending --> accepted: Aceitar, salvar ou rodar
  pending --> undone: Desfazer lote sem edições posteriores
  pending --> partly_undone: Desfazer lote com campos editados depois pelo usuário
  pending --> partly_superseded: usuário edita um elemento do lote
  partly_superseded --> accepted
  partly_superseded --> partly_undone
  accepted --> [*]
  undone --> [*]
  partly_undone --> [*]
```

---

## 4. Desktop ↔ VPS (modo servidor) ↔ canais, com Cloudflare opcional

No MVP, "híbrido" quer dizer: o desktop e a VPS são duas instâncias do mesmo núcleo, cada uma com os próprios dados e segredos; o desktop abre a VPS (4.2); a VPS roda rotinas 24/7 e atende pelo Telegram (4.4). A sincronização de arquivos (4.3) e a Cloudflare são pós-MVP ou opcionais.

### 4.1 Topologia e o que cruza cada fronteira

```mermaid
flowchart LR
  subgraph PC["Computador do usuário"]
    DUI["Interface (webview)"]
    DCORE["Núcleo desktop"]
    DDB[("SQLite local")]
    DVAULT["Cofre do SO"]
    DCLI["CLIs logados no PC"]
    DUI <-->|IPC| DCORE
    DCORE --- DDB
    DCORE --- DVAULT
    DCORE --- DCLI
  end
  subgraph CF["Cloudflare (opcional)"]
    PAGES["Pages: UI estática<br/>(pós-MVP)"]
    TUN["Tunnel / Access<br/>(alternativa ao Caddy)"]
  end
  subgraph VPS["VPS do usuário"]
    CADDY["Caddy HTTPS"]
    SCORE["oly-server + núcleo"]
    SDB[("SQLite da VPS")]
    SKEY["Chave mestra<br/>(Docker secret)"]
    SCLI["CLIs logados na VPS<br/>(device code)"]
    CADDY --> SCORE
    SCORE --- SDB
    SCORE --- SKEY
    SCORE --- SCLI
  end
  PHONE["Celular / navegador"]
  TG["Telegram"]
  DCORE -->|"WSS + token de dispositivo:<br/>comandos e eventos (SRV-02, MVP)"| CADDY
  DCORE -.->|"WSS: manifesto e arquivos da biblioteca<br/>(BIB-05, pós-MVP)"| CADDY
  DCORE -.->|"POST /usage/batch<br/>(pós-MVP)"| CADDY
  PHONE -->|"HTTPS + sessão"| CADDY
  PHONE -.->|"UI estática"| PAGES
  PAGES -.->|"API no mesmo domínio registrável"| CADDY
  TUN -.-> SCORE
  SCORE <-->|"long polling"| TG
  PHONE --- TG
```

Nunca cruzam a fronteira: segredos (cada instância tem os seus), a chave mestra, os logins dos CLIs, os arquivos do desktop fora da biblioteca (PRD §8). Linha cheia = MVP; tracejada = pós-MVP ou opcional.

### 4.2 Parear o desktop com a VPS e alternar de instância (SRV-02, MVP)

```mermaid
sequenceDiagram
  autonumber
  actor U as Usuário
  participant DUI as Interface desktop
  participant DC as Núcleo desktop
  participant W as Janela de login (Tauri, isolada)
  participant S as oly-server
  U->>DUI: "Conectar minha VPS" e informa a URL
  DUI->>DC: instance.pair_start {url}
  DC->>W: abre https://vps/pair numa janela sem acesso ao IPC
  U->>W: senha + TOTP
  W->>S: login e POST /devices/pair {name}
  S-->>W: pair_code (uso único, 5 min)
  W-->>DC: pair_code pela URL de retorno do app
  DC->>S: POST /devices/pair/exchange {pair_code}
  S-->>DC: device_id + token (mostrado só aqui)
  DC->>DC: grava o token cifrado (envelope), nunca na webview
  DC-->>DUI: VPS pareada
  U->>DUI: alterna para "minha VPS"
  DUI->>DC: instance.select {vps}
  DC->>S: WSS /api/v1/ws com Bearer + app.hello
  S-->>DC: instance_id, versão, capacidades
  DUI->>DC: agent.list (mesmo catálogo)
  DC->>S: repassa agent.list
  S-->>DC: agentes da VPS
  DC-->>DUI: agentes da VPS
  S-->>DC: eventos da VPS
  DC-->>DUI: eventos repassados
  Note over DC,S: queda de rede: reconexão com backoff de 1 a 30 s e app.subscribe com since.<br/>Lacuna maior que o buffer: a interface recarrega pelo get.
```

### 4.3 Sincronização da biblioteca (BIB-05, pós-MVP)

```mermaid
sequenceDiagram
  autonumber
  participant DC as Núcleo desktop
  participant S as Núcleo VPS
  Note over DC,S: só a pasta da biblioteca. Nunca segredos, logins de CLI ou arquivos de projeto.
  DC->>S: POST /sync/manifest {cursor, entradas: caminho, hash, base_hash}
  S->>S: compara com o próprio manifesto
  S-->>DC: plano: enviar, baixar, conflitos, novo cursor
  par envio
    DC->>S: PUT /sync/files/{caminho} (só os que mudaram no desktop)
  and download
    S-->>DC: GET /sync/files/{caminho} (só os que mudaram na VPS)
  end
  alt os dois lados mudaram desde a base
    DC->>DC: mantém o local e grava a cópia "nome (VPS).md"
    DC-->>DC: evento de conflito para a tela de resolução
  end
  DC->>DC: grava versões (file_versions) com autor "sync"
  DC->>S: confirma o cursor
```

### 4.4 Rotina 24/7 e Telegram na VPS (ROT-04, SRV-03)

```mermaid
sequenceDiagram
  autonumber
  actor U as Dono no Telegram
  participant TG as Telegram
  participant S as Núcleo VPS
  participant AG as Agente (API key por padrão)
  Note over S: o computador do usuário pode estar desligado
  S->>S: cron dispara a rotina (fuso do usuário)
  S->>S: portão 8.5: caso server_routine
  alt agente com assinatura Claude ou Codex sem aceite gravado
    S->>S: server_subscription_needs_ack, rotina falha e avisa
  else API key, local, Antigravity, ou assinatura com aceite
    S->>AG: executa a tarefa
    AG-->>S: resultado
  end
  S->>TG: sendMessage com o resultado (fila de 1 mensagem por segundo)
  U->>TG: "aprove a publicação"
  TG-->>S: update via long polling
  S->>S: remetente na lista por ID numérico? parece segredo?
  alt remetente fora da lista
    S->>TG: recusa, auditoria sem o conteúdo
  else parece senha ou chave
    S->>TG: deleteMessage e aviso, nada gravado
  else dono
    S->>S: tarefa com principal owner
    S->>TG: aprovação com botões (callback assinado, expira)
    U->>TG: toca em Aprovar
    TG-->>S: callback_query
    S->>S: approval.decide via telegram
  end
```
