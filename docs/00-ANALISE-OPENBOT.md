# 00. Análise técnica do OpenBot

| Campo | Valor |
|---|---|
| Status | Proposto |
| Data | 2026-12-03 |
| Referência | https://github.com/nightly-labs/openbot, commit `ed585cf` (v0.82.0), cópia de estudo guardada fora da pasta do projeto e do alcance dos agentes que implementam (RNF-OSS-02) |
| Método | Leitura do código e dos docs por três frentes (provedores e autenticação; memória e ferramentas; arquitetura). Os caminhos citados são relativos à raiz do repositório do OpenBot e servem para conferência; não foram todos reconferidos linha a linha. |

## 0. Aviso de licença (ler antes de tudo)

O OpenBot é licenciado sob **PolyForm Noncommercial 1.0.0** (`LICENSE`, `NOTICE`). Não é open source no sentido da OSI: proíbe uso comercial, e obras derivadas herdam a restrição. O próprio repositório trata isso como regra "não negociável" (`AGENTS.md`).

Consequências para o Optimuslyss:
- Podemos **estudar ideias, desenho e comportamento** (isso não é protegido por direito autoral).
- **Não podemos copiar, traduzir para Rust nem adaptar** código, testes, textos de interface, prompts, ícones ou esquemas de dados literais. Se fizermos, o Optimuslyss vira obra derivada, herda a restrição comercial e perde a elegibilidade à SignPath Foundation, que exige licença OSI sem licença dupla comercial.
- Regra de sala limpa (RNF-OSS-02 do PRD): quem implementa trabalha a partir deste relatório e do SRS, não do código do OpenBot. Este documento descreve o desenho com palavras próprias e não contém trechos de código.

## 1. Visão geral da arquitetura

- **Stack:** Electron 45 + SolidJS 2 + Tailwind 4 + Vite; serviços com Effect 4; workspace Bun. Mobile em Expo/React Native.
- **Tamanho:** `src/` tem cerca de 2.270 arquivos TS e 568 mil linhas; `packages/` e `apps/` somam mais de 1 milhão.
- **Camadas:** `main`, `preload`, `renderer` e `backend`. O backend **não** é um processo separado: roda no event loop do main. Alguns serviços pesados saem como `utilityProcess` (banco de dados dos agentes, voz, lançador de processos).
- **IPC:** cerca de 860 endpoints declarados num pacote de contratos sem dependências; um único módulo registra handlers e valida o remetente; decoders duplicados no main e no preload, com teste de paridade.
- **Banco local:** SQLite nativo do Node em modo WAL, com **event sourcing** (eventos + tabelas de projeção) e 66 migrations imutáveis. Um segundo banco guarda tabelas criadas pelos agentes, com validador de SQL.
- **Nuvem:** Cloudflare Workers + D1 + R2 + Durable Objects para contas (login por código no e-mail), cobrança (Stripe) e cliente web. VPS com Docker só para sinalização WebRTC e TURN, sem banco.
- **Sincronização:** o desktop é o host e a fonte da verdade; web, mobile e outros desktops conectam por WebRTC P2P (TURN quando preciso), com coleções versionadas e logs com cursor. Janela de compatibilidade de 60 dias entre versões.
- **Distribuição:** electron-builder (NSIS no Windows, AppImage no Linux, dmg no macOS), assinatura Windows pela Azure Artifact Signing, auto-update com rollout gradual.

## 2. (a) Autenticação: CLI, OAuth e API keys

