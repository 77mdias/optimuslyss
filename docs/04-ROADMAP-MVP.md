# 04. Roadmap do MVP

| Campo | Valor |
|---|---|
| Status | Proposto (revisão do Jean) |
| Data | 2026-12-03 |
| Dono | GPM |
| Base | `01-PRD.md` v0.4 (escopo e RICE), `02-SRS.md` (arquitetura, spikes §15), `03-MAPA-DE-FLUXO.md`, `05-PARECER-POLITICAS.md` |

Esforços em **pessoa-semanas**, estimados pelo GPM a partir do RICE do PRD e dos spikes do SRS. Não são datas: o ritmo depende de quantos agentes trabalham ao mesmo tempo (no máximo 4) e das revisões do Jean. A primeira estimativa a confirmar sai no fim do M0.

## Princípios do plano

1. **Cada marco termina com algo que o Jean usa de verdade**, não com camadas soltas. A demonstração de saída é o critério de aceite do marco.
2. **Riscos técnicos primeiro.** Os spikes do SRS (§15) decidem a biblioteca do canvas, o sandbox e os contratos dos CLIs antes de construir em cima deles.
3. **Segurança e conformidade desde o primeiro commit:** licença, DCO, auditoria de licenças, redação de segredos e checagem de permissões no núcleo não ficam para o fim.
4. **Desktop primeiro, servidor logo depois.** O núcleo nasce separado do Tauri (ADR-01), então o modo servidor é um hospedeiro a mais, não uma reescrita.
5. **Sala limpa:** ninguém que implementa lê o código do OpenBot; ideias só a partir da `00` e do SRS §14.

## Visão geral

```mermaid
flowchart LR
  M0["M0 Fundação<br/>e spikes"] --> M1["M1 Primeiro agente<br/>(API e local)"]
  M1 --> M2["M2 Estúdio de agentes<br/>e permissões"]
  M2 --> M3["M3 CLIs, equipes<br/>e projetos"]
  M2 --> M4["M4 Biblioteca<br/>de referências"]
  M3 --> M5["M5 Workflows<br/>e canvas com IA"]
  M4 --> M5
  M5 --> M6["M6 Rotinas<br/>e orçamentos"]
  M6 --> M7["M7 Modo servidor<br/>e Telegram"]
  M7 --> M8["M8 Release 0.1<br/>pública"]
  M8 --> SP["Pedido à<br/>SignPath"]
```

| Marco | Entrega para o usuário | Histórias do PRD | Esforço (pessoa-semanas) |
|---|---|---|---|
| M0 | Repositório pronto para contribuição; decisões técnicas medidas | — (RNF-OSS, spikes S-01 a S-06) | 3 |
| M1 | Conversar com um agente por API key ou Ollama, vendo tokens e custo | HUB-01, HUB-02, HUB-05, CUS-01, CUS-02 | 6 |
| M2 | Criar agentes com identidade, instruções, memória, pastas permitidas e MCP | EST-01 a EST-05 | 7 |
| M3 | Usar Claude Code, Codex, OpenCode e AGY; montar equipe; ver agentes trabalhando por projeto | HUB-03, HUB-06, PRJ-01 a PRJ-04 | 12 |
| M4 | Guardar design systems, prompts e scripts e combinar partes num projeto | BIB-01, BIB-02, BIB-03, BIB-04, BIB-06, BIB-07 | 7 |
| M5 | Montar workflows no canvas e pedir ao agente que monte por você | WF-01 a WF-04 | 11 |
| M6 | Rodar agentes e workflows por horário, arquivo e webhook, com limite de gasto | ROT-01, ROT-02, ROT-03, ROT-05, CUS-03 | 4 |
| M7 | Instalar na VPS, deixar 24/7 e falar com os agentes pelo Telegram | SRV-01, SRV-02, SRV-03, ROT-04 | 8 |
| M8 | Primeira release pública (sem assinatura), site com downloads, documentação e política de assinatura | RNF 7.4 a 7.6 | 3 |
| **Total** | | | **≈ 61** |

## M0. Fundação e spikes

**Objetivo:** repositório público com as regras de conformidade ativas e as perguntas técnicas de maior risco respondidas com medição.

