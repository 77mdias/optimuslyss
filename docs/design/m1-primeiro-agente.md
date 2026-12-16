# Design do M1: primeiro agente (provedores, conversa e custo)

| Campo | Valor |
|---|---|
| Status | Proposto (revisão do Jean) |
| Data | 2026-12-16 |
| Dono | Design (Lyra) |
| Para | Frontend (implementação), QA (estados e fluxos), Arquitetura e Backend (lacunas de contrato, seção 13) |
| Base | `01-PRD.md` v0.4 (HUB-01, HUB-02, HUB-05, CUS-01, CUS-02, 7.5), `02-SRS.md` (ADR-02, ADR-03, 7.1 a 7.3, 8.4, 8.6), `03-MAPA-DE-FLUXO.md` §1.2 e §1.3, `04-ROADMAP-MVP.md` M1, `spikes/S-02-casca.md` (folga de memória) |

Este documento descreve **como o M1 é sentido e usado**. Quem implementa não deve precisar inventar comportamento: se algo não está aqui, é lacuna, e vai para a seção 13 ou 15.

Não contém material do OpenBot. Nada foi consultado dele (sala limpa, RNF-OSS-02).

---

## 1. Escopo

**Dentro do M1:**
- Casca do app com navegação mínima, que já reserva lugar para os módulos seguintes.
- Primeira abertura (sem provedor, com servidor local detectado).
- Provedores: adicionar por API key (Anthropic, OpenAI, Google Gemini, OpenRouter, OpenAI-compatível com URL base), testar, ver modelos, remover; Ollama e LM Studio detectados sozinhos ou por endereço manual.
- Conversa: lista de conversas, streaming, parar, trocar modelo e nível de raciocínio no meio da conversa, tokens e custo por mensagem, erros no meio do streaming, Markdown e blocos de código.
- Painel de custo: por dia e por modelo/provedor, tokens de entrada, saída, cache e raciocínio, custo estimado com a data da tabela de preços, locais com custo zero, "custo desconhecido".
- Configurações mínimas que o M1 exige: idioma (pt-BR e en, PRD 7.5), tema, moeda (CUS-02) e o estado do catálogo (HUB-05, data dos preços).
- Tokens de design iniciais (seção 11), semente do design system.

**Fora do M1** (não desenhar, não implementar): agentes, projetos, biblioteca, workflows, rotinas, CLIs logados, equipes, orçamentos, modo servidor, anexos. Ideias que surgiram estão na seção 14.

### Critério de saída do marco, traduzido em telas

| Demo do roadmap | Onde acontece |
|---|---|
| Colar uma API key, ver o teste passar e a lista de modelos | 5.3 Adicionar provedor → 5.2 Detalhe do provedor |
| Conversar com streaming | 5.6 Conversa |
| Trocar de modelo no meio da conversa | 5.6.4 Seletor de modelo + divisor "modelo trocado" |
| Painel com tokens e custo por dia e por modelo, com a data da tabela de preços | 5.7 Custos |
| Ollama local aparece sozinho com custo zero | 5.1 estado B, 5.4 Locais, 5.7 linha "local" |
| Nenhum segredo aparece na tela fora do campo de digitação | 5.3 regras do campo, 5.2 só `••••a1b2`, 9 erros sem segredo |

---

## 2. Princípios desta especificação

1. **Ferramenta de trabalho, densa e calma.** Texto antes de enfeite. Bordas finas fazem a separação; sombra só em camadas flutuantes. Uma cor de destaque, usada com parcimônia. Nada de gradiente, brilho, mascote ou "✨". O conteúdo do modelo é o protagonista; a interface fica quieta em volta.
2. **O custo é sempre visível e sempre honesto.** Todo número de dinheiro é "estimado", tem a data da tabela ao alcance de um foco ou clique, e nunca vira zero quando não se sabe: "custo desconhecido" é um estado próprio.
3. **Segredo só existe no campo de digitação.** Depois de salvo, a chave é `••••` + 4 últimos caracteres, em toda a interface, para sempre.
4. **Estado nunca só por cor.** Todo estado tem ícone e texto.
5. **Pouco peso.** A casca já gasta 145–213 MiB de PSS (S-02). Nenhuma biblioteca de gráfico, de realce de sintaxe ou de animação no M1; o que der para fazer com CSS e Radix, faz-se assim.

---

## 3. Fluxo do usuário

### 3.1 Do zero à primeira resposta (caminho feliz e exceções)

```mermaid
flowchart TD
  OPEN["Abre o app"] --> HELLO{"app.hello respondeu?"}
  HELLO -->|"não, 10 s"| FATAL["5.0 Tela 'O núcleo não respondeu'<br/>Tentar de novo"]
  FATAL --> HELLO
  HELLO -->|"sim"| LOAD["provider.list + provider.detect_local<br/>em paralelo (esqueleto na tela)"]
  LOAD --> HAS{"Há provedor conectado<br/>ou local rodando?"}
  HAS -->|"nenhum"| EMPTY["5.1-A Comece por um modelo"]
  HAS -->|"só local detectado"| LOCALREADY["5.1-B Nova conversa já com<br/>modelo local + aviso 'custo zero'"]
  HAS -->|"já configurado"| LAST["Última conversa aberta<br/>(ou nova, se não houver)"]
  EMPTY -->|"Adicionar API key"| ADD["5.3 Diálogo Adicionar provedor"]
  EMPTY -->|"Procurar de novo / Informar endereço"| DETECT["5.4 Detecção local"]
  DETECT -->|"achou"| LOCALREADY
  DETECT -->|"não achou"| EMPTY
  ADD -->|"Testar e salvar"| TEST{"Teste da chave"}
  TEST -->|"ok"| DETAIL["5.2 Detalhe do provedor:<br/>Conectado + lista de modelos"]
  TEST -->|"401/403/429/rede/cofre"| ADDERR["Erro no diálogo, nada salvo<br/>(chave continua no campo)"]
  ADDERR --> ADD
  DETAIL -->|"Começar conversa"| CHAT["5.6 Conversa nova com<br/>um modelo deste provedor"]
  LOCALREADY --> CHAT
  LAST --> CHAT
  CHAT -->|"Enviar"| STREAM["Streaming da resposta"]
  STREAM -->|"fim"| DONE["Mensagem com modelo,<br/>tokens e custo"]
  STREAM -->|"Esc / Parar"| STOPPED["Texto parcial mantido,<br/>marcado 'parada por você'"]
  STREAM -->|"erro"| ERR["Texto parcial mantido +<br/>erro inline com ação"]
  DONE --> COST["5.7 Custos: dia, modelo,<br/>data da tabela de preços"]
```

### 3.2 Ciclo de vida de uma resposta (para a interface e para os testes)

```mermaid
stateDiagram-v2
  [*] --> waiting: chat.send ok (task_id)
  waiting --> streaming: primeiro delta (text ou reasoning)
  waiting --> slow: 30 s sem delta
  slow --> streaming: primeiro delta
  waiting --> failed: erro antes do primeiro delta
  slow --> failed: erro
  streaming --> done: task.updated status=done
  streaming --> stopped: usuário parou (task.cancel)
  waiting --> stopped: usuário parou
  slow --> stopped: usuário parou
  streaming --> failed: task.updated status=failed
  done --> [*]
  stopped --> [*]
  failed --> [*]
```

| Estado | O que a tela mostra | Leitor de tela |
|---|---|---|
| `waiting` | Cabeçalho da resposta com o modelo; no corpo, "Pensando…" com 3 pontos estáticos (ou animados, ver 10) | nada |
| `slow` | Linha extra: "Ainda esperando a {{vendor}}." Para modelo local: "O {{vendor}} pode estar carregando o modelo na memória; a primeira resposta demora mais." | anuncia uma vez (status) |
| `streaming` | Texto chegando em lotes, cursor de bloco no fim, botão Enviar vira Parar | nada (ver 6) |
| `done` | Rodapé com tokens e custo | "Resposta pronta." |
| `stopped` | Texto parcial + etiqueta "Parada por você"; rodapé com o que o provedor informou | "Geração parada." |
| `failed` | Texto parcial (se houver) + bloco de erro com ação | erro em `role="alert"` |

---

## 4. Navegação e arquitetura de informação

### 4.1 Casca

```
┌────┬──────────────────────┬──────────────────────────────────────────────┐
│ ◇  │ Conversas        [+] │  Título da conversa            [modelo ▾]    │
│    │ ──────────────────── │ ──────────────────────────────────────────── │
│ [M]│ HOJE                 │                                              │
│Conv│ ▸ Revisar contrato…  │        (mensagens, largura máx. 760 px)      │
│    │   Plano de testes    │                                              │
│    │ ONTEM                │                                              │
│    │   Script de backup   │                                              │
│    │                      │                                              │
│ ── │                      │                                              │
│ [P]│                      │ ┌──────────────────────────────────────────┐ │
│Prov│                      │ │ Escreva uma mensagem…                    │ │
│ [C]│                      │ │ [Claude Sonnet ▾] [Raciocínio: médio ▾] ⏎│ │
│Cust│                      │ └──────────────────────────────────────────┘ │
│ [S]│                      │                                              │
└────┴──────────────────────┴──────────────────────────────────────────────┘
 rail   coluna de lista         área de conteúdo
 64 px  280 px
```

(Os marcadores `[M]`, `[P]`, `[C]`, `[S]` são só do wireframe; a implementação usa os ícones Lucide da tabela 4.2.)

- **Barra lateral (rail), 64 px**, sempre visível, `<nav aria-label="Principal">`. Cada item: ícone 20 px + rótulo de 12 px embaixo. Item ativo: fundo `--accent-soft`, ícone e texto `--accent`, e `aria-current="page"`.
- **Coluna de lista, 280 px**: existe em Conversas e Provedores. Em Custos e Configurações a área de conteúdo ocupa tudo.
- **Área de conteúdo**: cabeçalho de 48 px + corpo rolável.
- Tauri: janela com `minWidth: 800`, `minHeight: 560`; zoom da webview ligado (`Ctrl` `+`/`-`/`0`).

### 4.2 Itens da barra lateral

Dois grupos, para que os módulos seguintes entrem sem reordenar o que o usuário já aprendeu:

| Grupo | Item no M1 | Ícone (Lucide) | Rota | Depois entram aqui |
|---|---|---|---|---|
| Topo: **trabalho** | Conversas | `MessagesSquare` | `/chat/:threadId?` | Projetos, Agentes, Biblioteca, Workflows, Rotinas (ordem a decidir no M3) |
| Base: **sistema** | Provedores | `PlugZap` | `/providers/:providerId?` | — |
| Base: sistema | Custos | `Coins` | `/costs` | Orçamentos (M6) vira aba dentro de Custos |
| Base: sistema | Configurações | `Settings` | `/settings` | — |

- Acima do grupo de trabalho fica uma **vaga de 40 px vazia** para o seletor de instância ("este computador" / "minha VPS", SRV-02, M7). No M1 ela mostra só o símbolo do app (`aria-hidden`), sem ação.
- Rotas pelo TanStack Router (ADR-02). A última rota visitada é lembrada entre aberturas (`settings.ui.last_route`); a conversa aberta faz parte da rota.

### 4.3 Responsivo

Larguras em px de CSS (com zoom de 200% numa janela de 1280, a página tem 640 px; tudo precisa funcionar ali):

| Largura | Comportamento |
|---|---|
| ≥ 1100 | Rail + lista (280) + conteúdo |
| 720–1099 | Lista vira gaveta sobreposta (`Sheet` da esquerda), aberta pelo botão `PanelLeft` no cabeçalho ("Mostrar conversas"); fecha ao escolher um item, com Esc ou clique fora |
| < 720 | Igual, e o rail perde os rótulos (só ícone, com `aria-label` e tooltip) |
| `pointer: coarse` | Alvos de toque sobem de 32 para 44 px (`--control-h`), já pensando no navegador do modo servidor |

A área de mensagens tem largura máxima de 760 px, centralizada; tabelas do painel de custo rolam na horizontal dentro do próprio contêiner, nunca a página inteira.