| Mecanismo | Como o OpenBot faz | Avaliação |
|---|---|---|
| **Login via CLI** | Quase nunca faz OAuth de provedor LLM por conta própria: delega ao CLI. Tipos de login por provedor: pedir ao app-server do CLI a URL de login; rodar o comando de login do CLI capturando a URL com um navegador falso na variável `BROWSER` ou `xdg-open` falso no PATH; `authenticate` via ACP; device code. Detecta sessão ativa observando os arquivos de login do CLI. | Ideia boa (o provedor é quem autentica). A captura da URL por navegador falso é frágil. |
| **Leitura do cofre de outros CLIs** | Para Claude e Cursor, lê o Keychain/Credential Manager/libsecret do próprio CLI para saber se há sessão ou chamar API de uso. | **Não reproduzir.** Risco de violar termos dos provedores. |
| **Várias contas** | Cada conta ganha um diretório HOME isolado do CLI; um pool distribui turnos entre contas conforme o uso. | HOME isolado: reaproveitar a ideia. Pool de contas de assinatura: **não** (o próprio `docs/provider-terms.md` marca risco alto). |
| **API keys** | Cifradas com o `safeStorage` do Electron (cofre do SO); sem cofre, AES-256-GCM com chave em arquivo 0600. Entregues ao CLI como variável de ambiente. | Reaproveitar a ideia com o crate `keyring` (cofre do SO) e fallback explícito e avisado ao usuário. |
| **OAuth** | Usado para servidores MCP: listener em loopback, deep link `openbot://` e relay remoto. Tokens cifrados; um proxy em loopback injeta o token e o CLI nunca o vê. | Reaproveitar o proxy que esconde o token. Exigir PKCE (não confirmado no OpenBot). |
| **Redação de segredos** | Redator global por padrões de chaves conhecidas + todo valor registrado como segredo (inclusive em forma escapada), aplicado em logs, erros e exports. | Reaproveitar a ideia desde o primeiro commit. |

## 3. (b) Abstração de provedores de LLM

- **Contrato único** (`src/backend/agent-client.ts`): todo provedor implementa a mesma interface (iniciar, parar, pedido genérico, eventos) com cerca de 30 capacidades opcionais.
- **Língua franca herdada:** o protocolo JSON-RPC do app-server do Codex virou o protocolo interno. Claude, ACP e os demais **emulam** os métodos do Codex. Isso acoplou tudo ao formato de um fornecedor.
- **Registro declarativo:** cada provedor = um descritor de capacidades (tipo de login, se reporta uso, como impõe a pasta de trabalho) + um driver (login, contas, catálogo, localizar CLI, criar cliente).
- **Três famílias:** (1) CLIs com cliente dedicado (Codex App Server, Claude Agent SDK); (2) ACP genérico com "flavors" que tratam as manias de cada CLI (OpenCode, Gemini, Cursor, Cline, Kimi, Copilot, Mistral…; Grok como subclasse); (3) endpoints OpenAI-compatíveis, Ollama e LM Studio, que **não** têm cliente próprio e rodam através de outro agente (OpenCode ou Pi) como intermediário. A detecção de servidor local sonda `/models`.
- **Modelos e raciocínio:** catálogo lido do próprio CLI; esforço de raciocínio normalizado numa escala única; troca de modelo vale no próximo turno sem reiniciar a sessão; failover para modelos de reserva.
- **Runtimes:** versões dos CLIs fixadas com SHA-256 por plataforma; uma lista de versões bloqueadas é lida do GitHub em tempo de execução para retirar uma versão quebrada sem nova release. Cada CLI gerenciado ocupa de 250 a 610 MB.

## 4. (c) Contexto e memória