Escopo:
- Estrutura do workspace (SRS §4) só com esqueletos; `LICENSE` Apache-2.0, `NOTICE`, `CONTRIBUTING.md` com DCO e regra de sala limpa, template de PR com a declaração do parecer, `SECURITY.md`, `CODE_SIGNING_POLICY.md` (rascunho).
- CI no GitHub Actions: `cargo fmt`, `clippy`, testes do Rust, lint e typecheck do `web/`, `cargo-deny` e verificador de licenças npm, checagem de DCO, checagem de bindings gerados (ADR-03).
- Spikes do SRS §15, cada um com relatório curto em `docs/spikes/`:
  - **S-01** canvas com 300 nós no WebKitGTK e no WebView2 (decide se a escada do ADR-02 entra no M5);
  - **S-02** tamanho e memória de uma casca Tauri v2 + React;
  - **S-03** Landlock com os 4 CLIs e no Docker;
  - **S-04** contratos de cada CLI e como verificar login sem ler credenciais;
  - **S-05** `rusqlite` com FTS5 + `sqlite-vec` e o WASM do `oly-wf-model`;
  - **S-06** um comando de ponta a ponta no Tauri e no WebSocket com tipos gerados.

**Critério de saída:**
- O CI passa em PR de teste, e bloqueia um commit sem `Signed-off-by` e uma dependência com licença proibida.
- Os seis spikes têm relatório com número medido, e cada risco tem decisão (seguir, aplicar o recuo, mudar).
- O GPM revisa as estimativas deste roadmap com os números dos spikes.

**Riscos:** S-01 abaixo de 45 fps no Linux → o M5 cresce (renderizador próprio). S-03 com CLI incompatível com Landlock → esse CLI entra com "isolamento parcial" também no Linux, rotulado.

## M1. Primeiro agente (API e modelos locais)

**Objetivo:** o app desktop abre, conecta um provedor e conversa com um agente com streaming, registrando tokens e custo.

Escopo: `oly-store` (escritor único, migrations, backup antes de migrar), `oly-secrets` (chave mestra no cofre do SO, envelope, redator), `oly-catalog` (catálogo assinado com modelos, preços e termos), `oly-providers` (Anthropic, OpenAI-compatível, Gemini, Ollama, LM Studio), runtime nativo do agente com streaming, casca Tauri com o catálogo de comandos (ADR-03), telas de provedores e de conversa, registro de uso e painel simples de custo.

**Critério de saída (demo):** colar uma API key, ver o teste passar e a lista de modelos; conversar com streaming; trocar de modelo no meio da conversa; o painel mostra tokens e custo por dia e por modelo, com a data da tabela de preços; o Ollama local aparece sozinho com custo zero; nenhum segredo aparece em log, export ou erro (teste automatizado do redator).

## M2. Estúdio de agentes e permissões

**Objetivo:** agentes com identidade, instruções, memória isolada, pastas permitidas checadas no núcleo e servidores MCP.

Escopo: EST-01 a EST-05; `oly-policy` (permissões de ler, escrever e executar, aprovações), `oly-sandbox` (Landlock no Linux, Job Object no Windows), memória essencial + pesquisável (FTS5), compactação com freios, auditoria local, ponte MCP em loopback e cadastro de servidores MCP (stdio e HTTP) com segredos cifrados.

**Critério de saída (demo):** criar um agente com ícone e instruções em `AGENTS.md`; ele lembra uma memória essencial em outra conversa e não vê a memória de outro agente; ao pedir para ler fora da pasta liberada, a ação é negada e registrada na auditoria; uma ação destrutiva pede confirmação; um servidor MCP local liga, aparece com status e log, e o agente usa uma ferramenta dele.

## M3. CLIs, equipes e estúdio de projetos

**Objetivo:** usar as assinaturas pelos CLIs oficiais, montar equipes multiagente e ver o trabalho por projeto na tela principal.

Escopo:
- HUB-03 com os adaptadores do SRS §8.2: `claude` (stream-json, sem disparar login), `codex app-server`, ACP para `opencode` e `agy`; tela de termos por provedor; detecção sem instalar.
- Portão de políticas (SRS §8.3 a 8.5): as 5 proibições impostas no núcleo; semáforo por assinatura (padrão 2).
- HUB-06 equipe com coordenador, delegação e consolidação.
- PRJ-01 a PRJ-04: projetos com pasta, agentes e referências; estados dos agentes em tempo real; linha do tempo; caixa única de aprovações.

**Critério de saída (demo):** um projeto com uma equipe de 3 agentes em 3 provedores diferentes (ex.: arquiteto no Claude Code, programador no Codex, revisor por API key) recebe um pedido, divide em tarefas visíveis, cada passo mostra agente, modelo, tokens e custo, e o resultado volta consolidado; o terceiro pedido simultâneo na mesma assinatura espera na fila; o app recusa ler o arquivo de credenciais de um CLI (teste automatizado).