### 4.4 Regiões e ordem de foco

Ordem do Tab: rail → lista → cabeçalho do conteúdo → corpo → compositor. `F6` / `Shift+F6` pula entre regiões (rail, lista, conversa, compositor), padrão de app desktop. Cada região é um *landmark* com nome: `nav "Principal"`, `nav "Conversas"`, `main`, `form "Nova mensagem"`.

Link "Pular para a mensagem" é o primeiro elemento focável, visível só com foco.

---

## 5. Telas

Convenção: chaves de texto no formato `area.tela.elemento`, interpolação com nomes (`{{model}}`), plurais pelo i18next (`_one` / `_other`). Os nomes de provedor e de modelo nunca são traduzidos. Só pt-BR aqui; o inglês é escrito a partir das chaves.

### 5.0 Casca: conectando e falha do núcleo

**Objetivo:** nunca mostrar tela branca nem erro técnico.

| Estado | Visual | Texto (chave → pt-BR) |
|---|---|---|
| Conectando (até 10 s) | Rail e colunas em esqueleto (blocos `--surface-sunken`, sem brilho animado) | `app.boot.connecting` → "Abrindo…" (visualmente oculto, em `role="status"`) |
| Falhou | Tela centrada, ícone `TriangleAlert`, título, texto, botão | `app.boot.failed.title` → "O núcleo do app não respondeu" · `app.boot.failed.body` → "Isso costuma se resolver abrindo de novo. Se continuar, feche o Optimuslyss e abra outra vez." · `app.boot.failed.retry` → "Tentar de novo" · `app.boot.failed.code` → "Código: {{code}}" (texto pequeno, selecionável, para issues) |

O cronômetro de 10 s não aparece. "Tentar de novo" refaz `app.hello` e recebe o foco ao abrir a tela de falha.

### 5.1 Primeira abertura e estados vazios

Decisão: a primeira abertura **não é um assistente em etapas**. É o estado vazio da tela de Conversas, com dois caminhos lado a lado. O rail já aparece, para o usuário aprender onde as coisas ficam.

#### A. Nada configurado, nada local detectado

```
┌────┬─────────────────────────────────────────────────────────────────────┐
│rail│                                                                     │
│    │   Conecte um modelo para começar                                    │
│    │   Use uma API key de um provedor ou um modelo que roda neste        │
│    │   computador. Você pode ter os dois.                                │
│    │                                                                     │
│    │   ┌──────────────────────────────┐ ┌──────────────────────────────┐ │
│    │   │ [K] API key                   │ │ [L] Modelo local             │ │
│    │   │ Anthropic, OpenAI, Gemini,   │ │ ⟳ Procurando Ollama e        │ │
│    │   │ OpenRouter ou compatível.    │ │   LM Studio…                 │ │
│    │   │ A chave fica cifrada no      │ │                              │ │
│    │   │ cofre do sistema.            │ │                              │ │
│    │   │ [Adicionar API key]          │ │                              │ │
│    │   └──────────────────────────────┘ └──────────────────────────────┘ │
└────┴─────────────────────────────────────────────────────────────────────┘
```

Card "Modelo local" depois da sondagem sem resultado:

```
│ [L] Modelo local                         │
│ Nenhum servidor local encontrado.         │
│ Instale e abra o Ollama ou o LM Studio,   │
│ depois procure de novo.                   │
│ [Procurar de novo]  [Informar endereço]   │
│ Baixar o Ollama ↗ · Baixar o LM Studio ↗  │
```

- A lista de conversas fica oculta neste estado (não há o que listar).
- Os dois cards são `<section>` com título `h2`; o título da página é `h1`.
- "Adicionar API key" abre 5.3 e recebe o foco inicial da página.
- Links externos abrem no navegador do sistema (plugin `opener` do Tauri) e têm ícone `ExternalLink` + texto oculto "(abre no navegador)".

| Chave | pt-BR |
|---|---|
| `onboarding.title` | Conecte um modelo para começar |
| `onboarding.subtitle` | Use uma API key de um provedor ou um modelo que roda neste computador. Você pode ter os dois. |
| `onboarding.apiKey.title` | API key |
| `onboarding.apiKey.body` | Anthropic, OpenAI, Gemini, OpenRouter ou qualquer API compatível com a da OpenAI. A chave fica cifrada no cofre do sistema. |
| `onboarding.apiKey.cta` | Adicionar API key |
| `onboarding.local.title` | Modelo local |
| `onboarding.local.searching` | Procurando Ollama e LM Studio… |
| `onboarding.local.none` | Nenhum servidor local encontrado. Instale e abra o Ollama ou o LM Studio, depois procure de novo. |
| `onboarding.local.retry` | Procurar de novo |
| `onboarding.local.manual` | Informar endereço |
| `onboarding.local.getOllama` | Baixar o Ollama |
| `onboarding.local.getLmStudio` | Baixar o LM Studio |
| `common.opensInBrowser` | (abre no navegador) |

#### B. Só local detectado

Abre direto uma **conversa nova** com o primeiro modelo do servidor local já escolhido. Acima do compositor, um aviso informativo (fecha com `X`, não volta mais: `settings.ui.dismissed.local_found`):

```
ℹ  Encontramos o Ollama neste computador com 3 modelos. Conversas com
   modelos locais não têm custo.          [Adicionar API key]  [✕]
```

| Chave | pt-BR |
|---|---|
| `onboarding.localFound_one` | Encontramos o {{vendor}} neste computador com 1 modelo. Conversas com modelos locais não têm custo. |
| `onboarding.localFound_other` | Encontramos o {{vendor}} neste computador com {{count}} modelos. Conversas com modelos locais não têm custo. |
| `onboarding.localFound.addKey` | Adicionar API key |
| `common.dismiss` | Fechar aviso |

Se o servidor local está rodando mas **sem modelos**, cai no estado A, com o card local trocado por: `onboarding.local.noModels` → "O {{vendor}} está rodando, mas não tem modelos. No terminal, rode `ollama pull` e o nome de um modelo, depois procure de novo." (LM Studio: "Carregue um modelo no LM Studio e procure de novo.")

#### C. Já configurado, sem conversas

Área de conteúdo com conversa nova vazia (5.6, estado "conversa vazia"). A lista mostra `chat.list.empty` → "Suas conversas aparecem aqui."

### 5.2 Provedores: lista e detalhe

**Objetivo:** ver de relance o que está conectado e o que está quebrado; chegar à lista de modelos e à data dos preços.

```
┌────┬──────────────────────────┬───────────────────────────────────────────┐
│rail│ Provedores           [+] │ Anthropic pessoal                         │
│    │ ──────────────────────── │ ✓ Conectado · testado às 14:02            │
│    │ COM API KEY              │ [Começar conversa] [Testar conexão] [⋯]   │
│    │ ▸ Anthropic pessoal   ✓  │ ───────────────────────────────────────── │
│    │   OpenRouter          ⚠  │ Provedor   Anthropic                      │
│    │ NESTE COMPUTADOR         │ Chave      ••••a1b2                       │
│    │   Ollama              ✓  │ Adicionado 15/12/2026                     │
│    │   LM Studio           ⊘  │ Termos     (frase do catálogo)             │
│    │                          │            · lidos em 03/12/2026 · Ver ↗  │
│    │ [Procurar locais]        │ ───────────────────────────────────────── │
│    │                          │ Modelos (12)              [Filtrar…     ] │
│    │                          │ Modelo            Contexto Entrada  Saída │
│    │                          │ claude-sonnet-4-5  200 mil US$ 3,00 15,00 │
│    │                          │ claude-x-preview   —      Sem preço no    │
│    │                          │                           catálogo        │
│    │                          │ Preços por 1 milhão de tokens, catálogo   │
│    │                          │ de 10/12/2026.                            │
└────┴──────────────────────────┴───────────────────────────────────────────┘
```

**Lista** (`nav aria-label="Provedores"`), duas seções com cabeçalho `h2` pequeno: "Com API key" e "Neste computador". Cada item: rótulo + ícone de estado com texto oculto. Setas ↑/↓ movem o foco entre itens (tabindex móvel); Enter abre. Botão `+` no topo abre 5.3 (`aria-label` "Adicionar provedor"). "Procurar locais" refaz `provider.detect_local`.

**Estados do provedor** (sempre ícone + texto, nunca só cor):

| Estado (núcleo) | Ícone Lucide | Cor do ícone | Texto pt-BR (`providers.status.*`) |
|---|---|---|---|
| `connected` (API) | `CircleCheck` | `--success` | Conectado |
| `connected`/`detected` (local) | `CircleCheck` | `--success` | Rodando |
| `error` com `local_unreachable` | `CircleSlash` | `--fg-muted` | Parado |
| `error` (outros) | `TriangleAlert` | `--danger` | Com erro |
| teste em andamento (só na interface) | `LoaderCircle` (gira; parado com movimento reduzido) | `--fg-muted` | Testando… |

**Detalhe**, cabeçalho:
- Título `h1` = rótulo do provedor. Linha de estado com hora do último teste (`providers.detail.testedAt` → "testado às {{time}}"; se não for hoje, "testado em {{date}}").
- **Começar conversa** (primário): abre conversa nova com o primeiro modelo deste provedor. Desabilitado se o estado não for Conectado/Rodando.
- **Testar conexão** (secundário): refaz o teste (lacuna L6). Durante o teste: rótulo "Testando…", desabilitado, estado na lista vira "Testando…".
- **⋯** (`DropdownMenu`, `aria-label` "Mais ações"): "Remover provedor" (vermelho). Para locais detectados sozinhos, o menu traz só "Mudar endereço".

**Detalhe**, campos (lista de definição `<dl>`):

| Rótulo | Valor | Observação |
|---|---|---|
| Provedor | nome do vendor | |
| URL base | só OpenAI-compatível e locais | texto selecionável |
| Chave | `••••` + `fingerprint` | **nunca** outro formato; sem botão de copiar ou mostrar |
| Adicionado | data | |
| Termos | frase do catálogo + "lidos em {{date}}" + link "Ver termos" | `provider.terms`; se o catálogo não tiver termos do vendor, a linha some |

**Detalhe**, tabela de modelos (`model.list`):
- Colunas: Modelo, Contexto (tokens, compacto: "200 mil"), Entrada / 1M, Saída / 1M. Preços na moeda do catálogo (USD), sem conversão aqui; a conversão é assunto do painel de custo.
- Sem preço no catálogo: as duas colunas de preço viram uma célula "Sem preço no catálogo" com ícone `CircleHelp`.
- Local: as colunas de preço viram "Grátis (local)".
- Rodapé da tabela: `providers.models.priceNote` → "Preços por 1 milhão de tokens, catálogo de {{date}}."
- Filtro por texto acima da tabela quando houver mais de 8 modelos.
- Lista vazia (API respondeu sem modelos): "A {{vendor}} não listou nenhum modelo para esta chave."

**Estado de erro no detalhe:** faixa `--danger-soft` abaixo do título, com o texto do erro (seção 9) e a ação: "Testar conexão" ou, se a chave foi recusada, "Remover e adicionar de novo" (troca de chave fica para depois, seção 14).

| Chave | pt-BR |
|---|---|
| `providers.title` | Provedores |
| `providers.add` | Adicionar provedor |
| `providers.section.apiKey` | Com API key |
| `providers.section.local` | Neste computador |
| `providers.scanLocal` | Procurar locais |
| `providers.detail.startChat` | Começar conversa |
| `providers.detail.test` | Testar conexão |
| `providers.detail.testing` | Testando… |
| `providers.detail.more` | Mais ações |
| `providers.detail.remove` | Remover provedor |
| `providers.detail.changeAddress` | Mudar endereço |
| `providers.field.vendor` | Provedor |
| `providers.field.baseUrl` | URL base |
| `providers.field.key` | Chave |
| `providers.field.added` | Adicionado |
| `providers.field.terms` | Termos |
| `providers.terms.readAt` | lidos em {{date}} |
| `providers.terms.open` | Ver termos |
| `providers.models.title` | Modelos ({{count}}) |
| `providers.models.filter` | Filtrar modelos |
| `providers.models.col.model` | Modelo |
| `providers.models.col.context` | Contexto |
| `providers.models.col.input` | Entrada / 1M |
| `providers.models.col.output` | Saída / 1M |
| `providers.models.noPrice` | Sem preço no catálogo |
| `providers.models.local` | Grátis (local) |
| `providers.models.priceNote` | Preços por 1 milhão de tokens, catálogo de {{date}}. |
| `providers.models.empty` | A {{vendor}} não listou nenhum modelo para esta chave. |
| `providers.empty` | Nenhum provedor ainda. Adicione uma API key ou abra o Ollama ou o LM Studio. |

