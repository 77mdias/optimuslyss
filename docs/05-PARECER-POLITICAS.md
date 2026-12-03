# 05. Parecer de políticas, licenças e termos

| Campo | Valor |
|---|---|
| Status | Proposto (para revisão do GPM e do Jean) |
| Data | 2026-12-03 |
| Autor | Trust, Safety & Policy |
| Pergunta | Pedido do GPM de 2026-12-03 (licença do OpenBot, termos dos CLIs, WhatsApp, Telegram, SignPath) |
| Documentos ligados | `00-ANALISE-OPENBOT.md` (seção 0), `01-PRD.md` (HUB, ROT, SRV, 7.4, 7.6, 9) |

**Não é parecer de advogado.** É uma leitura de política e de termos públicos para decidir o produto. Antes do lançamento, os pontos marcados como **incerto** merecem consulta jurídica ou resposta escrita do provedor.

**Método.**
- Todas as fontes foram lidas em **2026-12-03**. As citações estão no idioma original e entre aspas.
- As de Anthropic, OpenAI, OpenCode, Google e Telegram vêm de páginas oficiais abertas inteiras. Conferi de novo, linha a linha, as quatro que mais pesam: a página legal do Claude Code, os Consumer Terms da Anthropic, a cláusula 6 do Antigravity e a licença do Claude Code.
- Os termos da Meta foram lidos inteiros, mas não consegui reconferi-los por linha de comando, porque a página só abre com JavaScript.
- O que vem só de imprensa ou de resultado de busca está marcado como **[imprensa]**.
- O que não consegui confirmar está na seção 7.

---

## 0. Resumo: o que mais muda o produto

1. **Claude por assinatura só pelo binário `claude` oficial, e com login feito pelo próprio usuário no CLI.**
   - O Optimuslyss não oferece botão de "entrar com Claude".
   - Não usa a assinatura por meio do Agent SDK nem de adaptador ACP.
   - Rotinas 24/7 e pedidos pelo Telegram com assinatura do Claude ficam **incertos**. No modo servidor, o padrão passa a ser **API key**. A assinatura só entra por escolha explícita do usuário, depois de um aviso.
2. **Uma pessoa, uma assinatura.**
   - A lista de permitidos do Telegram só pode ter contas do próprio dono da instância.
   - Ninguém mais aciona agentes que rodam com assinatura. A Anthropic e o Google proíbem isso de forma expressa.
3. **WhatsApp fica fora do roadmap por enquanto.**
   - A cláusula "AI Providers" da Meta torna um assistente de IA de uso geral **incerto, mais perto de proibido**.
   - No Brasil, o CADE suspendeu essa cláusula, mas o caso está em disputa judicial.
   - Desde 1º/10/2026 a Meta cobra as mensagens de atendimento acima de 1.000 por mês, e o bot precisa de um segundo número.
   - Bibliotecas não oficiais são **proibidas**.
4. **O instalador assinado pela SignPath não pode levar nenhum CLI proprietário**, como Claude Code ou Antigravity. No MVP o app só detecta o CLI que o usuário já instalou. Também é preciso evitar ícones CC-BY e decidir como o WebView2 entra no instalador.
5. **A sala limpa basta para sair Apache-2.0**, desde que nenhuma expressão do OpenBot entre no repositório. Para isso:
   - tirar `reference/` da pasta do projeto, para fora do alcance dos agentes que implementam;
   - adotar DCO e uma declaração em cada PR.

---

## 1. Licença do OpenBot (PolyForm Noncommercial 1.0.0) e sala limpa

**Status: permitido, com condições.** O Optimuslyss pode sair em Apache-2.0 sem herdar a restrição do OpenBot, desde que não copie, traduza nem adapte nenhuma expressão protegida do OpenBot. A leitura do código para escrever a `00` não cria obra derivada. O risco que ela cria é de prova, não de licença.

**Fontes.**
- `reference/openbot/LICENSE` (commit `ed585cf`), que é o texto da PolyForm Noncommercial 1.0.0, <https://polyformproject.org/licenses/noncommercial/1.0.0>. Lido em 2026-12-03.
  - A cláusula "Copyright License" concede "a copyright license for the software to do everything you might do with the software that would otherwise infringe the licensor's copyright in it **for any permitted purpose**".
  - Mudanças e obras novas só valem "for any permitted purpose" ("Changes and New Works License").
  - Em "Personal Uses": "Personal use for research, experiment, and testing for the benefit of public knowledge, personal study [...] without any anticipated commercial application, is use for a permitted purpose."
  - Em "No Other Rights": "These terms do not allow you to sublicense".
- `reference/openbot/NOTICE`: "For a commercial license, contact licenses@openbot.run."
- Lei 9.610/1998, art. 8º, I: não são protegidos "as ideias, procedimentos normativos, sistemas, métodos, projetos ou conceitos matemáticos como tais". Lei 9.609/1998 (software): a proteção é a do direito autoral. <https://www.planalto.gov.br/ccivil_03/leis/l9610.htm>
- SignPath, <https://signpath.org/terms>: exige "OSI-approved Open Source license without commercial dual-licensing for all components". Ver a pergunta 5.