**Riscos:** contratos dos CLIs mudam sem aviso → testes de contrato por versão (S-04) e lista de versões bloqueadas no catálogo.

## M4. Biblioteca de referências

**Objetivo:** organizar design systems, prompts e scripts e combinar partes deles em projetos novos.

Escopo: BIB-01 (pastas, tipos, metadados, pré-visualização de cores, tipografia e animações), BIB-02 (versões endereçadas por conteúdo, diff, restaurar), BIB-03 (busca por texto e semântica local), BIB-04 (`@arquivo` na conversa), BIB-06 (marcar seções de vários `DESIGN.md` e ligar ao projeto por referência; gerar o `DESIGN.md` do projeto), BIB-07 (salvar na biblioteca com tags sugeridas).

**Critério de saída (demo, o exemplo do Jean):** escolher "animações" de um `DESIGN.md` e "cores" de outro, ligar ao projeto, pedir ao agente o `DESIGN.md` do site novo; o resultado cita de qual referência veio cada parte, e os arquivos da biblioteca ficam intactos; alterar uma referência faz o projeto avisar.

**Observação:** pode correr em paralelo ao M3, porque depende só do M2.

## M5. Workflows e canvas com IA

**Objetivo:** montar automações no canvas e ver o agente montar e corrigir o fluxo a partir de um pedido em português.

Escopo: `oly-wf-model` (documento, operações, validação, layout, nativo + WASM), WF-01 (tipos de nó do MVP, conexões tipadas, desfazer, auto-organizar), WF-02 (protocolo do SRS §9: lote validado, layout pelo núcleo, destaque, desfazer o lote, conflito com a edição do usuário), WF-03 (execução com entrada, saída, tokens e custo por nó; rodar a partir de um nó; "explicar e corrigir este erro"), WF-04 (arquivo `*.oflow.json` versionado).

**Critério de saída (demo):** pedir "quando aparecer um PDF nesta pasta, resuma e salve o resumo na pasta X"; o agente cria e conecta os nós em tempo real, destacados; o usuário desfaz o lote com um clique e pede de novo; uma edição inválida do agente volta como erro e ele corrige; a execução do agente só acontece depois de aprovação (D8); canvas de 300 nós dentro da meta do S-01.

**Riscos:** o maior esforço do MVP. Se atrasar, entregar WF-01/03/04 primeiro e o WF-02 logo em seguida, sem tirar o WF-02 do MVP (é o diferencial).

## M6. Rotinas e orçamentos

**Objetivo:** agentes e workflows rodando sozinhos com controle de gasto.

Escopo: ROT-01 (cron com texto legível e fuso), ROT-02 (eventos de arquivo com debounce), ROT-03 (webhook assinado; no desktop só em `127.0.0.1`; nunca com assinatura de CLI), ROT-05 (pausar, retomar, rodar agora, pausa após falhas repetidas), CUS-03 (orçamentos com avisos em 80% e 100%, sem nunca trocar de conta).

**Critério de saída (demo):** uma rotina diária roda no horário e aparece no histórico com custo; uma rotina por arquivo dispara uma vez por rajada; um webhook sem assinatura válida é recusado; ao bater 100% do orçamento, a rotina pausa e avisa.

## M7. Modo servidor e Telegram

**Objetivo:** o mesmo estúdio 24/7 na VPS do Jean, acessível pelo navegador, pelo desktop e pelo Telegram.

Escopo: SRV-01 (`oly-server` com axum, imagem Docker sem CLIs, `compose.yaml` com Caddy, senha + TOTP, chave mestra por Docker secret, guia de hardening, imagem assinada com cosign), SRV-02 (desktop pareado alterna entre "este computador" e "minha VPS"), ROT-04 (rotinas 24/7 com API key por padrão e aviso para assinatura), SRV-03 (bot do próprio usuário por long polling, lista de IDs numéricos, aprovações com botões, limites de 1 msg/s e 20 MB, recusa de segredos, modelo de política de privacidade do bot).

**Critério de saída (demo):** subir numa VPS limpa seguindo só o guia, com `docker compose up`; entrar com senha e TOTP; desligar o computador do Jean e ver uma rotina rodar; pedir uma tarefa pelo Telegram, aprovar uma ação pelo botão e receber o resultado; uma conta do Telegram fora da lista é recusada e registrada; teste de segurança da QA sem achado alto aberto.