### 5.3 Adicionar provedor por API key (diálogo)

**Objetivo:** colar a chave e sair com "Conectado" e a lista de modelos, sem ver a chave de novo.

```
┌ Adicionar provedor ───────────────────────────────────── ✕ ┐
│ Provedor                                                    │
│ (•) Anthropic                                               │
│ ( ) OpenAI                                                  │
│ ( ) Google Gemini                                           │
│ ( ) OpenRouter                                              │
│ ( ) Compatível com a API da OpenAI                          │
│                                                             │
│ Nome                                                        │
│ [Anthropic                                   ]              │
│ Para diferenciar, se você tiver mais de uma chave.          │
│                                                             │
│ URL base            (só para "Compatível")                  │
│ [https://                                    ]              │
│ Ex.: https://meu-servidor.com/v1                            │
│                                                             │
│ API key                                                     │
│ [••••••••••••••••••••••••••••••••••] [Mostrar]              │
│ Onde criar a chave na Anthropic ↗                           │
│ [i] A chave é testada, cifrada e guardada no cofre do        │
│    sistema. Depois de salva, só os 4 últimos caracteres     │
│    aparecem.                                                │
│                                                             │
│                              [Cancelar] [Testar e salvar]   │
└─────────────────────────────────────────────────────────────┘
```

Componentes: `Dialog` (Radix), `RadioGroup`, `Input`, `Label`, `Button`. Sem logotipos de provedor (marca não conferida, RNF-OSS-10): só texto.

**Comportamento:**
- Foco inicial: o rádio selecionado. Vindo de "Começar com Anthropic" (não existe no M1) ou sem contexto: Anthropic selecionado.
- Trocar o provedor reescreve o **Nome** só se o usuário ainda não o editou.
- **URL base**: aparece só para "Compatível"; obrigatória; validada ao sair do campo e ao enviar (precisa ser `http://` ou `https://`). Com `http://` para host que não seja `localhost`/`127.0.0.1`/`::1`, aviso não bloqueante em `--warning`: "Conexão sem criptografia: a chave viaja em texto aberto até esse servidor."
- **Testar e salvar** chama `provider.add_api_key`. O núcleo só salva se o teste passar (fluxo 1.2).
- **Durante o teste** (`providers.add.testing`): campos ficam `readOnly`, o botão mostra `LoaderCircle` + "Testando…" e fica desabilitado; Cancelar, Esc e o `✕` ficam desabilitados (o núcleo tem limite de 15 s; ver erro `timeout`). O diálogo fica `aria-busy="true"`.
- **Sucesso**: o diálogo fecha, a rota vai para o detalhe do novo provedor (5.2), e uma faixa `--success-soft` no topo do detalhe diz `providers.add.success` ("Conectado. {{count}} modelos disponíveis.") em `role="status"`. O foco vai para "Começar conversa".
- **Erro**: nada é salvo. A mensagem (seção 9) aparece:
  - erros da chave (`invalid_api_key`, `permission_denied`, `insufficient_quota`) → embaixo do campo da chave, `aria-describedby` no campo, `aria-invalid="true"`, foco volta ao campo;
  - erros de URL → embaixo da URL base, mesmo padrão;
  - os demais (`network_unreachable`, `timeout`, `provider_unavailable`, `vault_unavailable`, `tls_error`) → faixa `--danger-soft` acima dos botões, `role="alert"`, foco fica no botão "Testar e salvar".
  - A chave continua no campo (é o campo de digitação), para o usuário corrigir ou tentar de novo.

**Regras do campo da chave (segurança, não negociáveis):**
- `type="password"`, `autocomplete="off"`, `spellcheck={false}`, `autoCapitalize="off"`, `autoCorrect="off"`.
- "Mostrar" é um botão de alternância (`aria-pressed`), rótulo "Mostrar chave" / "Ocultar chave". Volta a ocultar ao sair do campo e ao enviar.
- O valor vive só no estado local do componente: nunca em Zustand, cache do TanStack Query, URL, `localStorage`, log de console ou mensagem de erro. Ao fechar o diálogo (sucesso ou cancelamento), o estado é descartado.
- Espaços e quebras de linha nas pontas são removidos ao colar e ao enviar. Espaço no meio → erro local `providers.add.error.keySpaces` sem chamar o núcleo.
- Campo vazio → `providers.add.error.keyEmpty`.
- O texto da chave nunca é interpolado em nenhuma mensagem, nem a parcial.

**Links "Onde criar a chave"**: um por vendor, vindos do catálogo (lacuna L8). Sem link no catálogo, a linha some.

| Chave | pt-BR |
|---|---|
| `providers.add.title` | Adicionar provedor |
| `providers.add.vendor` | Provedor |
| `providers.add.vendor.anthropic` | Anthropic |
| `providers.add.vendor.openai` | OpenAI |
| `providers.add.vendor.gemini` | Google Gemini |
| `providers.add.vendor.openrouter` | OpenRouter |
| `providers.add.vendor.openai_compat` | Compatível com a API da OpenAI |
| `providers.add.label` | Nome |
| `providers.add.label.hint` | Para diferenciar, se você tiver mais de uma chave. |
| `providers.add.baseUrl` | URL base |
| `providers.add.baseUrl.hint` | Ex.: https://meu-servidor.com/v1 |
| `providers.add.baseUrl.insecure` | Conexão sem criptografia: a chave viaja em texto aberto até esse servidor. |
| `providers.add.key` | API key |
| `providers.add.key.show` | Mostrar chave |
| `providers.add.key.hide` | Ocultar chave |
| `providers.add.key.where` | Onde criar a chave na {{vendor}} |
| `providers.add.key.safety` | A chave é testada, cifrada e guardada no cofre do sistema. Depois de salva, só os 4 últimos caracteres aparecem. |
| `providers.add.submit` | Testar e salvar |
| `providers.add.testing` | Testando… |
| `providers.add.cancel` | Cancelar |
| `providers.add.success_one` | Conectado. 1 modelo disponível. |
| `providers.add.success_other` | Conectado. {{count}} modelos disponíveis. |
| `providers.add.error.keyEmpty` | Cole a API key. |
| `providers.add.error.keySpaces` | A chave tem espaços no meio. Copie de novo do painel do provedor. |
| `providers.add.error.urlInvalid` | Isso não parece uma URL. Use o formato https://servidor/v1. |
| `providers.add.nothingSaved` | Nada foi salvo. |

### 5.4 Modelos locais (Ollama e LM Studio)

- **Quando sondar:** ao abrir o app, ao entrar em Provedores e ao clicar em "Procurar de novo"/"Procurar locais". Sem sondagem periódica (memória e rede). Uma conversa que falha com `local_unreachable` marca o provedor como Parado.
- **Detectado:** aparece em "Neste computador" com estado Rodando, endereço (`http://127.0.0.1:11434`) e modelos. Nenhuma ação do usuário é necessária.
- **Parado** (já foi detectado antes e não responde): fica na lista como Parado; o detalhe diz `providers.local.stopped` → "O {{vendor}} não está respondendo em {{address}}. Abra o {{vendor}} e clique em Procurar de novo." Conversas que usam esse modelo mostram o mesmo texto no compositor (5.6.6).
- **Nunca detectado:** não aparece na lista (evita duas linhas "não encontrado" para quem não usa local). A dica fica no estado vazio (5.1-A) e no rodapé da lista: "Usa Ollama ou LM Studio? Abra o programa e clique em Procurar locais."
- **Informar endereço** (`Dialog` pequeno): campos "Servidor" (`Select`: Ollama, LM Studio), "Host" (padrão `127.0.0.1`), "Porta" (padrão 11434 / 1234, numérico 1–65535). Botão "Procurar". Sucesso: fecha e abre o detalhe. Falha: erro embaixo dos campos, `role="alert"`: `providers.local.notFoundAt` → "Nada respondeu em {{address}}. Confira se o {{vendor}} está aberto e se a porta está certa."
- **Custo:** em todo lugar, modelos locais mostram "Grátis (local)" nos preços e R$ 0,00 no custo, com a etiqueta "local".

| Chave | pt-BR |
|---|---|
| `providers.local.title` | Informar endereço do servidor local |
| `providers.local.server` | Servidor |
| `providers.local.host` | Host |
| `providers.local.port` | Porta |
| `providers.local.submit` | Procurar |
| `providers.local.stopped` | O {{vendor}} não está respondendo em {{address}}. Abra o {{vendor}} e clique em Procurar de novo. |
| `providers.local.notFoundAt` | Nada respondeu em {{address}}. Confira se o {{vendor}} está aberto e se a porta está certa. |
| `providers.local.hint` | Usa Ollama ou LM Studio? Abra o programa e clique em Procurar locais. |
| `providers.local.noModels` | O {{vendor}} está rodando, mas não tem modelos. |

### 5.5 Remover provedor

`provider.remove` é ★: o **núcleo** abre a confirmação, a interface só a exibe (SRS 7.2). A interface mostra um `AlertDialog`:

```
┌ Remover Anthropic pessoal? ───────────────────────────┐
│ A chave ••••a1b2 é apagada do cofre deste computador. │
│ As conversas e o histórico de custo continuam; as     │
│ conversas que usam modelos deste provedor vão pedir   │
│ outro modelo para continuar.                          │
│                                  [Cancelar] [Remover] │
└───────────────────────────────────────────────────────┘
```

- Foco inicial em **Cancelar**. "Remover" usa a variante `destructive`.
- Depois de remover: a rota vai para o próximo provedor da lista, ou para o estado vazio de Provedores; uma faixa `role="status"` diz "{{label}} foi removido."

| Chave | pt-BR |
|---|---|
| `providers.remove.title` | Remover {{label}}? |
| `providers.remove.body` | A chave ••••{{last4}} é apagada do cofre deste computador. As conversas e o histórico de custo continuam; as conversas que usam modelos deste provedor vão pedir outro modelo para continuar. |
| `providers.remove.confirm` | Remover |
| `providers.remove.done` | {{label}} foi removido. |

### 5.6 Conversa

**Objetivo:** perguntar, ler a resposta chegando, trocar de modelo quando quiser e saber quanto custou cada resposta.

#### 5.6.1 Layout

```
┌──────────────────────┬──────────────────────────────────────────────────┐
│ Conversas        [+] │ Revisar contrato de API                   [⋯]    │
│ ──────────────────── │ ──────────────────────────────────────────────── │
│ HOJE                 │  Você                                     14:02  │
│ ▸ Revisar contrato…  │  ┌───────────────────────────────────────────┐   │
│   Plano de testes    │  │ Revise este contrato e aponte riscos…     │   │
│ ONTEM                │  └───────────────────────────────────────────┘   │
│   Script de backup   │                                                  │
│ ÚLTIMOS 7 DIAS       │  Claude Sonnet 4.5 · raciocínio médio     14:02  │
│   Ideias de nome     │  ▸ Raciocínio (8 s)                              │
│                      │  O contrato tem três riscos:                     │
│                      │  1. **Idempotência** …                           │
│                      │  ┌ rust ───────────────────────────── [Copiar] ┐ │
│                      │  │ fn handle(req: Request) -> Result<…> {      │ │
│                      │  └─────────────────────────────────────────────┘ │
│                      │  1.204 entrada · 356 saída · R$ 0,03  [⧉] [ⓘ]    │
│                      │                                                  │
│                      │  ─────── Modelo trocado para llama3.2 ───────    │
│                      │                                                  │
│                      │  Você                                     14:05  │
│                      │  …                                               │
│                      │  llama3.2 (Ollama)                        14:05  │
│                      │  Resumo: ▍                                       │
│                      │                                  [↓ Ir ao fim]   │
│                      │ ┌──────────────────────────────────────────────┐ │
│                      │ │ Escreva uma mensagem…                        │ │
│                      │ │                                              │ │
│                      │ │ [llama3.2 · Ollama ▾]            [■ Parar]   │ │
│                      │ └──────────────────────────────────────────────┘ │
└──────────────────────┴──────────────────────────────────────────────────┘
```