**Análise.**
- **O que a licença protege.** A PolyForm é uma licença de direito autoral. Ela controla cópia e adaptação do código, dos textos, dos testes, dos prompts, dos ícones e dos esquemas escritos. Não controla ideias, arquitetura ou comportamento. Reimplementar do zero, em Rust e com palavras próprias, uma ideia descrita na `00` não é obra derivada.
- **O risco real.** Um trecho copiado, mesmo traduzido para Rust, faz o arquivo ser obra derivada.
  - A Apache-2.0 não pode sublicenciar esse trecho, e o OpenBot não dá esse direito ("No Other Rights").
  - Quem usar o Optimuslyss comercialmente infringiria a licença do OpenBot.
  - O projeto perderia a elegibilidade à SignPath.
- **Ler o código para escrever a análise** é uso permitido: estudo pessoal, sem aplicação comercial, e o Optimuslyss também não é comercial.
  - A `00` descreve o desenho com palavras próprias e não tem trechos de código (conferi). Ela cita caminhos e alguns números, como "32 mil caracteres" ou "500 caracteres e 256 por agente". Esses números são parâmetros, não expressão, mas copiar todos ao pé da letra enfraquece a prova de criação independente.
  - O risco é de **contaminação**. Um agente ou uma pessoa que leu o código tende a reproduzir nomes, mensagens de erro, textos de interface e prompts. É isso que a sala limpa evita.
- **Marca.** Citar "OpenBot" de forma factual em documentos e comparações é uso nominativo e aceitável. Não use o nome nem o logo do OpenBot no nome, no ícone ou na divulgação do Optimuslyss.
- **Patentes.** A licença dá patente só para usar o software do OpenBot. Não encontrei patente do OpenBot (não verifiquei a fundo; ver a seção 7).

**Práticas recomendadas.**

| Prática | Como |
|---|---|
| Quem pode ler `reference/` | Só quem escreve análises em prosa, como a `00` e futuras perguntas pontuais, e sempre registrando a pergunta e a resposta em `docs/`. Quem implementa (pessoa ou agente) **não** lê `reference/` nem o repositório do OpenBot no GitHub. Trabalha só a partir de `00`, `01`, `02` e `03`. |
| Pasta `reference/` | **Mover para fora de `~/projects/optimuslyss`** e para fora das pastas liberadas aos agentes que implementam, ou apagá-la quando a `00` estiver aprovada. A `00` guarda o commit (`ed585cf`) para reconferir depois. Hoje a pasta está dentro do projeto, e qualquer agente com acesso ao projeto a lê. O `.gitignore` impede o commit, mas não impede a leitura. |
| Declaração na PR | Um item obrigatório no template de PR: "Esta PR não contém código, testes, textos de interface, prompts, ícones nem esquemas copiados, traduzidos ou adaptados do OpenBot ou de outro software com licença incompatível com Apache-2.0. Se usei IA, revisei a saída." |
| Origem das contribuições | **DCO** (`Signed-off-by` em cada commit, verificado no CI) em vez de CLA. É simples, comum na Apache-2.0 e registra a responsabilidade de quem contribui. |
| Prompts e textos | Escrever os prompts de sistema e os textos de interface do zero, nunca "inspirados" num texto do OpenBot que alguém tenha aberto. |
| Registro | No `02-SRS`, citar a seção da `00` de onde veio cada ideia aproveitada (6.1). Isso documenta a criação independente. |
| Licenças das dependências | RNF-OSS-08 com `cargo-deny` e um verificador de licenças npm no CI. Bloquear PolyForm, BUSL, SSPL, "Commons Clause" e licenças sem licença definida. |

**O que muda no PRD.**
- **RNF-OSS-02:** acrescentar "a pasta de referência fica fora da pasta do projeto e das permissões dos agentes que implementam (EST-04)", DCO e o texto da declaração da PR.
- **Seção 9, risco "Copiar código do OpenBot":** a mitigação passa a incluir mover ou apagar `reference/` e usar DCO.

**Ponto fora do escopo, mas relevante para o Jean (incerto).** A licença do OpenBot só permite uso não comercial. O Jean usa o OpenBot, inclusive estes agentes, para desenvolver o ateliesys, que é um SaaS pago. Não sei se o app distribuído tem um termo próprio ou um plano pago que inclua uso comercial. O `NOTICE` só diz "For a commercial license, contact licenses@openbot.run". Vale o Jean conferir. Isso não afeta o Optimuslyss, que é gratuito.

---

## 2. Termos dos provedores para usar a assinatura via CLI

Casos analisados:
- **(a)** o app roda o CLI oficial, logado pelo usuário, na máquina dele;
- **(b)** o mesmo numa VPS do usuário, 24/7, acionado por rotinas e por mensagens do Telegram;
- **(c)** vários agentes do mesmo usuário usam a mesma assinatura ao mesmo tempo.

### 2.1 Quadro geral