**Por que não antes:** o modo servidor expõe agentes que rodam comandos na internet; ele entra quando permissões, sandbox e portão de políticas (M2, M3) já estão testados.

## M8. Release 0.1 pública

**Objetivo:** primeira versão instalável e documentada, pronta para o pedido à SignPath.

Escopo: build verificável pelo GitHub Actions a partir de tag (RNF-OSS-03), instalador NSIS, `.deb`, `.rpm` e AppImage com checksums e assinatura Sigstore, atualizador com chave Ed25519, política de privacidade no instalador e na primeira abertura, desinstalador que oferece apagar os dados, interface em pt-BR e en, acessibilidade das telas principais, guia de instalação desktop e VPS, página "Code signing policy" (RNF-OSS-05), revisão final de QA e de segurança.

**Site do projeto (decisão do Jean, 2026-12-03):** site estático hospedado na VPS do Jean (ou na Cloudflare Pages), com o que o app faz, guias, política de privacidade e a página "Code signing policy". O botão de download aponta para as Releases do GitHub, sem espelhar os arquivos na VPS: os binários continuam saindo só do CI (RNF-OSS-03, exigência da SignPath), a banda não pesa na VPS e o site não registra quem baixa. O download nunca exige cadastro. O site não roda o app: o modo servidor (M7) é cada usuário na própria VPS.

**Critério de saída:** release 0.1 publicada no GitHub, instalada do zero em Windows 11, Ubuntu 24.04 e numa VPS, com as metas de desempenho do SRS §12 medidas e publicadas nas notas da release.

**Depois do M8:** pedido à SignPath Foundation (RNF-OSS-07: o projeto já publicado e mantido); a partir da aprovação, o instalador do Windows sai assinado.

## Pós-MVP (ordem por RICE)

1. EST-06 skills e EST-07 criar agente por conversa.
2. CUS-04 uso real e cota dos provedores, onde houver API oficial.
3. WF-05 templates e WF-06 sub-fluxos e nós de equipe.
4. HUB-04 OAuth com PKCE (depois de revisar termos e verificação de app de cada provedor).
5. AppContainer no Windows (spike S-03b) para tirar o "isolamento parcial".
6. BIB-05 sincronização desktop ↔ VPS.
7. Interface na Cloudflare Pages (SRS D10: mesmo domínio registrável da VPS).
8. macOS.

Fora do roadmap: WhatsApp (SRV-04, bloqueado por política), app mobile, qualquer recurso pago ou servidor do projeto.

## Como o trabalho é executado

- **Um marco por vez no caminho crítico;** M4 pode correr em paralelo ao M3. No máximo 4 agentes trabalhando ao mesmo tempo; fila em `~/OpenBot/Shared/optimuslyss/fila.md`.
- **Fluxo por marco:** o Arquiteto quebra o marco em tarefas atômicas (a partir do SRS) → o Designer de UX entrega telas e microcopy das histórias do marco → engenheiros implementam, cada um no seu worktree e branch → a QA revisa com a suíte completa uma vez por branch → PR com base na `main` → o Jean mescla.
- **Testes de quem implementa:** só `cargo fmt --check`, `cargo clippy` e `cargo test -p <crate alterado>`, e no `web/` só lint, typecheck e testes de unidade dos arquivos alterados. Suíte completa, build de instaladores e testes de ponta a ponta só na revisão da QA.
- **Revisão de políticas** antes de ligar cada CLI novo e antes do M7.
- **Revisão de LGPD** (Staff Privacy & LGPD Officer) antes do M7: o modo servidor e o Telegram passam a tratar mensagens e arquivos que podem conter dados de terceiros.

## Métricas por marco

| Marco | O que medir |
|---|---|
| M1 | Tempo da instalação até a primeira resposta (meta da ativação: ≤ 10 min); precisão do custo estimado contra a fatura do provedor (≤ 10%) |
| M3 | Tarefas de equipe concluídas sem intervenção; recusas do portão de políticas (esperado: só nos testes) |
| M5 | % de lotes do agente mantidos pelo usuário (meta: ≥ 70%); fps do canvas no Linux e no Windows |
| M7 | Disponibilidade da instância na VPS do Jean por 2 semanas; tentativas recusadas no Telegram e no login |
| M8 | Metas do SRS §12; issues abertas por usuários externos nas 4 primeiras semanas |

Sem telemetria (PRD 4.2): as medições vêm do uso do Jean, de testes automatizados e de pesquisa voluntária.