#### 5.6.2 Lista de conversas

- `nav aria-label="Conversas"`; botão `+` "Nova conversa" (`Ctrl+N`).
- Grupos por data local: Hoje, Ontem, Últimos 7 dias, Últimos 30 dias, Mais antigas (cabeçalhos `h2` pequenos em `--fg-muted`).
- Item: título (1 linha, reticências) e, à direita, hora (hoje) ou data curta. Ativo: fundo `--accent-soft`, `aria-current="page"`. Uma conversa com resposta em andamento mostra `LoaderCircle` pequeno com texto oculto "gerando resposta".
- **Título**: os primeiros 60 caracteres da primeira mensagem do usuário, sem chamar modelo (sem custo escondido). Renomeável.
- **Ações** pelo botão `⋯` que aparece no hover e no foco do item (`DropdownMenu`): Renomear (`F2`), Excluir (`Delete`). Os atalhos valem com o item focado.
- **Renomear**: o título vira `Input` no lugar; Enter salva, Esc cancela, sair do campo salva. Vazio volta ao título anterior.
- **Excluir**: `AlertDialog`, foco inicial em Cancelar. Depois, o foco vai para o item seguinte (ou anterior; ou para "Nova conversa").
- Teclado: ↑/↓ entre itens (tabindex móvel), Enter abre, `Alt+↑`/`Alt+↓` abre a conversa anterior/seguinte de qualquer lugar.
- **Carregando**: 6 linhas de esqueleto. **Erro ao carregar**: "Não foi possível carregar as conversas." + "Tentar de novo". **Vazio**: "Suas conversas aparecem aqui."
- Paginação por cursor (máx. 200, SRS 7.1): carrega mais ao rolar perto do fim.

| Chave | pt-BR |
|---|---|
| `chat.list.title` | Conversas |
| `chat.list.new` | Nova conversa |
| `chat.list.group.today` | Hoje |
| `chat.list.group.yesterday` | Ontem |
| `chat.list.group.week` | Últimos 7 dias |
| `chat.list.group.month` | Últimos 30 dias |
| `chat.list.group.older` | Mais antigas |
| `chat.list.generating` | gerando resposta |
| `chat.list.empty` | Suas conversas aparecem aqui. |
| `chat.list.loadError` | Não foi possível carregar as conversas. |
| `chat.list.rename` | Renomear |
| `chat.list.delete` | Excluir |
| `chat.delete.title` | Excluir “{{title}}”? |
| `chat.delete.body` | A conversa e as mensagens são apagadas deste computador. O histórico de custo continua no painel de custos. |
| `chat.delete.confirm` | Excluir |
| `common.retry` | Tentar de novo |
| `common.cancel` | Cancelar |
| `common.more` | Mais ações |

#### 5.6.3 Mensagens

Cada mensagem é um `<article>` com um título `h3` visualmente oculto (navegação por títulos no leitor de tela): "Você, 14:02" ou "Resposta de {{model}}, 14:02".

**Mensagem do usuário:** rótulo "Você" + hora; corpo em bloco `--surface-sunken`, raio `--radius-md`, texto puro com quebras de linha preservadas (sem Markdown, para não reinterpretar o que o usuário escreveu).

**Resposta:**
- Cabeçalho: nome do modelo (como o catálogo o chama) + `· raciocínio {{level}}` quando houver + "({{vendor}})" só para locais e compatíveis + hora. **Cada resposta mostra o modelo que de fato respondeu** (vem da própria mensagem, não do seletor atual).
- **Raciocínio** (`Collapsible`, fechado por padrão): "Raciocínio (8 s)" quando o provedor envia deltas `reasoning`; durante o streaming, "Raciocinando…". Dentro, texto em `--fg-muted`, fonte normal.
- Corpo em Markdown (5.6.7).
- **Rodapé** (só em `done`, `stopped` e `failed` com uso informado), `--text-xs`, `--fg-muted`, números tabulares:
  - `{{input}} entrada · {{output}} saída · {{cost}}` — exemplo: "1.204 entrada · 356 saída · R$ 0,03".
  - Local: "… · R$ 0,00 (local)". Sem preço: "… · custo desconhecido". Provedor não informou tokens (comum ao parar): "Tokens não informados pelo provedor".
  - Botões de ícone (32 px, `aria-label` e tooltip): **Copiar** (`Copy` → copia o Markdown bruto; feedback: o ícone vira `Check` por 1,5 s e `role="status"` diz "Copiado") e **Detalhes** (`Info`, abre `Popover`).
- **Popover de detalhes** (`<dl>`): Modelo; Provedor; Raciocínio; Entrada; Saída (com "dos quais raciocínio: N" quando houver); Cache lido; Cache gravado; Duração; Custo estimado (moeda escolhida, até 6 casas); Tabela de preços "catálogo de {{date}}"; Cotação "US$ 1 = R$ 5,42 em {{date}}" (só se a moeda não for USD). Rodapé: "Estimativa pela tabela de preços; quem cobra é o provedor."
- **Divisor de troca de modelo:** quando duas respostas seguidas têm modelo ou nível de raciocínio diferentes, aparece entre elas (antes da mensagem do usuário que originou a nova) um separador `role="separator"` com texto: "Modelo trocado para {{model}}" ou "Raciocínio trocado para {{level}}". É derivado das mensagens; não é gravado à parte.

**Formatação de números** (`Intl`, com o idioma da interface):
- Tokens: inteiro com separador até 99.999; acima, compacto ("120 mil", "1,2 mi").
- Dinheiro no rodapé: 2 casas a partir de 0,01; abaixo disso, 4 casas ("R$ 0,0042"); abaixo de 0,0001, "< R$ 0,0001". Popover: até 6 casas.

| Chave | pt-BR |
|---|---|
| `chat.msg.you` | Você |
| `chat.msg.heading.user` | Você, {{time}} |
| `chat.msg.heading.agent` | Resposta de {{model}}, {{time}} |
| `chat.msg.reasoningLevel` | raciocínio {{level}} |
| `chat.msg.reasoning` | Raciocínio ({{seconds}} s) |
| `chat.msg.reasoning.live` | Raciocinando… |
| `chat.msg.thinking` | Pensando… |
| `chat.msg.slow` | Ainda esperando a {{vendor}}. |
| `chat.msg.slowLocal` | O {{vendor}} pode estar carregando o modelo na memória; a primeira resposta demora mais. |
| `chat.msg.usage` | {{input}} entrada · {{output}} saída · {{cost}} |
| `chat.msg.usage.local` | {{cost}} (local) |
| `chat.msg.usage.unknownCost` | custo desconhecido |
| `chat.msg.usage.noTokens` | Tokens não informados pelo provedor |
| `chat.msg.copy` | Copiar resposta |
| `chat.msg.copied` | Copiado |
| `chat.msg.details` | Detalhes de uso |
| `chat.msg.stopped` | Parada por você |
| `chat.msg.incomplete` | Resposta incompleta |
| `chat.switch.model` | Modelo trocado para {{model}} |
| `chat.switch.reasoning` | Raciocínio trocado para {{level}} |
| `usage.detail.model` | Modelo |
| `usage.detail.provider` | Provedor |
| `usage.detail.reasoning` | Raciocínio |
| `usage.detail.input` | Entrada |
| `usage.detail.output` | Saída |
| `usage.detail.outputReasoning` | dos quais raciocínio: {{count}} |
| `usage.detail.cacheRead` | Cache lido |
| `usage.detail.cacheWrite` | Cache gravado |
| `usage.detail.duration` | Duração |
| `usage.detail.cost` | Custo estimado |
| `usage.detail.priceTable` | Tabela de preços |
| `usage.detail.priceTableValue` | catálogo de {{date}} |
| `usage.detail.fx` | Cotação |
| `usage.detail.fxValue` | US$ 1 = {{rate}} em {{date}} |
| `usage.detail.disclaimer` | Estimativa pela tabela de preços; quem cobra é o provedor. |

#### 5.6.4 Compositor, seletor de modelo e nível de raciocínio

```
┌──────────────────────────────────────────────────────────────┐
│ Escreva uma mensagem…                                        │
│                                                              │
│ [◆ Claude Sonnet 4.5 · Anthropic ▾] [Raciocínio: médio ▾] [➤]│
└──────────────────────────────────────────────────────────────┘
  Enter envia · Shift+Enter quebra linha
```

**Caixa de texto** (`Textarea`, `aria-label` "Mensagem"): cresce com o conteúdo até 40% da altura da janela, depois rola. Rascunho guardado por conversa durante a sessão (memória do app, não disco).
- `Enter` envia; `Shift+Enter` quebra linha; durante composição de IME (`isComposing`) Enter **não** envia.
- Enviar com texto vazio ou só espaços: nada acontece (botão desabilitado).
- Depois de enviar: texto limpo, foco continua na caixa.
- **Enquanto gera**: dá para escrever a próxima mensagem, mas Enter não envia (dica muda para "Aguarde a resposta ou pare com Esc"); o botão Enviar vira **Parar** (`Square`, "Parar geração", variante secundária, mesma posição e tamanho).

**Seletor de modelo** (`Popover` + `Command`/cmdk, padrão combobox WAI-ARIA), abre com clique ou `Ctrl+Shift+M`:

```
┌ Buscar modelo…                         ┐
│ ANTHROPIC PESSOAL                      │
│ ✓ Claude Sonnet 4.5   200 mil · US$ 3/15│
│   Claude Haiku 4.5    200 mil · US$ 1/5 │
│ OLLAMA                                 │
│   llama3.2            Grátis (local)   │
│   qwen2.5-coder       Grátis (local)   │
│ OPENROUTER (com erro)                  │
│   indisponível: testar em Provedores ↗ │
│ ────────────────────────────────────── │
│ + Adicionar provedor                   │
└────────────────────────────────────────┘
```

- Agrupado por provedor (rótulo do usuário). Cada item: nome, janela de contexto compacta, preço "US$ entrada/saída por 1M" ou "Grátis (local)" ou "Sem preço". Item atual com `Check`.
- Provedores com erro ou parados aparecem como um item desabilitado com o motivo curto e link para o detalhe.
- Busca por nome de modelo e de provedor. Setas, Enter escolhe, Esc fecha e devolve o foco ao botão.
- Último item: "Adicionar provedor" abre 5.3.
- **Efeito da troca**: vale a partir da próxima mensagem (HUB-05); o histórico continua. Pode trocar durante o streaming: a resposta em curso não muda. Logo após a troca, a dica embaixo do compositor diz por 4 s "Vale a partir da próxima mensagem." (e `role="status"` anuncia uma vez).
- O modelo escolhido fica guardado na conversa e vira o padrão da próxima conversa nova (`settings.chat.last_model`).

**Nível de raciocínio** (`DropdownMenu` com `menuitemradio`): só aparece se o modelo do catálogo declara níveis (lacuna L8). Opções e rótulos vêm do catálogo; os conhecidos têm tradução (`reasoning.level.off` "desligado", `.low` "baixo", `.medium` "médio", `.high` "alto"); um nível desconhecido aparece com o id cru. Ao trocar de modelo, o nível volta ao padrão do novo modelo se o atual não existir nele.