| Provedor e acesso | (a) máquina do usuário | (b) VPS 24/7, rotinas, Telegram | (c) vários agentes, mesma assinatura |
|---|---|---|---|
| **Anthropic**, Claude Code com Pro/Max | **Permitido** (binário oficial sem modificação; login pelo fluxo da Anthropic) | **Incerto** | **Incerto**, aceitável em uso leve |
| **OpenAI**, Codex com ChatGPT Plus/Pro | **Permitido** | **Incerto**, mais perto de permitido | **Permitido**, dentro dos limites do plano |
| **OpenCode** (MIT) | **Permitido**. Vale a regra do provedor por trás. | **Incerto** (herda a regra do provedor) | **Incerto** (herda a regra do provedor) |
| **Google Antigravity** (`agy`) | **Permitido de forma expressa** (ACP e headless) | **Permitido** pela cláusula 6. O volume alto é incerto. | **Permitido** para um usuário só |

Em todos os provedores, o que é **proibido** é a mesma lista: ler, copiar, guardar ou repassar o token de sessão; usar um CLI modificado; usar o CLI como proxy de modelo para outro agente; dividir uma assinatura entre várias pessoas; e contornar limites de uso.

### 2.2 Anthropic (Claude Code)

**Fontes.**
- <https://code.claude.com/docs/en/legal-and-compliance>:
  - "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK."
  - "OAuth authentication is intended exclusively for purchasers of Claude Free, Pro, Max, Ultra, Team, and Enterprise subscription plans and is designed to support ordinary use of Claude Code and other native Anthropic applications."
  - "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow."
  - "Nor does it prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code"
  - "The Claude Code binary must not be modified."
  - "Anthropic reserves the right to take measures to enforce these restrictions and may do so without prior notice."