- **Instruções por agente:** `AGENTS.md` ou `CLAUDE.md` na pasta do agente, cortado em 32 mil caracteres; reenviado só quando muda; detecta quando o CLI já lê o arquivo sozinho.
- **Memórias:** por agente, no SQLite, com texto de até 500 caracteres e até 256 por agente. Dois níveis: **essenciais** (sempre no prompt, com orçamento de 8 KB) e **pesquisáveis** (busca FTS5/bm25, com fallback para idiomas sem espaço). O que o usuário marcou à mão o agente não altera. Depois da primeira entrega, só a diferença vai ao prompt, preservando o cache de prompt. Uma revisão em segundo plano extrai memórias e sugere skills a cada 20 turnos.
- **Compactação:** dispara a 80% da janela, com freios contra loop (máximo de tentativas ineficazes, crescimento mínimo entre compactações). Cada CLI declara se compacta sozinho ou se o app recria a sessão com um resumo. Compactação preventiva antes do cache de prompt expirar.
- **Tarefas paralelas** (threads) com limites de quantidade e de tamanho do relatório; histórico pesquisável por FTS5, com poda após 30 dias.
- **Skills:** pastas com `SKILL.md` nas pastas que cada CLI lê; as que o CLI não carrega viram uma lista no prompt; biblioteca local versionada.
- **Ponto fraco:** o banco por event sourcing cresce muito (o próprio repositório cita um caso de 17 GB, 11,9 GB só de eventos), e o prompt de sistema tem ramos por CLI.

## 5. (d) Execução de ferramentas

- **Catálogo enxuto:** só cerca de 18 ferramentas vão "diretas" no prompt; as demais são descobertas por busca, descritas sob demanda e chamadas por uma ferramenta genérica. Reduz tokens com catálogo grande.
- **Transporte por CLI:** servidor MCP embutido no SDK do Claude; ferramentas dinâmicas no Codex; para os demais, uma **ponte MCP em loopback** com token aleatório comparado em tempo constante.
- **MCP de terceiros:** cadastro stdio/HTTP; processos stdio com encerramento gracioso; tokens OAuth cifrados e injetados por proxy. Não confirmamos se env e headers dos servidores MCP são cifrados.
- **Workflows:** canvas de nós **próprio** (sem xyflow), formato de grafo versionado (nós com tipo, posição e campos; arestas com tipo de porta e ramo sim/não), até 50 versões, execução por passes com laços, gatilhos de agenda, webhook e chats. O agente edita com seis ferramentas (listar, ler, editar, apagar, rodar, ler execuções); a edição é uma **lista de operações em lote** (adicionar, alterar, mover, remover, conectar, desconectar) e o host calcula o layout; o canvas anima as mudanças. Editar, apagar e rodar só valem quando o pedido vem de uma mensagem humana.
- **Rotinas:** agendas (horária, diária, semanal, intervalo, cron, uma vez), políticas de concorrência e de execução perdida, webhooks com HMAC-SHA256, acordar o agente por script local, e "waits" que retomam o pedido original quando um evento chega.
- **Filas:** caixa de mensagens FIFO por faixa (chat, tarefa, canal), com idempotência; mensagem para agente ocupado é injetada no turno em andamento ou entra na fila.
- **Navegador e Computer Use:** navegador embutido controlado por CDP; scripts do agente num sandbox QuickJS/WASM; Computer Use por um daemon separado exposto como MCP.
- **Permissões:** padrão é acesso total com aprovação automática; no Codex isso vira `danger-full-access`. Confirmações de envio, pagamento e delegação dependem de o modelo obedecer ao prompt. No Linux não confirmamos sandbox de processo (só `sandbox-exec` no macOS).
- **Custo e uso:** contadores de tokens por sessão e provedor; custo estimado em USD por tabela de preços **datada e com fonte**; leitura de limites de cada provedor com cache e backoff (o endpoint do Claude devolve 429 com facilidade); fila pausa até o reset da cota e pode trocar de modelo.

## 6. O que reaproveitar, melhorar e evitar

### 6.1 Reaproveitar a ideia (reimplementar do zero, em Rust)