| Chave | pt-BR |
|---|---|
| `chat.composer.label` | Mensagem |
| `chat.composer.placeholder` | Escreva uma mensagem… |
| `chat.composer.hint` | Enter envia · Shift+Enter quebra linha |
| `chat.composer.hintBusy` | Aguarde a resposta ou pare com Esc |
| `chat.composer.send` | Enviar mensagem |
| `chat.composer.stop` | Parar geração |
| `chat.model.label` | Modelo |
| `chat.model.search` | Buscar modelo… |
| `chat.model.local` | Grátis (local) |
| `chat.model.noPrice` | Sem preço |
| `chat.model.price` | US$ {{input}}/{{output}} por 1M |
| `chat.model.unavailable` | indisponível: ver em Provedores |
| `chat.model.add` | Adicionar provedor |
| `chat.model.nextMessage` | Vale a partir da próxima mensagem. |
| `chat.model.empty` | Nenhum modelo encontrado. |
| `chat.reasoning.label` | Raciocínio: {{level}} |
| `reasoning.level.off` | desligado |
| `reasoning.level.low` | baixo |
| `reasoning.level.medium` | médio |
| `reasoning.level.high` | alto |

#### 5.6.5 Streaming, rolagem e parar

- Os deltas chegam agrupados a cada 16–33 ms (`task.stream:<task_id>`, SRS 7.3). A interface acumula o texto e redesenha **no máximo uma vez por quadro** (`requestAnimationFrame`), só a mensagem em curso (as anteriores são memorizadas). Meta: ≤ 100 ms entre receber e mostrar (PRD 7.2).
- **Cursor**: bloco `▍` em `--accent` no fim do texto, piscando (ver 10). Some no fim.
- **Rolagem**: se o usuário está a até 48 px do fim, a conversa acompanha o texto (rolagem instantânea, nunca suave durante o streaming). Se ele rolou para cima, a rolagem para e aparece o botão flutuante "Ir ao fim" (`ArrowDown`), que também aparece quando chega conteúdo novo fora da vista.
- **Parar**: botão Parar ou `Esc` (com o foco em qualquer lugar da conversa e nenhum menu ou diálogo aberto) chama `task.cancel`. O texto recebido fica, com a etiqueta "Parada por você" (`--fg-muted`, ícone `CircleStop`). Foco no compositor.
- **Abrir uma conversa com resposta em curso** (voltou de outra tela): mostra o texto acumulado até ali (via `chat.history`) e continua o streaming.

#### 5.6.6 Estados da conversa

| Estado | O que aparece |
|---|---|
| Conversa vazia | No centro: "Comece uma conversa" (`h1` oculto vira o título da página) e, menor, "Modelo: {{model}}. Você pode trocar a qualquer momento, inclusive no meio da conversa." O compositor já tem foco. |
| Carregando histórico | 3 blocos de esqueleto alternando largura; compositor desabilitado até carregar |
| Erro ao carregar | "Não foi possível abrir esta conversa." + "Tentar de novo" |
| Sem nenhum modelo disponível | Compositor desabilitado, com faixa: "Nenhum modelo disponível. Adicione uma API key ou abra o Ollama ou o LM Studio." + "Ir para Provedores" |
| Modelo da conversa indisponível (provedor removido, chave recusada, local parado, modelo saiu da lista) | Faixa `--warning-soft` acima do compositor: "{{model}} não está disponível agora: {{reason}}." + "Escolher outro modelo" (abre o seletor). Enviar fica desabilitado até escolher. |
| Sem internet, modelo de API | O envio falha com `network_unreachable` (seção 9). Se houver um local rodando, o erro oferece "Usar {{localModel}}" (troca o modelo e reenvia a mesma mensagem). Não há indicador global de offline: o webview não sabe de forma confiável, e modelos locais funcionam sem rede. |
| Erro no meio do streaming | Ver abaixo |

**Erro no meio do streaming (ou antes do primeiro delta):**

```
│ Claude Sonnet 4.5                                       14:07 │
│ O contrato tem três riscos: 1. Idempotência… (texto parcial)  │
│ ┌──────────────────────────────────────────────────────────┐  │
│ │ ⚠ A conexão caiu no meio da resposta. O texto recebido   │  │
│ │   até aqui foi mantido.                                  │  │
│ │   [Tentar de novo]  [Trocar modelo]                      │  │
│ └──────────────────────────────────────────────────────────┘  │
│ 812 entrada · 140 saída · R$ 0,01                             │
```

- O texto parcial fica, com a etiqueta "Resposta incompleta".
- Bloco de erro: `--danger-soft`, ícone `TriangleAlert`, texto da seção 9, `role="alert"` (único caso assertivo na conversa).
- **Tentar de novo**: reenvia a mesma mensagem do usuário com o modelo atual do seletor; a nova resposta entra **abaixo** (a incompleta fica no histórico, como registro do que foi cobrado).
- **Trocar modelo**: abre o seletor; ao escolher, reenvia.
- Ações específicas por erro (ex.: "Ir para Provedores" em chave recusada) substituem "Tentar de novo" quando tentar de novo não adianta (`retryable: false`, SRS 7.1).

| Chave | pt-BR |
|---|---|
| `chat.empty.title` | Comece uma conversa |
| `chat.empty.body` | Modelo: {{model}}. Você pode trocar a qualquer momento, inclusive no meio da conversa. |
| `chat.loadError` | Não foi possível abrir esta conversa. |
| `chat.noModels` | Nenhum modelo disponível. Adicione uma API key ou abra o Ollama ou o LM Studio. |
| `chat.goProviders` | Ir para Provedores |
| `chat.modelUnavailable` | {{model}} não está disponível agora: {{reason}}. |
| `chat.chooseModel` | Escolher outro modelo |
| `chat.useLocal` | Usar {{model}} |
| `chat.error.retry` | Tentar de novo |
| `chat.error.switchModel` | Trocar modelo |
| `chat.jumpToEnd` | Ir ao fim |

#### 5.6.7 Markdown e blocos de código

O conteúdo do modelo é **dado não confiável** (RNF-SEG-04). Renderização com `react-markdown` + `remark-gfm` (ambos MIT), **sem** HTML bruto (`skipHtml`), sem `rehype-raw`.

| Elemento | Como aparece |
|---|---|
| Parágrafos, ênfase, listas, citações | Estilo de leitura: `--text-md`, entrelinha 1,6, `--space-3` entre blocos |
| Títulos `#`…`######` | Viram `h4`…`h6` (rebaixados, para não quebrar a hierarquia da página: a mensagem é `h3`); tamanhos ≤ `--text-lg` |
| Tabelas (GFM) | Contêiner com rolagem horizontal própria e `tabindex="0"` + `aria-label` "Tabela, role para ver mais" quando transborda |
| Listas de tarefa | Caixas desenhadas, desabilitadas (só leitura) |
| Código em linha | `--font-mono`, fundo `--surface-sunken`, raio `--radius-sm` |
| Bloco de código | Cabeçalho com a linguagem (se informada) e botão "Copiar código"; corpo `--font-mono` `--text-sm`, fundo `--surface-sunken`, rolagem horizontal, sem quebra de linha. **Sem realce de sintaxe no M1** (peso; seção 14). Durante o streaming, um bloco ainda não fechado já aparece como bloco. |
| Links | Só `http`, `https` e `mailto`; outros esquemas viram texto. Abrem no navegador do sistema; o `title` e o tooltip mostram a URL completa; ícone `ExternalLink` pequeno depois do texto. |
| Imagens `![alt](url)` | **Não são carregadas** (privacidade e CSP). Viram o texto "Imagem: {{alt}}" com o link para a URL (mesmas regras de link). |
| Matemática, diagramas, HTML | Mostrados como texto, sem renderizar |

| Chave | pt-BR |
|---|---|
| `md.code.copy` | Copiar código |
| `md.code.copied` | Código copiado |
| `md.table.scroll` | Tabela, role para ver mais |
| `md.image` | Imagem: {{alt}} |
| `md.link.external` | (abre no navegador) |

### 5.7 Custos

**Objetivo:** responder "quanto gastei, com o quê, e quão confiável é esse número".

```
┌────┬──────────────────────────────────────────────────────────────────────┐
│rail│ Custos                  [Hoje|7 dias|30 dias|Este mês]  Moeda [BRL▾] │
│    │ ──────────────────────────────────────────────────────────────────── │
│    │ ┌Custo estimado─┐┌Entrada──┐┌Saída────┐┌Cache────┐┌Raciocínio┐       │
│    │ │ R$ 12,47      ││ 1,2 mi  ││ 310 mil ││ 840 mil ││ 42 mil   │       │
│    │ │ + custo desc. ││ tokens  ││ tokens  ││ lido    ││ na saída │       │
│    │ │ de 1 modelo   ││         ││         ││ 12 mil  ││          │       │
│    │ └───────────────┘└─────────┘└─────────┘│ gravado │└──────────┘       │
│    │                                        └─────────┘                   │
│    │ Por dia                                                              │
│    │ Dia        Custo                  Entrada  Saída  Cache  Raciocínio  │
│    │ 16/12 ter  ████████████  R$ 4,10  420 mil  98 mil 300 mil   12 mil   │
│    │ 15/12 seg  ██████        R$ 2,02  210 mil  61 mil  80 mil    0       │
│    │ 14/12 dom  ▏             R$ 0,00   40 mil   9 mil   0        0       │
│    │                                                                      │
│    │ Por modelo                                                           │
│    │ Modelo              Provedor    Entrada  Saída  Cache  Rac.  Custo   │
│    │ ANTHROPIC PESSOAL                                         R$ 11,90   │
│    │ claude-sonnet-4-5   Anthropic…  900 mil 220 mil …          R$ 10,80  │
│    │ claude-haiku-4-5    Anthropic…  120 mil  40 mil …          R$ 1,10   │
│    │ OLLAMA                                                    R$ 0,00    │
│    │ llama3.2  [local]   Ollama      140 mil  38 mil 0     0    R$ 0,00   │
│    │ OPENROUTER                                                           │
│    │ x/preview-model     OpenRouter   40 mil  12 mil 0     0  ? Custo     │
│    │                                                          desconhecido│
│    │ ──────────────────────────────────────────────────────────────────── │
│    │ Estimativa pela tabela de preços do catálogo de 10/12/2026; quem     │
│    │ cobra é o provedor. Cotação: US$ 1 = R$ 5,42 em 16/12/2026 (fonte).  │
└────┴──────────────────────────────────────────────────────────────────────┘
```

**Controles do cabeçalho:**
- Período: `ToggleGroup` de escolha única (Hoje, 7 dias, 30 dias, Este mês). Padrão: 7 dias. Os dias contam no **fuso local** do usuário (lacuna L7).
- Moeda: `Select` BRL / USD. Muda também a moeda das mensagens. Guarda em `settings.currency`. É o mesmo controle de Configurações (5.8).
- Dados de `usage.summary` com `group_by: ['day']` e `['provider','model']`. Atualiza sozinho quando chega `usage.recorded` (com no máximo 1 atualização a cada 2 s).

**Resumo (5 blocos)**, `<dl>` em grade; cada bloco: rótulo `--text-xs` `--fg-muted`, valor `--text-xl` com números tabulares:
1. **Custo estimado** — soma dos custos conhecidos. Se algum modelo do período não tem preço: linha extra "+ custo desconhecido de {{count}} modelos" com `CircleHelp`. **Nunca soma desconhecido como zero sem dizer.**
2. **Entrada** — tokens.
3. **Saída** — tokens (o raciocínio está incluído; lacuna L7).
4. **Cache** — "lido" e "gravado" em duas linhas.
5. **Raciocínio** — tokens, com a legenda "incluídos na saída".

**Por dia:** tabela; a coluna de custo tem uma **barra horizontal inline** (largura proporcional ao maior dia do período, cor `--accent`, `aria-hidden`) seguida do valor em texto. Não há biblioteca de gráfico: a tabela é o gráfico, e o leitor de tela lê a tabela normalmente. Só dias com uso aparecem, do mais recente ao mais antigo. Um dia com custo desconhecido mostra o valor conhecido + `?` com tooltip "Inclui uso sem preço no catálogo".