- <https://www.anthropic.com/legal/consumer-terms> (vigentes desde 8/10/2025). Entre os usos proibidos: "Except when you are accessing our Services via an Anthropic API Key or where we otherwise explicitly permit it, to access the Services through automated or non-human means, whether through a bot, script, or otherwise." E também: "You may not share your Account login information [...] with anyone else."
- <https://code.claude.com/docs/en/agent-sdk/overview>: "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK."
- <https://code.claude.com/docs/en/authentication>: para "CI pipelines, scripts, or other environments where interactive browser login isn't available", a Anthropic documenta o `claude setup-token`, um token OAuth de um ano.
- <https://code.claude.com/docs/en/channels>: um recurso oficial (prévia de pesquisa) que liga o Claude Code ao Telegram com login claude.ai, para uso "always-on".
- Licença do Claude Code (<https://github.com/anthropics/claude-code/blob/main/LICENSE.md>): "© Anthropic PBC. All rights reserved." Ou seja, é proprietário (afeta a pergunta 5).
- **[imprensa]** The Register, 20/02/2026 (<https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access>): uma versão anterior da página proibia usar tokens OAuth de assinatura "in any other product, tool, or service — including the Agent SDK". O OpenCode retirou o suporte à assinatura do Claude por "anthropic legal requests" (PR #18186, mesclada em 19/03/2026, <https://github.com/anomalyco/opencode/pull/18186>). Há relatos de bloqueio no servidor a partir de 9/01/2026 que não confirmei.

**Análise.**
- **(a) Permitido.** A página legal autoriza com todas as letras o usuário final que entra no binário sem modificação com a própria assinatura, inclusive quando outra plataforma hospeda o Claude Code. As condições são três:
  - o binário é o oficial e não foi modificado;
  - o login termina no fluxo da Anthropic;
  - o app não toca no token.
- **Dois pontos do PRD esbarram nessa regra:**
  - **"O app abre o fluxo de login do próprio CLI" (HUB-03).** Disparar o login do Claude a partir de um botão do Optimuslyss se parece com "offer Claude.ai login into their own applications". Mais seguro: para o Claude, o app só mostra como entrar (rodar `claude` num terminal e usar `/login`) e um botão "já entrei, verificar".
  - **"Ou via ACP" (HUB-03).** O Claude Code não fala ACP sozinho. Os adaptadores ACP existentes rodam sobre o Agent SDK, e a página do Agent SDK proíbe produtos de terceiros com login claude.ai sem aprovação. Com assinatura, o caminho é o binário `claude` como processo filho (modo não interativo com saída em JSON). Com API key, o Agent SDK e o ACP estão liberados.
- **(b) Incerto.**
  - Contra: a cláusula de "automated or non-human means" dos Consumer Terms só abre exceção para API key ou para o que a Anthropic "explicitly permit[s]". Uso 24/7 também pressiona o "ordinary, individual usage".
  - A favor: a própria Anthropic documenta o `setup-token` para scripts, o `claude -p` e o Channels com Telegram, sinais de que uso pessoal automatizado é tolerado.
  - Esses recursos são dela. Não há permissão escrita para um app de terceiros fazer o mesmo, e a Anthropic diz que pode agir "without prior notice". O risco é a conta do usuário ser limitada ou suspensa.
- **(c) Incerto, aceitável em uso leve.** Nada proíbe várias sessões da mesma pessoa. Muitos agentes em paralelo saem do "ordinary, individual usage" e batem no limite de uso.
- **`setup-token`:** o Optimuslyss **não** deve pedir, guardar nem repassar esse token, porque isso é "store, or intermediate [...] session tokens". Se o usuário o configurar no ambiente da própria VPS, é escolha dele, fora do app.

### 2.3 OpenAI (Codex)

**Fontes.**
- <https://openai.com/policies/terms-of-use> (vigentes desde 1º/01/2026):
  - "You may not share your account credentials or make your account available to anyone else"
  - É proibido "circumvent any rate limits or restrictions".
  - Não encontrei uma cláusula sobre bots ou scripts como a da Anthropic.
- <https://developers.openai.com/codex/auth>:
  - "Use API key authentication for programmatic Codex CLI workflows, such as CI/CD jobs. Don't expose Codex execution in untrusted or public environments."
  - "API keys are still the recommended default for automation."
  - Para máquina remota: "prefer device code authentication (beta) … run `codex login --device-auth`".
  - "Treat ~/.codex/auth.json like a password".
- <https://developers.openai.com/codex/app-server>:
  - "Codex owns the ChatGPT OAuth flow, persists tokens, and refreshes them automatically."
  - O modo `chatgptAuthTokens` é "experimental and intended for host apps that already own the user's ChatGPT auth lifecycle".
- <https://developers.openai.com/codex/pricing>: "ChatGPT Work and Codex share pricing, credits, and usage limits."
- Licença do Codex CLI: Apache-2.0 (<https://github.com/openai/codex>).
- **[imprensa, não confirmado]** O líder do Codex teria apoiado em público o uso da assinatura em ferramentas de terceiros.

**Análise.**
- **(a) Permitido.** O app-server foi feito para outros apps embutirem o Codex, e o login fica com o próprio Codex.
- **(b) Incerto, mais perto de permitido.** O login por device code numa VPS está documentado e nenhum termo proíbe. Mas a OpenAI recomenda API key para automação e pede para não expor o Codex em ambiente "untrusted or public". A instância precisa de login forte (SRV-01) e de lista de permitidos (SRV-03).
- **(c) Permitido** dentro dos limites do plano. O próprio Codex orquestra agentes em paralelo.
- **Não usar** o modo `chatgptAuthTokens`, porque nele o app passaria a guardar o token.

### 2.4 OpenCode

**Fontes.**
- Licença MIT: <https://github.com/anomalyco/opencode/blob/dev/LICENSE>. O repositório agora fica em `anomalyco`.
- <https://opencode.ai/legal/terms-of-service> (vigentes desde 25/11/2026), que valem para os serviços hospedados do OpenCode, não para o binário aberto:
  - "You will only use the Services for your own internal use, and not on behalf of or for the benefit of any third party"
  - Proíbe quem "uses multiple accounts to circumvent usage limits".
- <https://opencode.ai/docs/providers/>:
  - Claude: "Claude Agent runs Claude Code on your machine, so install Claude Code [...] and sign in first."
  - ChatGPT: "Use a ChatGPT Plus or Pro plan instead of an OpenAI API key."
  - Copilot: "device OAuth".
- <https://opencode.ai/docs/acp/>: "`opencode acp` runs OpenCode as an Agent Client Protocol agent."

**Análise.**
- O OpenCode é um intermediário. Rodá-lo é **permitido** (MIT), mas cada modelo por trás traz a regra do seu provedor:
  - Claude, por meio do Claude Code: regras da 2.2;
  - ChatGPT: regras da 2.3;
  - GitHub Copilot: **termos não revisados**.
- **Proibir** plugins de login de terceiros que reaproveitam o OAuth de outro provedor, como o `opencode-anthropic-auth`. É exatamente o que a Anthropic e o Google vetam.
- O OpenCode não avisa sobre os termos dos provedores. O Optimuslyss deve avisar.

### 2.5 Google Antigravity (`agy`)

**Fontes.**
- <https://antigravity.google/terms> (sem data visível), cláusula 6:
  - É proibido "(a) using entitlements or credentials (such as OAuth tokens) provided by the Antigravity service directly within third-party software, tools, or services outside the official Antigravity runtime; (b) modifying or bypassing the Antigravity runtime, or repurposing the Antigravity harness to act as a raw model proxy for an external agent loop or inference backend; or (c) sharing, pooling, or reselling individual entitlements across multiple users."
  - É permitido "running the unmodified Antigravity harness through its supported interfaces—such as wrapping it with a third-party user interface (e.g., via agent client protocol), calling it as a tool or subagent from another harness, using the Antigravity CLI in headless mode [...]—is permitted".
- <https://antigravity.google/docs/cli/acp/> ("`agy acp` starts an Agent Client Protocol (ACP) server") e <https://antigravity.google/docs/cli/headless> ("Headless mode uses your cached credentials. Authenticate once with an interactive `agy` session first.").
- <https://antigravity.google/docs/plans>:
  - "Google Workspace plans don't include Antigravity plans or higher rate limits."
  - "Usage limits for this service are subject to modification."
- Gemini CLI, que entraria pelo adaptador ACP genérico (<https://github.com/google-gemini/gemini-cli/blob/main/docs/resources/tos-privacy.md>): "Directly accessing the services powering Gemini CLI [...] using third-party software, tools, or services [...] is a violation of applicable terms and policies."

**Análise.**
- É o provedor com a regra mais clara: embrulhar o `agy` por ACP ou chamá-lo em modo headless é **permitido de forma expressa**.
- **(a) e (b) permitidos.** O volume muito alto pode cair em "abuse" e é incerto.
- **(c) permitido** para um usuário só. É proibido dividir entre várias pessoas (6(c)) e usar o `agy` como proxy de modelo para o loop de outro agente (6(b)).
- **Atenção ao HUB-06.** Se o "coordenador" do Optimuslyss mandar prompts crus ao `agy` só para obter tokens de modelo, sem usar o agente dele, isso pode ser lido como "raw model proxy". O `agy` deve entrar como **agente** que faz a tarefa, não como um endpoint de modelo.
- Avisar que contas Google Workspace não têm plano Antigravity.

### 2.6 O que o app precisa avisar ou impedir

**Impedir no núcleo (Rust), não só na interface:**
1. Ler, copiar, sincronizar ou exportar arquivos e variáveis de credenciais dos CLIs, como `~/.claude/.credentials.json`, `~/.codex/auth.json`, `CLAUDE_CODE_OAUTH_TOKEN` e os caches do `agy`. Nada de "copiar o login para a VPS". O ROT-04 já diz isso; estender a regra ao HUB-03 e ao SRV-01.
2. Rodar um CLI modificado, falsificar a identidade de cliente ou cabeçalhos, ou usar plugins de terceiros que reaproveitam o OAuth de um provedor.
3. Deixar pessoas além do dono acionarem agentes que rodam com assinatura, pelo Telegram, pela web ou por webhook.
4. Contornar limites de uso, por exemplo trocando de conta automaticamente ao bater na cota. O pool de contas já está vetado na `00`.
5. Usar um CLI de assinatura como proxy de modelo para outro agente (Antigravity 6(b)).

**Avisar:**
1. Ao ligar cada CLI: o termo do provedor em uma frase, com link e "lido em AAAA-MM-DD", e o risco de limitação ou suspensão da conta, que é **do usuário**.
2. Ao criar uma rotina 24/7 ou ligar o Telegram a um agente com assinatura do **Claude** ou do **Codex**: "Este provedor recomenda API key para automação." Oferecer trocar para API key.
3. Ao rodar mais agentes em paralelo do que o limite da assinatura: mostrar quantos estão rodando e o limite configurado.
4. Contas Google Workspace no Antigravity.

**O que muda no PRD.**
- **HUB-03:**
  - Claude com assinatura só pelo binário `claude` (sem Agent SDK nem ACP), com o login feito pelo usuário no terminal. O app só detecta o login e não dispara o login do Claude.
  - Para Codex e `agy`, o app pode disparar o login do próprio CLI (app-server e device code são documentados).
  - Acrescentar "o app nunca lê nem guarda os arquivos de credenciais dos CLIs".
  - Acrescentar uma tela de aviso de termos por provedor.
- **HUB-05:** o catálogo versionado ganha, por provedor, o estado dos termos (permitido, incerto ou bloqueado por caso), a fonte e a data. Assim dá para mudar sem nova versão, como a lista de versões bloqueadas.
- **HUB-06:** limite de agentes simultâneos por assinatura, configurável. Sugiro 2 como padrão; esse número é escolha nossa, não vem dos termos. O `agy` entra como agente, não como endpoint de modelo.
- **ROT-04 e SRV-01:** no modo servidor, as rotinas usam **API key por padrão**. Uma assinatura de Claude ou Codex só entra por escolha explícita, com o aviso 2. O Antigravity não precisa do aviso.
- **SRV-03:** a lista de permitidos só aceita contas do dono da instância. Se houver mais alguém, os agentes que essa pessoa aciona precisam rodar com API key.
- **CUS-03:** a pausa ao chegar a 100% nunca troca de conta para continuar.
- **Seção 9:** trocar "Termos dos provedores proíbem usar a assinatura..." pelo quadro da 2.1.
- **Marca:** usar os nomes dos provedores só em texto. Não usar logos de Anthropic, OpenAI ou Google sem conferir as regras de marca de cada um (não revisadas).

---

## 3. WhatsApp

### 3.1 Assistente de IA pessoal pela API oficial (WhatsApp Business Platform)

**Status: incerto, mais perto de proibido.** No Brasil, a cláusula está suspensa pelo CADE, mas o caso segue em disputa judicial.

**Fontes.**
- **Meta Terms for WhatsApp Business Platform**, <https://www.facebook.com/legal/Meta-Terms-for-WhatsApp-Business-Platform> (o antigo `whatsapp.com/legal/business-solution-terms` redireciona para cá), última alteração em 23/09/2026, seção 4.7 "AI Providers":
  - "Providers and developers of artificial intelligence or machine learning technologies, including but not limited to [...]"
  - A versão em português cita plataformas de IA generativa e "assistentes de inteligência artificial de uso geral", "conforme determinado pela Meta a seu exclusivo critério".
  - Esses "are strictly prohibited from accessing or using the WhatsApp Business Platform", "direta ou indiretamente", quando essas tecnologias são a "primary (rather than incidental or ancillary) functionality".
  - **[imprensa]** Vale para novos usuários da API desde 15/10/2025 e para todos desde 15/01/2026 (TechCrunch, 18/10/2025, <https://techcrunch.com/2025/10/18/whatssapp-changes-its-terms-to-bar-general-purpose-chatbots-from-its-platform>).
- **WhatsApp Business Messaging Policy**, <https://business.whatsapp.com/policy> (23/09/2026):
  - "You may use automation when responding during the 24-hour window"
  - Respostas automáticas exigem "prompt, clear, and direct escalation paths" para uma pessoa.
  - Exige opt-in de quem recebe.
- **Preços**, <https://developers.facebook.com/documentation/business-messaging/whatsapp/pricing>:
  - "Effective July 1, 2025 – Meta charges on a per-message basis".
  - Desde 1º/10/2026, "Meta resumed charging, on a per-message basis, for messages that were previously free", com "one free tier of 1,000 delivered service messages per month" por número.
  - Fora da janela de 24h, só mensagens de template, que são pagas.
  - Provedores de IA têm uma política de preços à parte.
- **Números**, <https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/phone-numbers/>: "Numbers already in use with WhatsApp cannot be registered unless they are deleted first." Ou seja, é preciso um **segundo número**.
- **CADE (Brasil) [imprensa, não confirmei no site do CADE nem no processo]:**
  - Em janeiro de 2026, o CADE abriu inquérito e mandou suspender a regra no Brasil como medida preventiva.
  - Em 4/03/2026, o tribunal do CADE manteve a medida por unanimidade até a decisão final (CNN Brasil, <https://www.cnnbrasil.com.br/economia/negocios/cade-mantem-medida-preventiva-que-obriga-meta-a-permitir-chatbots-de-ia-no-whatsapp/>).
  - Houve decisões da Justiça Federal suspendendo a multa diária (TecMundo, <https://www.tecmundo.com.br/mercado/412842-justica-federal-suspende-multa-de-r-250-mil-do-cade-contra-o-whatsapp.htm>; Olhar Digital, <https://olhardigital.com.br/2026/01/23/pro/justica-suspende-decisao-do-cade-contra-meta-sobre-ia-no-whatsapp/>).
  - Não sei qual é o estado do caso hoje.

**Análise.**
- O dono da instância seria o "negócio", e a função principal do bot é um assistente de IA de uso geral. Isso bate com o texto: "uso geral", "primary functionality", "directly or indirectly", "sole discretion".
- Não existe exceção para uso pessoal ou de uma pessoa só.
- O argumento contrário é que o dono **usa** IA, não é **provedor** de IA para o público. Nenhuma FAQ oficial resolve esse caso (não encontrei).
- Para um projeto open source, o problema dobra: o Optimuslyss distribuiria uma integração cuja finalidade é exatamente a que a cláusula mira.
- **Custo e atrito para o usuário:**
  - app próprio na Meta e portfólio de negócio;
  - segundo número;
  - mensagens de atendimento pagas acima de 1.000 por mês;
  - resultados de rotinas enviados fora da janela de 24h exigem template aprovado e pago.

### 3.2 Bibliotecas não oficiais (Baileys, whatsapp-web.js)

**Status: proibido.**

**Fontes.**
- **WhatsApp Terms of Service**, <https://www.whatsapp.com/legal/terms-of-service> (vigentes desde 4/01/2021):
  - "You must access and use our Services only for legal, authorized, and acceptable purposes."
  - Proíbe comunicações "such as bulk messaging, auto-messaging, auto-dialing, and the like".
  - Proíbe "directly, indirectly, through automated or other means, access, use, copy, adapt, modify [...]".
- Versão do Espaço Econômico Europeu: <https://www.whatsapp.com/legal/terms-of-service-eea>.
- whatsapp-web.js (<https://github.com/pedroslopez/whatsapp-web.js>): "WhatsApp does not allow bots or unofficial clients on their platform, so this shouldn't be considered totally safe."

**Análise.** Um cliente não oficial que responde sozinho é "auto-messaging" por meio não autorizado. A punição recai sobre o número, que nesse caso seria o WhatsApp **pessoal** do usuário. Não confirmei casos de banimento em fonte oficial, mas as próprias bibliotecas avisam do risco.

### 3.3 Recomendação

- **Retirar o SRV-04 do roadmap** até uma destas três coisas acontecer:
  1. a Meta publicar uma exceção para uso pessoal;
  2. a suspensão no Brasil virar decisão final;
  3. o projeto obter uma resposta escrita da Meta.

  O Telegram cobre o caso de uso sem esses riscos.
- Se o Jean quiser manter o WhatsApp mesmo assim:
  - só pela Cloud API oficial;
  - desligado por padrão e marcado como "experimental, por sua conta e risco";
  - com o app da Meta, o portfólio e o número **do próprio usuário**, sendo o número um segundo número;
  - só respondendo dentro da janela de 24h, sem templates proativos;
  - com o aviso da cláusula 4.7 e do custo na tela de configuração.
- **Nunca** incluir Baileys, whatsapp-web.js ou outra biblioteca que imite o WhatsApp Web, nem como plugin da comunidade listado pelo projeto.

**O que muda no PRD.**
- **SRV-04:** muda de P (pós-MVP) para "bloqueado por política", com os gatilhos acima.
- **Seção 9:** o risco do WhatsApp passa a citar a cláusula 4.7, o CADE, o custo desde 1º/10/2026 e o segundo número.
- **Seção 10.5:** levar a decisão ao Jean.

---

## 4. Telegram Bot API

**Status: permitido, com condições.**

**Fontes.**
- **Bot Developer Terms**, <https://telegram.org/tos/bot-developers> (sem data visível):
  - Seção 4: "all TPA must be bound by a privacy policy that is easily accessible to their users". "This Standard Policy applies by default to all TPA that don't provide a privacy policy of their own".
  - Seção 4.3: "You agree not to use your TPA to collect, store, aggregate or process data beyond what is essential". Proíbe coleta de dados "aimed at creating large datasets, machine learning models and AI products".
  - Seção 10: violações "may result in a temporary or a permanent ban".
- **Política padrão para bots**: <https://telegram.org/privacy-tpa>.
- **Termos gerais**: <https://telegram.org/tos>. Não falam de IA.
- **Limites**, <https://core.telegram.org/bots/faq>:
  - "In a single chat, avoid sending more than one message per second."
  - Em grupos, no máximo 20 mensagens por minuto.
  - Download pelo bot só para arquivos "of up to 20 MB in size". Upload até 50 MB.
- **Servidor local da Bot API**, <https://core.telegram.org/bots/api>: "Download files without a size limit." e "Upload files up to 2000 MB."

**Análise.**
- Nada proíbe um bot que conversa com IA de terceiros.
- **Política de privacidade:** a política padrão do Telegram vale se o bot não tiver uma própria. Ela não descreve o envio das mensagens para Anthropic, OpenAI ou Google. Mesmo com o dono como único usuário, é mais seguro o Optimuslyss trazer um modelo de política curto que o usuário liga ao bot pelo BotFather.
- **Treino:** as mensagens do Telegram não podem alimentar treino nem ajuste fino de modelos. As memórias do agente servem à função e são aceitáveis; um export para treino não é.
- **Arquivos (SRV-03):** acima de 20 MB, o bot não baixa pela API comum. O app deve avisar ou oferecer o servidor local da Bot API no modo VPS.
- **Segurança:** as conversas com bots não têm criptografia de ponta a ponta e passam pelos servidores do Telegram. O usuário não deve mandar senhas nem chaves pelo bot; o app pode recusar e apagar mensagens que pareçam segredos. A lista de permitidos deve usar o **ID numérico** do usuário, que não muda, e não o @nome, que pode mudar.

**O que muda no PRD.**
- **SRV-03:**
  - lista de permitidos por ID numérico e só com contas do dono (ver a pergunta 2);
  - modelo de política de privacidade do bot;
  - limite de 1 mensagem por segundo por conversa, com fila;
  - limite de 20 MB com aviso;
  - aviso de que o canal não tem criptografia de ponta a ponta;
  - nenhum uso das mensagens para treino.
- **RNF-SEG-01:** o token do BotFather é segredo e já está coberto.

---

## 5. SignPath Foundation

**Status: permitido, com ajustes.** Nada no PRD conflita de frente com os termos, mas três pontos precisam de cuidado: CLIs proprietários, componentes não OSI e o texto da 7.6.

**Fontes.** <https://signpath.org/terms>, lida em 2026-12-03:
- "The project must not contain malware or potentially unwanted programs."
- Licença "OSI-approved Open Source license without commercial dual-licensing for all components". Nenhum componente proprietário, com exceção das bibliotecas de sistema (no sentido da seção 1 da GPL v3).
- "The project must already be released in the form that should be signed."
- "The team must only sign software artifacts built from their own source code." Binários de projetos abertos de terceiros podem ir sem assinatura dentro de um pacote assinado.
- Sem ferramentas de invasão: nada que explore vulnerabilidades ou contorne medidas de segurança.
- Dados enviados a sistemas que o usuário não escolheu exigem política de privacidade exibida na instalação e opção para desligar. Não alterar o sistema "without proper warnings". O instalador deve "include instructions or automated facilities for uninstallation".
- "All team members must use multi-factor authentication [...]"
- Texto de atribuição: "Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)".
- "Binary artifacts must be built from source code in a verifiable way."
- **Só a seção "Code of conduct" está marcada como rascunho.** As condições não estão. A página não tem data nem versão e não cita Linux, macOS nem contêineres, só "MSI installers" e "DLL files".

**Análise por ponto do PRD.**

| Ponto | Conflito? | Por quê e o que fazer |
|---|---|---|
| **App baixar CLIs de terceiros** | **Sim, se for embutido. Incerto, se for baixado depois.** | Claude Code ("All rights reserved") e Antigravity são **proprietários**. Embuti-los no instalador assinado quebra a regra "no proprietary component". Codex (Apache-2.0) e OpenCode (MIT) poderiam ir, mas sem a assinatura do projeto. Baixar em tempo de execução não é proibido pelo texto, mas instalar software de terceiros sem pedido claro se parece com "potentially unwanted programs" e com mudança no sistema sem aviso. **MVP:** só detectar o CLI que o usuário instalou e mostrar o link oficial de instalação. Se um dia o app baixar CLIs, que seja por clique do usuário, direto do fornecedor, com hash conferido, licença mostrada, dentro da pasta do app e removido pelo desinstalador. |
| **Modo servidor (Docker)** | Não | A SignPath não cobre contêineres. A imagem não entra no pedido. Assinar a imagem com Sigstore/cosign e publicar checksums (a 7.6 já prevê isso para o Linux). |
| **Agentes rodam comandos** | Não | É uma ferramenta de uso geral, não de invasão. Não incluir no projeto skills, prompts ou ferramentas de exploração de vulnerabilidades. |
| **Envio de dados a provedores e ao Telegram** | Não | São sistemas escolhidos pelo usuário. Ainda assim, a frase pronta da SignPath ("This program will not transfer any information to other networked systems...") **não** serve. Precisa de política de privacidade própria, exibida no instalador (7.4 já prevê). |
| **WebView2 no Windows** | Incerto | O runtime do WebView2 é da Microsoft e proprietário. Ele vem com o Windows 11 e com a maioria dos Windows 10, o que tende a enquadrá-lo como biblioteca de sistema. Não embutir o instalador offline do WebView2. Usar o modo que usa o do sistema ou baixa o oficial. Confirmar com a SignPath. |
| **Ícones, fontes e logos** | Atenção | O texto exige licença OSI para todos os componentes. **CC-BY não é licença OSI.** Preferir ícones e fontes com licença OSI, como Lucide (ISC) e fontes OFL-1.1. Logos de provedores são marcas: não colocar no pacote sem conferir. |
| **Time de uma pessoa** | Não | Os papéis podem ser da mesma pessoa. O Jean precisa de MFA no GitHub e na SignPath (já pendente na seção 10.4 do PRD). |
| **Texto da 7.6** | Corrigir | O PRD diz que a página está "marcada como rascunho". Só o código de conduta está. |

**O que muda no PRD.**
- **7.6:**
  - corrigir a nota do rascunho;
  - acrescentar "RNF-OSS-09: o pacote assinado não inclui nenhum CLI de provedor; CLIs proprietários nunca são distribuídos pelo projeto";
  - acrescentar "RNF-OSS-10: ícones, fontes e outros ativos só com licença OSI ou de domínio público; nenhum CC-BY";
  - acrescentar a regra do WebView2;
  - acrescentar a assinatura da imagem Docker com cosign.
- **HUB-03:** "o app não instala CLIs no MVP; só detecta e aponta o instalador oficial".
- **RNF-OSS-06:** sem mudança. Já cobre aviso, política e desinstalador.

---

## 6. Resumo das mudanças no PRD

| ID | Mudança | Pergunta |
|---|---|---|
| HUB-03 | Claude por assinatura só pelo binário `claude`, sem Agent SDK nem ACP; o login do Claude é feito pelo usuário no terminal; o app nunca lê arquivos de credenciais; aviso de termos por provedor; no MVP o app não instala CLIs | 2, 5 |
| HUB-05 | Estado dos termos por provedor no catálogo versionado, com fonte e data | 2 |
| HUB-06 | Limite de agentes simultâneos por assinatura; o `agy` entra como agente, não como proxy de modelo | 2 |
| ROT-04, SRV-01 | Modo servidor usa API key por padrão; assinatura de Claude ou Codex só com escolha explícita e aviso | 2 |
| CUS-03 | Nunca trocar de conta para contornar cota | 2 |
| SRV-03 | Lista de permitidos por ID numérico e só com contas do dono; política de privacidade do bot; limites de 1 mensagem por segundo e de 20 MB; aviso sobre a falta de criptografia de ponta a ponta; nada de treino | 2, 4 |
| SRV-04 | Bloqueado por política até haver exceção, decisão final no Brasil ou resposta da Meta; nunca bibliotecas não oficiais | 3 |
| 7.6 | Corrigir a nota do rascunho; novos RNF-OSS-09 (sem CLIs) e RNF-OSS-10 (ativos OSI); regra do WebView2; cosign | 5 |
| RNF-OSS-02 | `reference/` fora do projeto e das permissões dos agentes; DCO; texto da declaração da PR | 1 |
| Seção 9 | Atualizar os riscos de termos de provedores, WhatsApp e sala limpa | 1, 2, 3 |

## 7. O que não consegui confirmar

- O estado atual do caso no CADE e na Justiça Federal sobre a cláusula de IA do WhatsApp no Brasil. Só li imprensa, até março de 2026.
- Se existe exceção oficial da Meta para uso pessoal, ou outros países isentos.
- Os termos do GitHub Copilot (provedor possível pelo OpenCode) e as regras de marca de Anthropic, OpenAI e Google.
- A Usage Policy da Anthropic (<https://www.anthropic.com/legal/aup>), que não li.
- A data dos termos do Antigravity e da página de termos da SignPath. Nenhuma das duas mostra data.
- Se a SignPath trata o WebView2 como biblioteca de sistema.
- Relatos de bloqueio no servidor contra ferramentas de terceiros que usam a assinatura do Claude, de janeiro e abril de 2026 (só imprensa).
- O apoio público do líder do Codex ao uso da assinatura em ferramentas de terceiros (só imprensa).
- Casos de banimento por bibliotecas não oficiais do WhatsApp em fonte oficial.
- Se o OpenBot tem patentes, e se o app OpenBot distribuído tem um termo de uso comercial além da PolyForm.