| Ideia | Por quê |
|---|---|
| Descritor de capacidades + driver por provedor | Em Rust vira `enum` + `trait`, com checagem de exaustividade pelo compilador |
| Login delegado ao CLI oficial, HOME isolado por conta | O provedor autentica; o app não toca em tokens |
| Cofre do SO + redator global de segredos | Mesmo resultado com `keyring` e uma camada de log que mascara segredos registrados |
| Proxy em loopback que injeta o token OAuth do MCP | O agente nunca vê a credencial |
| Memórias essenciais (com orçamento) + pesquisáveis (FTS5) e envio só da diferença | Prompt previsível e cache de prompt preservado |
| Compactação a 80% com freios | Evita loops caros |
| Catálogo de ferramentas enxuto + busca de ferramentas | Menos tokens por turno |
| Edição do canvas por **lote de operações** validadas, com layout calculado pelo host e animação | É a base do WF-02; o agente não precisa calcular coordenadas |
| Ponte MCP local com token aleatório | Serve qualquer CLI que fale MCP |
| Rotinas com HMAC, waits e retomada | Automação assíncrona limpa |
| Tabela de preços datada + leitura de cota com backoff | Custo com fonte rastreável, sem tomar 429 |
| Versões de CLI fixadas por hash + lista de bloqueio remota | Cadeia de suprimentos verificável |

### 6.2 Melhorar em Rust

| Limitação no OpenBot | Como o Optimuslyss evita |
|---|---|
| Backend no mesmo event loop do processo principal; SQLite síncrono trava a interface | Núcleo Rust com tokio, banco num pool/thread dedicada, interface nunca espera I/O |
| ~860 endpoints IPC com decoders escritos à mão e em dobro | Comandos Tauri tipados com serde e tipos TypeScript **gerados** (ex.: specta); capabilities do Tauri v2 para permissões |
| Protocolo interno herdado de um fornecedor (Codex) | Protocolo interno próprio e enxuto; adaptadores traduzem para ele |
| Endpoints OpenAI/Ollama passam por outro agente intermediário | Cliente HTTP nativo em Rust para APIs OpenAI-compatíveis, Anthropic e Gemini |
| Electron: memória alta (um incidente com 7,4 GB no main) e empacotamento complexo | Tauri com webview do sistema; meta de memória no PRD |
| Event log que cresce sem limite | Projeções com snapshots e compactação do log desde o início, ou só tabelas de estado + auditoria podada |
| Acesso total + aprovação automática por padrão | Padrão = só a pasta do agente; ações destrutivas pedem confirmação; checagem no Rust, não no prompt |
| Sandbox de processo só no macOS | No Linux, avaliar Landlock/bubblewrap; no Windows, AppContainer ou job objects (decisão do Arquiteto) |
| Prompt de sistema com ramos por CLI | Diferenças ficam nos adaptadores, não no prompt |

### 6.3 Não reproduzir

- Ler o cofre ou os arquivos de credenciais de outros CLIs.
- Pool de contas de assinatura de uma pessoa usado por uma equipe.
- Login Claude.ai oferecido pelo app ou intermediação de tokens de assinatura (o próprio `docs/provider-terms.md` aponta a proibição da Anthropic).
- Copiar qualquer código, teste, prompt ou texto do OpenBot (seção 0).

## 7. Riscos que esta análise levanta para o SRS

1. **WebView do Linux.** Tauri usa WebKitGTK no Linux; o OpenBot depende do Chromium para WebRTC do host e CDP do navegador. Para o canvas pesado, é preciso protótipo de desempenho no WebKitGTK antes de escolher a biblioteca de grafos. Navegador controlado por agente (se um dia entrar) exigiria um Chromium externo.
2. **Termos dos provedores** para uso de assinaturas via CLI: passar pela área de políticas antes de ligar cada CLI.
3. **Sandbox real de processos no Linux e no Windows:** sem isso, "permissões de pastas" (EST-04) vale só para as ferramentas do próprio app, não para o que um CLI faz por conta própria. O SRS precisa dizer isso com clareza.

## 8. O que não foi confirmado
- Consumo típico de memória do OpenBot no desktop (só achamos o incidente em servidor hospedado).
- Se o OAuth de MCP usa PKCE.
- Se env e headers de servidores MCP são cifrados no banco.
- Qual mecanismo confina processos no Linux.
- Se há proteção contra laços de mensagens entre agentes além da instrução no prompt.