**Por modelo:** tabela agrupada por provedor (linha de grupo com subtotal). Colunas: Modelo, Provedor, Entrada, Saída, Cache (lido + gravado; o detalhe no `title`), Raciocínio, Custo. Ordenada por custo, desconhecidos no fim. Valores especiais de custo:
- local → "R$ 0,00" + etiqueta `local` (`Badge` neutro);
- sem preço → `CircleHelp` + "Custo desconhecido"; tooltip e texto oculto: "{{model}} não tem preço no catálogo de {{date}}.";
- provedor removido → o rótulo antigo + "(removido)".

**Rodapé (sempre visível, não em tooltip):** data da tabela de preços e, se a moeda não for USD, cotação com data e fonte. Se o período usou mais de uma versão da tabela: "Preços dos catálogos de {{dates}}." Sem cotação disponível (offline desde sempre): a moeda cai para USD e o rodapé diz "Sem cotação do dia; valores em dólar."

**Estados:**

| Estado | O que aparece |
|---|---|
| Carregando | Blocos e linhas em esqueleto |
| Vazio no período | Blocos com "—" e, no lugar das tabelas: "Nenhum uso neste período. O uso aparece aqui depois da primeira resposta." + "Ver 30 dias" (se o período for menor) |
| Nunca houve uso | "O custo de cada resposta aparece aqui, por dia e por modelo." + "Abrir conversas" |
| Erro | "Não foi possível carregar os custos." + "Tentar de novo" |
| Tudo local | Custo estimado "R$ 0,00" com legenda "só modelos locais" |

| Chave | pt-BR |
|---|---|
| `costs.title` | Custos |
| `costs.period` | Período |
| `costs.period.today` | Hoje |
| `costs.period.7d` | 7 dias |
| `costs.period.30d` | 30 dias |
| `costs.period.month` | Este mês |
| `costs.currency` | Moeda |
| `costs.summary.cost` | Custo estimado |
| `costs.summary.unknown_one` | + custo desconhecido de 1 modelo |
| `costs.summary.unknown_other` | + custo desconhecido de {{count}} modelos |
| `costs.summary.onlyLocal` | só modelos locais |
| `costs.summary.input` | Entrada |
| `costs.summary.output` | Saída |
| `costs.summary.cache` | Cache |
| `costs.summary.cacheRead` | lido |
| `costs.summary.cacheWrite` | gravado |
| `costs.summary.reasoning` | Raciocínio |
| `costs.summary.reasoningNote` | incluídos na saída |
| `costs.summary.tokens` | tokens |
| `costs.byDay` | Por dia |
| `costs.byModel` | Por modelo |
| `costs.col.day` | Dia |
| `costs.col.model` | Modelo |
| `costs.col.provider` | Provedor |
| `costs.col.input` | Entrada |
| `costs.col.output` | Saída |
| `costs.col.cache` | Cache |
| `costs.col.reasoning` | Raciocínio |
| `costs.col.cost` | Custo |
| `costs.local` | local |
| `costs.unknown` | Custo desconhecido |
| `costs.unknown.detail` | {{model}} não tem preço no catálogo de {{date}}. |
| `costs.dayHasUnknown` | Inclui uso sem preço no catálogo |
| `costs.removed` | (removido) |
| `costs.footer.prices` | Estimativa pela tabela de preços do catálogo de {{date}}; quem cobra é o provedor. |
| `costs.footer.pricesMany` | Estimativa pelas tabelas de preços dos catálogos de {{dates}}; quem cobra é o provedor. |
| `costs.footer.fx` | Cotação: US$ 1 = {{rate}} em {{date}} ({{source}}). |
| `costs.footer.noFx` | Sem cotação do dia; valores em dólar. |
| `costs.empty.period` | Nenhum uso neste período. O uso aparece aqui depois da primeira resposta. |
| `costs.empty.period.wider` | Ver 30 dias |
| `costs.empty.never` | O custo de cada resposta aparece aqui, por dia e por modelo. |
| `costs.empty.never.cta` | Abrir conversas |
| `costs.loadError` | Não foi possível carregar os custos. |

### 5.8 Configurações (mínimo do M1)

Uma página simples, `<form>` com seções `h2`; cada mudança salva na hora (`settings.set`), com `role="status"` "Salvo".

| Seção | Controle | Opções | Padrão |
|---|---|---|---|
| Aparência | Tema (`RadioGroup`) | Sistema, Claro, Escuro | Sistema |
| Idioma | Idioma (`Select`) | Português (Brasil), English (cada um escrito no próprio idioma) | idioma do sistema; se não for pt nem en, English |
| Custos | Moeda (`Select`) | Real (BRL), Dólar (USD) | BRL se o idioma for pt-BR, senão USD |
| Catálogo | Linha de estado + botão | "Versão {{version}}, de {{date}}. Assinatura válida." · "Buscar atualização" · interruptor "Buscar o catálogo uma vez por dia" (texto de apoio: "Busca nas releases públicas do GitHub do projeto. Desligado, o app usa a cópia que veio na instalação.") | ligado |

Erro de assinatura do catálogo (`catalog.status`): faixa `--warning-soft` "O catálogo baixado não passou na verificação de assinatura e foi descartado. O app continua com a versão de {{date}}."

| Chave | pt-BR |
|---|---|
| `settings.title` | Configurações |
| `settings.saved` | Salvo |
| `settings.theme` | Tema |
| `settings.theme.system` | Sistema |
| `settings.theme.light` | Claro |
| `settings.theme.dark` | Escuro |
| `settings.language` | Idioma |
| `settings.currency` | Moeda |
| `settings.currency.brl` | Real (BRL) |
| `settings.currency.usd` | Dólar (USD) |
| `settings.catalog` | Catálogo de modelos e preços |
| `settings.catalog.status` | Versão {{version}}, de {{date}}. Assinatura válida. |
| `settings.catalog.refresh` | Buscar atualização |
| `settings.catalog.auto` | Buscar o catálogo uma vez por dia |
| `settings.catalog.auto.hint` | Busca nas releases públicas do GitHub do projeto. Desligado, o app usa a cópia que veio na instalação. |
| `settings.catalog.badSignature` | O catálogo baixado não passou na verificação de assinatura e foi descartado. O app continua com a versão de {{date}}. |

---

## 6. Streaming e leitores de tela

O risco é inundar o leitor de tela com cada lote de texto. Regras:

1. **A lista de mensagens não é região viva.** Nada de `role="log"` nem `aria-live` no contêiner das mensagens.
2. A mensagem em curso tem `aria-busy="true"` até terminar.
3. Uma única região `role="status"` (educada), visualmente oculta, por conversa, anuncia **só mudanças de estado**:
   - fim: "Resposta pronta." (`a11y.chat.done`)
   - parada: "Geração parada." (`a11y.chat.stopped`)
   - demora: "Ainda esperando a {{vendor}}." (uma vez, aos 30 s)
   - troca de modelo: "Vale a partir da próxima mensagem."
4. Erros no meio do streaming usam o bloco de erro com `role="alert"` (5.6.6).
5. **O foco não se move** quando a resposta termina. Para ler: navegação por títulos (cada mensagem tem `h3`) ou `F6` até a conversa.
6. O texto parcial **não** é anunciado durante o streaming. Ler a resposta inteira automaticamente ao terminar fica como ideia a validar com usuários de leitor de tela (seção 14).
7. Testar com Orca (Linux, WebKitGTK) e NVDA (Windows, WebView2).

---

## 7. Atalhos de teclado

Lista visível em um `Dialog` aberto por `Ctrl+/` (e pelo item "Atalhos de teclado" em Configurações). No Linux e no Windows é `Ctrl`; os rótulos usam o nome da tecla no idioma.

| Atalho | Ação | Onde |
|---|---|---|
| `Ctrl+N` | Nova conversa | qualquer tela |
| `Ctrl+,` | Configurações | qualquer tela |
| `Ctrl+/` | Mostrar atalhos | qualquer tela |
| `F6` / `Shift+F6` | Próxima / anterior região | qualquer tela |
| `Enter` | Enviar | compositor |
| `Shift+Enter` | Quebrar linha | compositor |
| `Esc` | Parar geração | conversa, com resposta em curso e nada aberto por cima |
| `Ctrl+Shift+M` | Abrir seletor de modelo | conversa |
| `Alt+↑` / `Alt+↓` | Conversa anterior / seguinte | conversa |
| `↑` / `↓` | Mover entre itens | listas de conversas e de provedores |
| `F2` | Renomear | item de conversa focado |
| `Delete` | Excluir (pede confirmação) | item de conversa focado |
| `Ctrl` `+` / `-` / `0` | Zoom | qualquer tela (zoom da webview) |

`Ctrl+K` fica **reservado** (paleta de comandos, seção 14). Atalhos por módulo (`Ctrl+1…`) ficam para quando a ordem do rail fechar no M3. Nenhum atalho usa uma letra sozinha.

| Chave | pt-BR |
|---|---|
| `shortcuts.title` | Atalhos de teclado |
| `shortcuts.newChat` | Nova conversa |
| `shortcuts.settings` | Configurações |
| `shortcuts.help` | Mostrar atalhos |
| `shortcuts.regions` | Próxima região |
| `shortcuts.send` | Enviar |
| `shortcuts.newline` | Quebrar linha |
| `shortcuts.stop` | Parar geração |
| `shortcuts.model` | Abrir seletor de modelo |
| `shortcuts.prevNext` | Conversa anterior / seguinte |
| `shortcuts.rename` | Renomear conversa |
| `shortcuts.delete` | Excluir conversa |
| `shortcuts.zoom` | Aumentar, diminuir e restaurar o zoom |

---

## 8. Acessibilidade (WCAG 2.1 AA), por tela

Vale para todas:
- Foco visível em todo elemento interativo: anel de 2 px `--ring` com 2 px de afastamento (`outline-offset`), contraste ≥ 3:1 com o fundo nos dois temas (medido: 4,35 a 7,86, seção 11.1). Só com `:focus-visible`.
- Contraste de texto ≥ 4,5:1 (todos os pares da seção 11.1 passam, o menor é 5,47:1); bordas de campos ≥ 3:1 (`--border-strong`).
- Nenhum estado só por cor (ícone + texto).
- Tudo alcançável por teclado, sem armadilha de foco fora de diálogos. Diálogos prendem o foco e devolvem ao gatilho ao fechar (Radix).
- Alvos ≥ 24×24 px sempre; 32 px nos controles padrão; 44 px com `pointer: coarse`.
- Texto até 200% de zoom sem perder conteúdo nem função (4.3).
- `lang` do documento segue o idioma escolhido; trocar o idioma atualiza `<html lang>`.
- Ícones decorativos com `aria-hidden`; botões só de ícone com `aria-label` e tooltip.
- Título da janela muda por tela: "{{page}} · Optimuslyss" (ex.: "Revisar contrato de API · Optimuslyss").

| Tela | Critérios específicos |
|---|---|
| Primeira abertura | `h1` + dois `h2`; estado da sondagem local em `role="status"`; links externos avisam que abrem no navegador |
| Provedores | Estado de cada provedor com texto (não só ícone); tabela de modelos com `<th scope>` e `<caption>` oculta; "Testando…" em `role="status"` |
| Adicionar provedor | Rótulo visível em todo campo; erros ligados por `aria-describedby` + `aria-invalid`; "Mostrar chave" com `aria-pressed`; diálogo `aria-busy` durante o teste; Esc desabilitado só durante o teste |
| Remover | `AlertDialog` com foco inicial em Cancelar |
| Conversa | Seção 6; cada mensagem `article` + `h3`; botões de rodapé com nome; o seletor de modelo segue o padrão combobox; blocos de código e tabelas roláveis focáveis por teclado; títulos do Markdown rebaixados |
| Custos | Tabelas reais (`<table>`, `<th scope>`), barras `aria-hidden` com o valor em texto ao lado; "custo desconhecido" com texto, não só `?`; período com `ToggleGroup` (setas entre opções) |
| Configurações | Cada mudança confirmada em `role="status"`; interruptor com `role="switch"` |

---

## 9. Erros: o que houve e como resolver

Formato do núcleo: `{code, message_key, params, retryable}` (SRS 7.1). Os códigos abaixo são **proposta**, a alinhar com o backend (lacuna L9). Nenhum texto interpola chave, token ou cabeçalho; `{{host}}` é só o host, sem caminho nem query.

| `code` | Onde | Texto pt-BR (`errors.<code>`) | Ação |
|---|---|---|---|
| `invalid_api_key` | adicionar, conversa | A {{vendor}} recusou esta chave. Confira se copiou a chave inteira e se ela ainda está ativa no painel da {{vendor}}. | campo da chave; na conversa: "Ir para Provedores" |
| `permission_denied` | adicionar, conversa | A chave não tem permissão para usar a API de modelos. Confira as permissões da chave no painel da {{vendor}}. | idem |
| `insufficient_quota` | adicionar, conversa | A chave funciona, mas a conta da {{vendor}} está sem crédito ou atingiu o limite de gasto. Adicione crédito no painel dela e tente de novo. | tentar de novo |
| `rate_limited` | adicionar, conversa | A {{vendor}} recebeu pedidos demais em pouco tempo. Tente de novo em {{seconds}} s. | tentar de novo (habilita após `seconds`) |
| `network_unreachable` | todos | Não foi possível falar com {{host}}. Confira a conexão com a internet ou o proxy e tente de novo. | tentar de novo; "Usar {{localModel}}" se houver local |
| `timeout` | todos | {{host}} não respondeu a tempo. Tente de novo em instantes. | tentar de novo |
| `tls_error` | adicionar | A conexão com {{host}} não é segura: o certificado não foi aceito. Confira a URL base. | campo URL |
| `invalid_base_url` | adicionar | Isso não parece uma URL. Use o formato https://servidor/v1. | campo URL |
| `not_openai_compatible` | adicionar | O servidor em {{host}} respondeu, mas não como uma API compatível com a da OpenAI. Confira se a URL termina em /v1. | campo URL |
| `provider_unavailable` | todos | A {{vendor}} está com problemas agora (erro {{status}}). Tente de novo em alguns minutos. | tentar de novo |
| `vault_unavailable` | adicionar | O cofre de senhas do sistema não respondeu, então a chave não foi salva. No Linux, desbloqueie o chaveiro (GNOME Keyring ou KWallet); no Windows, confira o Gerenciador de Credenciais. Depois tente de novo. | tentar de novo |
| `duplicate_provider` | adicionar | Esta chave já está salva como “{{label}}”. | link para o provedor |
| `local_unreachable` | local, conversa | O {{vendor}} não está respondendo em {{address}}. Abra o {{vendor}} e tente de novo. | "Procurar de novo" |
| `local_no_models` | local | O {{vendor}} está rodando, mas não tem modelos. | — |
| `model_not_found` | conversa | {{model}} não está mais disponível na {{vendor}}. Escolha outro modelo. | "Escolher outro modelo" |
| `context_length_exceeded` | conversa | A conversa ficou maior do que {{model}} consegue ler ({{window}} tokens). Comece uma conversa nova ou escolha um modelo com janela maior. | "Nova conversa", "Trocar modelo" |
| `content_blocked` | conversa | A {{vendor}} bloqueou esta resposta pela política de conteúdo dela. | "Trocar modelo" |
| `stream_interrupted` | conversa | A conexão caiu no meio da resposta. O texto recebido até aqui foi mantido. | tentar de novo, trocar modelo |
| `catalog_signature_invalid` | configurações | (5.8) | — |
| `unknown` | todos | Algo deu errado e não sabemos o quê. Tente de novo; se continuar, abra uma issue com o código {{code}}. | tentar de novo |

Após qualquer erro em "Adicionar provedor", o texto termina com `providers.add.nothingSaved` ("Nada foi salvo.").

---

## 10. Movimento

Pouco e funcional. Todos os valores vêm dos tokens de 11.5.

| Elemento | Gatilho | Propriedades | Duração / curva | Com `prefers-reduced-motion: reduce` |
|---|---|---|---|---|
| Diálogo e AlertDialog | abrir / fechar | opacidade 0→1, escala 0,98→1 | `--motion-base` / `--ease-out` (fecha em `--motion-fast`) | só opacidade, `--motion-fast` |
| Popover, menu, tooltip | abrir | opacidade, `translateY(2px)`→0 | `--motion-fast` / `--ease-out` | só opacidade |
| Gaveta da lista (< 1100 px) | abrir / fechar | `translateX(-100%)`→0 | `--motion-slow` / `--ease-out` | sem deslize, só opacidade |
| Cursor do streaming | enquanto gera | opacidade 1↔0 em degrau | 1 s, `steps(1)` | cursor fixo, sem piscar |
| "Pensando…" | aguardando | 3 pontos com opacidade em sequência | 1,2 s em laço | pontos fixos; o texto já diz o estado |
| `LoaderCircle` (testando) | teste em curso | rotação | 1 s linear | ícone parado; o texto "Testando…" basta |
| Botão Copiar | clique | troca de ícone | instantânea | igual |
| "Ir ao fim" | aparece | opacidade | `--motion-fast` | instantâneo |
| Rolagem da conversa | streaming e "Ir ao fim" | `scrollTop` | instantânea (nunca `smooth` durante o streaming); "Ir ao fim" usa `smooth` | sempre instantânea |

Não animam: mensagens entrando, barras do painel de custo, troca de tema, esqueletos (sem brilho deslizante).

---

## 11. Tokens de design (semente do design system)

Cores em OKLCH, no mesmo formato que `web/src/index.css` já usa. **Mudança proposta:** o destaque sai do índigo atual (`--primary`, matiz 277), que é o visual padrão de ferramenta de IA, para um **petróleo** (matiz ~205): sóbrio, técnico, legível nos dois temas e distinto. Os nomes seguem o padrão shadcn onde ele existe, para os componentes copiados funcionarem sem adaptação.

### 11.1 Cor

| Token | Claro | Escuro | Uso |
|---|---|---|---|
| `--background` | `oklch(0.985 0.002 250)` | `oklch(0.18 0.006 250)` | fundo do app |
| `--surface` (= `--card`, `--popover`) | `oklch(1 0 0)` | `oklch(0.21 0.007 250)` | painéis, cards, diálogos, menus |
| `--surface-sunken` | `oklch(0.962 0.003 250)` | `oklch(0.155 0.006 250)` | rail, lista, mensagem do usuário, código, esqueletos |
| `--border` | `oklch(0.905 0.004 250)` | `oklch(0.30 0.008 250)` | divisórias, contornos de card |
| `--border-strong` (= `--input`) | `oklch(0.62 0.008 250)` | `oklch(0.52 0.01 250)` | borda de campos (≥ 3:1) |
| `--foreground` | `oklch(0.24 0.012 250)` | `oklch(0.93 0.004 250)` | texto principal |
| `--muted-foreground` | `oklch(0.48 0.012 250)` | `oklch(0.72 0.01 250)` | texto secundário, metadados |
| `--primary` (destaque) | `oklch(0.48 0.085 210)` | `oklch(0.77 0.085 205)` | botão primário, item ativo, cursor, barras |
| `--primary-foreground` | `oklch(0.99 0 0)` | `oklch(0.18 0.006 250)` | texto sobre o destaque |
| `--accent-soft` | `oklch(0.95 0.02 210)` | `oklch(0.28 0.035 210)` | fundo do item ativo, faixas informativas |
| `--ring` | `oklch(0.55 0.11 210)` | `oklch(0.72 0.10 210)` | anel de foco |
| `--success` / `--success-soft` | `oklch(0.47 0.10 155)` / `oklch(0.96 0.025 155)` | `oklch(0.77 0.12 155)` / `oklch(0.26 0.04 155)` | conectado, rodando |
| `--warning` / `--warning-soft` | `oklch(0.50 0.10 65)` / `oklch(0.965 0.03 85)` | `oklch(0.82 0.11 80)` / `oklch(0.27 0.04 80)` | indisponível, sem criptografia |
| `--destructive` / `--danger-soft` | `oklch(0.51 0.17 27)` / `oklch(0.96 0.02 27)` | `oklch(0.72 0.14 25)` / `oklch(0.26 0.045 25)` | erro, remover |

**Contraste medido** (WCAG, conversão OKLCH → sRGB):

| Par | Claro | Escuro |
|---|---|---|
| texto / fundo, superfície, afundado | 15,75 · 16,44 · 14,72 | 15,30 · 14,42 · 15,91 |
| texto secundário / fundo, superfície, afundado | 6,25 · 6,53 · 5,85 | 7,59 · 7,15 · 7,89 |
| destaque como texto / fundo, superfície, afundado | 6,03 · 6,29 · 5,64 | 9,36 · 8,82 · 9,73 |
| texto sobre o destaque | 6,11 | 9,36 |
| destaque / `--accent-soft` | 5,47 | 7,18 |
| sucesso, aviso, erro / fundo | 6,22 · 5,90 · 6,01 | 9,52 · 10,67 · 7,14 |
| sucesso, aviso, erro / seus fundos suaves | 5,83 · 5,56 · 5,55 | 7,76 · 8,58 · 5,99 |
| anel de foco / fundo, superfície | 4,35 · 4,54 | 7,86 · 7,40 |
| borda de campo / superfície, fundo | 3,64 · 3,49 | 3,22 · 3,42 |

Regra: o destaque não é decoração. Ele marca **a ação principal da tela, o lugar onde você está e o que está vivo** (cursor do streaming). Uma tela tem no máximo um botão primário.

### 11.2 Tipografia

Fontes: **IBM Plex Sans** e **IBM Plex Mono** (SIL OFL-1.1), empacotadas no app pelo `@fontsource` (só pesos 400, 500 e 600; subconjuntos latino e latino estendido). Escolhidas por serem desenhadas para ferramentas técnicas, legíveis em tamanho pequeno, com algarismos tabulares e uma mono da mesma família. Alternativa, se o peso do pacote pesar: pilha do sistema (`system-ui, "Segoe UI", "Noto Sans", sans-serif` e `ui-monospace, "Cascadia Mono", "DejaVu Sans Mono", monospace`), sem mudar mais nada.

| Token | Valor | Uso |
|---|---|---|
| `--font-sans` | `"IBM Plex Sans", system-ui, "Segoe UI", "Noto Sans", sans-serif` | interface |
| `--font-mono` | `"IBM Plex Mono", ui-monospace, "Cascadia Mono", "DejaVu Sans Mono", monospace` | código, chaves mascaradas, URLs |
| `--text-xs` | 12 px / 16 px | metadados, rodapé de mensagem, rótulos do rail |
| `--text-sm` | 13 px / 20 px | listas, tabelas, código |
| `--text-base` | 14 px / 20 px | padrão da interface |
| `--text-md` | 15 px / 24 px | corpo das mensagens (leitura) |
| `--text-lg` | 17 px / 24 px | títulos de seção, títulos dentro do Markdown |
| `--text-xl` | 20 px / 28 px | títulos de página, valores do resumo de custo |
| Pesos | 400 texto, 500 rótulos e botões, 600 títulos | sem 700 |
| Números | `font-variant-numeric: tabular-nums` em tokens, custos, horas e tabelas | |

### 11.3 Espaço, tamanho e raio

| Token | Valor | | Token | Valor |
|---|---|---|---|---|
| `--space-1` | 4 px | | `--radius-sm` | 4 px (código em linha, badges, campos pequenos) |
| `--space-2` | 8 px | | `--radius-md` | 6 px (botões, campos, cards, mensagem do usuário) |
| `--space-3` | 12 px | | `--radius-lg` | 10 px (diálogos, popovers) |
| `--space-4` | 16 px | | `--radius-full` | 9999 px (só indicadores redondos) |
| `--space-5` | 24 px | | `--control-h` | 32 px (44 px com `pointer: coarse`) |
| `--space-6` | 32 px | | `--control-h-sm` | 28 px (barras de ferramenta, linhas de tabela) |
| `--space-7` | 48 px | | `--rail-w` / `--list-w` | 64 px / 280 px |
| | | | `--content-max` | 760 px |

O `--radius` atual (10 px) passa a ser `--radius-lg`; o padrão dos componentes vira `--radius-md`.

### 11.4 Elevação

Sem sombra em cards nem em listas: borda `--border` basta.

| Token | Claro | Escuro | Uso |
|---|---|---|---|
| `--shadow-overlay` | `0 8px 24px oklch(0.2 0.01 250 / 0.12), 0 0 0 1px var(--border)` | `0 8px 24px oklch(0 0 0 / 0.5), 0 0 0 1px var(--border)` | diálogos, popovers, menus, gaveta |
| `--overlay` | `oklch(0.2 0.01 250 / 0.4)` | `oklch(0 0 0 / 0.6)` | fundo atrás de diálogos |

### 11.5 Movimento

| Token | Valor |
|---|---|
| `--motion-fast` | 120 ms |
| `--motion-base` | 160 ms |
| `--motion-slow` | 240 ms |
| `--ease-out` | `cubic-bezier(0.2, 0, 0, 1)` |
| `--ease-in-out` | `cubic-bezier(0.4, 0, 0.2, 1)` |

Com `prefers-reduced-motion: reduce`, os três tempos de movimento com transformação caem para 0 ms e só fica opacidade (tabela 10).

### 11.6 Tema

`class="dark"` no `<html>`, decidido por `settings.theme` (Sistema segue `prefers-color-scheme` e reage à mudança do sistema). O tema é aplicado antes da primeira pintura (script mínimo no `index.html` lendo o valor em cache), para não piscar claro ao abrir no escuro.

---

## 12. Componentes

Estilo shadcn: código copiado para `web/src/components/ui/`, sobre Radix (MIT). Já existem `Button` e `Card`.

| Componente | Base | Variantes / estados | Onde |
|---|---|---|---|
| `Button` (existe) | Radix Slot | `primary`, `secondary` (borda), `ghost`, `destructive`, `icon`; tamanhos `sm` (28) e padrão (32); estados hover, foco, desabilitado, carregando (ícone `LoaderCircle` + texto, largura preservada) | todo lugar |
| `Input`, `Textarea`, `Label` | nativo + `@radix-ui/react-label` | normal, foco, inválido (`aria-invalid` → borda `--destructive`), somente leitura, desabilitado | diálogos, compositor |
| `Dialog`, `AlertDialog` | `@radix-ui/react-dialog`, `-alert-dialog` | padrão, ocupado (`aria-busy`, fechar desabilitado) | 5.3, 5.4, 5.5, 5.6.2, atalhos |
| `Popover` | `@radix-ui/react-popover` | | seletor de modelo, detalhes de uso |
| `Command` | `cmdk` (MIT) | grupo, item, item desabilitado com motivo, vazio | seletor de modelo |
| `DropdownMenu` | `@radix-ui/react-dropdown-menu` | item, item destrutivo, `radio` | `⋯`, nível de raciocínio |
| `Tooltip` | `@radix-ui/react-tooltip` | atraso 500 ms; nunca é o único lugar de uma informação necessária | botões de ícone |
| `RadioGroup` | `@radix-ui/react-radio-group` | | vendor, tema |
| `Select` | `@radix-ui/react-select` | | idioma, moeda, servidor local |
| `ToggleGroup` | `@radix-ui/react-toggle-group` | escolha única | período do custo |
| `Switch` | `@radix-ui/react-switch` | | busca do catálogo |
| `Collapsible` | `@radix-ui/react-collapsible` | | raciocínio |
| `Sheet` | `Dialog` com lado | esquerda | lista em telas estreitas |
| **Novo** `StatusLabel` | — | `ok`, `stopped`, `error`, `busy`; ícone + texto sempre | provedores, seletor |
| **Novo** `Banner` | — | `info`, `success`, `warning`, `danger`; com ou sem ação e botão de fechar; `role` conforme o tipo (`status` ou `alert`) | 5.1-B, erros, avisos |
| **Novo** `Skeleton` | — | linha, bloco; sem animação | carregamentos |
| **Novo** `Badge` | — | `neutral` (ex.: "local") | custos |
| **Novo** `MessageView` | — | usuário, resposta (`waiting`, `slow`, `streaming`, `done`, `stopped`, `failed`) | conversa |
| **Novo** `UsageFooter` | — | conhecido, local, desconhecido, sem tokens | conversa |
| **Novo** `CostBarCell` | — | barra `aria-hidden` + valor em texto | custos |
| **Novo** `Markdown` | `react-markdown` + `remark-gfm` (MIT) | regras de 5.6.7 | conversa |

Dependências novas sugeridas, todas MIT ou OFL-1.1 (passam no verificador de licenças, RNF-OSS-08): os pacotes Radix acima, `cmdk`, `react-markdown`, `remark-gfm`, `i18next` + `react-i18next` (já previstos no ADR-02), `@fontsource/ibm-plex-sans`, `@fontsource/ibm-plex-mono`. **Não** adicionar biblioteca de gráfico, de realce de sintaxe, de animação nem de toast.

---

## 13. Lacunas de contrato (para Arquitetura e Backend)

Coisas que esta especificação precisa e que o SRS ainda não fecha:

| # | Lacuna | Proposta |
|---|---|---|
| L1 | Não há comandos para listar, renomear e excluir conversas | `chat.threads {cursor, limit}` → `{id, title, updated_at, busy}`; `chat.rename {thread_id, title}`; `chat.delete {thread_id}` (uso em `usage_events` fica) |
| L2 | No M1 não existe estúdio de agentes, mas `chat.send` pede `agent_id` ou `thread_id`, e modelo e raciocínio são do agente (HUB-05) | Agente padrão criado pelo núcleo no M1 e modelo **por conversa**: `chat.send` aceita `model?: {provider_id, model_id, reasoning?}`, gravado na conversa. Decisão do Jean (pergunta 1) |
| L3 | `chat.history` precisa trazer, por resposta: `provider_id`, `model_id`, `reasoning`, `status` (`done`/`stopped`/`failed`), `error` (`code`, `params`), tokens (entrada, saída, cache lido/gravado, raciocínio), `est_cost_musd` (ou `null` + motivo `no_price`/`local`), `price_version`, `duration_ms`, raciocínio em texto separado | ampliar o tipo da mensagem |
| L4 | Fim do streaming e texto parcial | usar `task.updated` (`done`/`failed`/`cancelled`) + `usage.recorded`; o núcleo grava o texto parcial em `stopped` e `failed` |
| L5 | `task.stream` com `kind: 'reasoning'` | confirmar que Anthropic, OpenAI e Gemini mapeiam o raciocínio (ou o resumo dele) para esse `kind`; sem raciocínio visível, o `Collapsible` não aparece |
| L6 | Testar de novo um provedor existente | `provider.test {provider_id}` → mesmo resultado de `add_api_key`, sem gravar nada além do estado |
| L7 | `usage.summary` e `usage_daily` | `usage_daily` não tem cache lido/gravado nem raciocínio, e o dia é cortado em UTC (`substr(at,1,10)`); precisa das colunas e de agregação no **fuso local** (`tz` no comando). O resumo devolve também: modelos sem preço (contagem e lista), versões da tabela de preços usadas, cotação (`rate`, `day`, `source`). E fixar: `output_tokens` **inclui** os de raciocínio (normalizar por provedor) |
| L8 | Catálogo | por modelo: `context_window`, `reasoning_levels` (ids + padrão), nome de exibição; por vendor: `console_url` ("Onde criar a chave") |
| L9 | Códigos de erro | adotar ou ajustar a tabela da seção 9; `params` nunca levam segredo |
| L10 | Quando sondar locais | ao abrir, ao entrar em Provedores e sob demanda; sem sondagem periódica; erro `local_unreachable` numa conversa atualiza o estado do provedor (`provider.status`) |
| L11 | `provider.add_api_key` duplicado | recusar com `duplicate_provider` quando vendor + `fingerprint` + `base_url` já existem? (o fingerprint de 4 caracteres pode colidir: comparar o hash da chave no núcleo) |

---

## 14. Ideias para depois (fora do M1)

- Busca nas conversas (o `messages_fts` já existe).
- Trocar a chave de um provedor sem remover (rotação).
- Ocultar um local detectado sozinho.
- Realce de sintaxe nos blocos de código (medir o peso antes).
- Ler a resposta inteira em voz alta ao terminar (preferência), depois de testar com usuários de leitor de tela.
- Paleta de comandos (`Ctrl+K`) e atalhos por módulo.
- Anexos e `@arquivo` no compositor (BIB-04, M4).
- Editar e reenviar uma mensagem; gerar de novo com outro modelo lado a lado.
- Aviso ao colar algo com cara de chave no compositor.
- Dica de prefixo ao colar chave no provedor errado (ex.: chave da OpenAI no campo da Anthropic).
- Custos por agente e workflow (M2, M5), orçamentos e alertas (M6), cota de assinatura (M3).
- Exportar conversa em Markdown.

---

## 15. Perguntas abertas para o Jean

1. **Modelo por conversa ou por agente no M1?** O PRD fala em modelo por agente (HUB-05), mas o M1 não tem estúdio de agentes. A proposta é um agente padrão invisível e o modelo guardado na conversa; no M2, cada agente tem o seu e a conversa herda dele. (L2)
2. **Cor de destaque:** trocar o índigo atual pelo petróleo (seção 11.1)? O índigo é o visual mais comum de produto de IA hoje.
3. **Fontes empacotadas** (IBM Plex, algumas centenas de KB no instalador) ou fontes do sistema (zero peso, aparência diferente entre Windows e Linux)?
4. **Moeda padrão** por idioma (pt-BR → BRL, en → USD) está bom? A cotação diária é mais uma saída de rede, já prevista no SRS 8.6, que precisa entrar na política de privacidade.
5. **Leitor de tela:** anunciar só "Resposta pronta" (proposta) ou ler a resposta inteira ao terminar? Vale um teste rápido com 2 ou 3 usuários de NVDA/Orca antes do M8.

---

## 16. Para o QA: estados que precisam de teste

E2E (Playwright no `web/` com o núcleo simulado) e acessibilidade (axe + teclado + Orca/NVDA manual):

- Primeira abertura: A (nada), A sem modelos locais, B (local detectado), C (configurado sem conversas), falha do `app.hello`.
- Adicionar provedor, um teste por erro da seção 9 marcado "adicionar", mais: sucesso, URL `http://` remota (aviso), chave com espaço no meio, chave vazia, Esc bloqueado durante o teste.
- **Segredo:** depois de salvar, a chave não aparece em nenhum nó do DOM, título, `aria-*`, URL, `localStorage`/`sessionStorage`, cache de consultas nem console; só `••••` + 4 caracteres. Repetir após erro (o valor só existe no `input`).
- Locais: detectado, parado, endereço manual certo e errado, sem modelos.
- Remover provedor: confirmação do núcleo, conversa que usava o modelo mostra "indisponível".
- Conversa: vazia, envio, streaming até o fim, parar (botão e Esc), `slow` aos 30 s, erro antes do primeiro delta, erro no meio, tentar de novo, trocar modelo no meio (divisor e cabeçalho com o modelo certo em cada resposta), trocar nível de raciocínio, modelo sem níveis (controle some), IME (Enter não envia durante composição), rolagem presa ao fim e solta ao rolar para cima.
- Markdown: títulos rebaixados, tabela larga, bloco de código aberto durante o streaming, link `javascript:` vira texto, imagem não carrega, HTML não renderiza.
- Custos: períodos, BRL/USD com cotação, sem cotação, modelo sem preço (total não o soma como zero e diz que há desconhecido), só locais, vazio, mais de uma versão da tabela.
- Leitor de tela: durante o streaming nada é anunciado além do status; no fim, "Resposta pronta" uma vez.
- Tema claro e escuro, zoom 200% (janela 1280), `prefers-reduced-motion`, idioma en sem texto em pt-BR sobrando.
