# Spike S-01: `@xyflow/react` 12 com 300 nós e 400 arestas

- **Status:** concluído. Linux medido no WebKitGTK; Windows medido **por proxy** (Chrome, mesmo motor Blink do WebView2).
- **Data:** 2026-12-03
- **Código:** [`spikes/s01-canvas/`](../../spikes/s01-canvas/) (reproduz com `./run.sh`); dados brutos em `spikes/s01-canvas/results/`.
- **Origem:** SRS §15 (S-01), ADR-02, §12.2.

## 1. Pergunta

`@xyflow/react` 12 com 300 nós e 400 arestas atinge a meta da §12.2 no WebKitGTK (Linux) e no motor do
WebView2 (Windows)?

- **Meta:** p50 ≥ 58 fps **e** p95 do tempo de quadro ≤ 20 ms ao (a) arrastar a tela, (b) dar zoom, (c) arrastar 1 nó.
- **Piso para lançar no Linux:** p50 ≥ 45 fps.

## 2. Resposta curta

- **WebKitGTK sem recuo: não.** Arrastar a tela fica em 25–28 fps e o zoom em 32–36 fps, **abaixo do piso**.
- **WebKitGTK com o degrau 1 (nível de detalhe): arrastar a tela e arrastar nó batem a meta** (≈ 60 fps, p95 18–19 ms).
  **O zoom não bate em nenhum degrau:** sobe de 42 fps (degrau 1) para 56 fps (degrau 3), acima do piso, mas o p95 fica em 46–54 ms.
- **Blink (proxy do WebView2) sem recuo:** p50 ≥ 58 fps nos três cenários; p95 ≤ 20 ms na maioria, mas não em todos
  (zoom com 12 CPUs: 33 ms). Com os degraus 1+2, p95 cai para ≈ 16,7 ms.
- **Decisão:** **seguir com `@xyflow/react` e aplicar o recuo no M5** (degraus 1 e 2 em todas as plataformas; degrau 3 só no Linux).
  O degrau 4 (renderizador próprio) **não é necessário para lançar**, mas fica registrado como necessário se o
  zoom no Linux tiver de bater a meta cheia (p95 ≤ 20 ms). Detalhes na seção 6.

## 3. Método

- **App:** casca Tauri v2 mínima + Vite + React 19 + `@xyflow/react` 12, em `spikes/s01-canvas/` (fora do workspace
  Cargo e do `web/`). Build de produção (assets embutidos, sem servidor de desenvolvimento).
- **Grafo:** 300 nós e 400 arestas gerados por semente fixa (`0x5eed01`, PRNG mulberry32), em grade 20 × 15 com
  ruído, arestas majoritariamente da esquerda para a direita (como um workflow). Arestas bezier padrão do xyflow.
- **Nó:** componente memoizado (`React.memo`) de 180 × 72 px com ícone em texto, título, subtítulo, 2 portas de entrada
  e 2 de saída (`Handle`), sombra e borda arredondada.
- **Roteiro automatizado (30 s):** abre em `fitView` (todos os 300 nós visíveis, zoom 0,365), espera 2 s, mede 1 s parado
  e roda três cenários de 10 s, com eventos sintéticos de mouse e roda despachados a cada quadro (passam pelo mesmo
  código do d3-zoom/d3-drag que o xyflow usa para entrada real):
  - (a) **arrastar a tela:** botão pressionado no painel, mouse em círculo de 250 px (1 volta a cada 2 s);
  - (b) **zoom:** roda no centro, vaivém entre o zoom de encaixe (0,365) e 1,5× (cruza o limiar de 50%);
  - (c) **arrastar 1 nó:** o nó mais perto do centro, em círculo de 200 px.
- **Medida:** intervalo entre callbacks de `requestAnimationFrame`. p50 em fps = 1000 / mediana do intervalo;
  p95 em ms = percentil 95 do intervalo. Também gravamos média, máximo e % de quadros > 20 ms.
- **Autoverificação:** cada execução grava o deslocamento máximo da tela e do nó e a faixa de zoom alcançada; o
  `summarize.mjs` recusa execuções em que a entrada sintética não mexeu no canvas.
- **Matriz:** 2 motores × 2 configurações de CPU (todas as 12 threads e `taskset -c 0-3`) × 4 degraus (0 a 3) ×
  3 repetições = 48 execuções de 30 s, em tela cheia 1920 × 1080. A tabela mostra a mediana das 3 repetições e a pior.
- **Degraus da escada (cumulativos, flag `?ladder=N`):**
  1. nível de detalhe por zoom: abaixo de 50% o nó vira caixa sem rótulo nem alças (o seletor do store devolve um
     booleano, então os nós só re-renderizam ao cruzar o limiar);
  2. \+ `onlyRenderVisibleElements`;
  3. \+ arestas numa camada `<canvas>` 2D única sob os nós (xyflow recebe `edges=[]`), redesenhada no máximo 1 vez por quadro.

## 4. Ambiente

| Item | Valor |
|---|---|
| SO | Fedora 45, kernel 7.3.4 |
| Sessão | GNOME Shell 51.1 / Mutter 51.1, **Wayland** |
| Tela | 1920 × 1080, escala 1×, **180 Hz** (rAF ocioso medido: 178,6 Hz no Chrome, 166,7 Hz no WebKit) |
| CPU | AMD Ryzen 5 4600G, 6 núcleos / 12 threads |
| GPU | AMD Radeon RX 5700 XT dedicada (Navi 10), Mesa 26.2.7 (radeonsi) |
| RAM | 16 GB (≈ 4–5 GB livres durante as medições) |
| WebKitGTK | 2.54.3 (`webkit2gtk4.1`), via Tauri 2.13.0 / wry 0.58.2; UA `AppleWebKit/605.1.15` |
| Blink | Google Chrome 158.0.8127.36, com janela (`--ozone-platform=wayland`), via Playwright 1.65.2 (`channel: "chrome"`); WebGL: ANGLE / radeonsi |
| Libs | React 19.3.1, `@xyflow/react` 12.12.1, Vite 8.4.1 |
| Carga da máquina | outros agentes compilavam ao mesmo tempo: load average de 1 min entre 3,5 e 8,9 (mediana 5,4) durante a matriz; registrado por execução em `results/runs.log` |

## 5. Resultados

p50 em fps e p95 em ms: mediana de 3 repetições / pior repetição. Em **negrito** o que bate a meta (p50 ≥ 58 e p95 ≤ 20).
"CPUs 12" = sem restrição; "0-3" = `taskset -c 0-3`.

### 5.1 WebKitGTK 2.54.3 (casca Tauri, Linux)

| Degrau | CPUs | Cenário | p50 fps | p95 ms | % quadros > 20 ms | Meta | Piso (≥ 45) |
|---|---|---|---|---|---|---|---|
| 0 | 12 | arrastar tela | 27,8 / 25,6 | 47 / 51 | 99,3 | não | **não** |
| 0 | 12 | zoom | 35,7 / 35,7 | 58 / 61 | 79,4 | não | **não** |
| 0 | 12 | arrastar nó | 45,5 / 43,5 | 29 / 31 | 65,5 | não | sim (no limite) |
| 0 | 0-3 | arrastar tela | 25,0 / 22,2 | 58 / 65 | 99,5 | não | **não** |
| 0 | 0-3 | zoom | 32,3 / 30,3 | 57 / 66 | 88,0 | não | **não** |
| 0 | 0-3 | arrastar nó | 45,5 / 40,0 | 30 / 34 | 59,3 | não | sim (no limite) |
| 1 | 12 | arrastar tela | **58,8 / 58,8** | **18 / 19** | 0,5 | **sim** | sim |
| 1 | 12 | zoom | 43,5 / 43,5 | 37 / 40 | 57,6 | não | **não** |
| 1 | 12 | arrastar nó | **58,8 / 58,8** | **18 / 19** | 0,2 | **sim** | sim |
| 1 | 0-3 | arrastar tela | **58,8 / 58,8** | **19 / 20** | 1,8 | **sim** | sim |
| 1 | 0-3 | zoom | 41,7 / 40,0 | 49 / 55 | 66,0 | não | **não** |
| 1 | 0-3 | arrastar nó | **58,8 / 58,8** | 18 / 21 | 0,7 | sim (mediana) | sim |
| 2 | 12 | arrastar tela | 58,8 / 58,8 | 25 / 26 | 10,2 | não (p95) | sim |
| 2 | 12 | zoom | 47,6 / 45,5 | 54 / 61 | 52,0 | não | sim |
| 2 | 12 | arrastar nó | 58,8 / 58,8 | 20 / 26 | 2,8 | sim (mediana) | sim |
| 2 | 0-3 | arrastar tela | **58,8 / 58,8** | **19 / 20** | 3,2 | **sim** | sim |
| 2 | 0-3 | zoom | 55,6 / 50,0 | 48 / 56 | 40,5 | não | sim |
| 2 | 0-3 | arrastar nó | **58,8 / 58,8** | **18 / 18** | 0,3 | **sim** | sim |
| 3 | 12 | arrastar tela | **58,8 / 58,8** | **18 / 19** | 0,3 | **sim** | sim |
| 3 | 12 | zoom | 55,6 / 55,6 | 46 / 54 | 38,3 | não | sim |
| 3 | 12 | arrastar nó | **58,8 / 58,8** | **18 / 18** | 0,7 | **sim** | sim |
| 3 | 0-3 | arrastar tela | **58,8 / 58,8** | **18 / 18** | 0,3 | **sim** | sim |
| 3 | 0-3 | zoom | 55,6 / 55,6 | 46 / 49 | 35,4 | não | sim |
| 3 | 0-3 | arrastar nó | **58,8 / 58,8** | **18 / 18** | 0,3 | **sim** | sim |

Nota de leitura: o WebKit entrega carimbos de `requestAnimationFrame` em milissegundos inteiros, então 58,8 fps é o
balde de 17 ms, que corresponde a 3 vsyncs de 5,56 ms (180 Hz), ou seja, ≈ 60 fps. A precisão aqui é de ±1 ms.

### 5.2 Blink / Chrome 158 (proxy do WebView2)

| Degrau | CPUs | Cenário | p50 fps | p95 ms | % quadros > 20 ms | Meta |
|---|---|---|---|---|---|---|
| 0 | 12 | arrastar tela | **65,4 / 60,2** | **16,8** / 23,0 | 4,4 | sim (mediana) |
| 0 | 12 | zoom | 60,2 / 59,9 | 33,3 / 33,4 | 19,3 | não (p95) |
| 0 | 12 | arrastar nó | 62,5 / 62,5 | 20,3 / 24,7 | 5,6 | não (p95 no limite) |
| 0 | 0-3 | arrastar tela | **89,3 / 60,2** | **18,1** / 22,9 | 4,4 | sim (mediana) |
| 0 | 0-3 | zoom | **178,6 / 59,9** | **16,7** / 23,1 | 2,3 | sim (mediana) |
| 0 | 0-3 | arrastar nó | **90,1 / 64,5** | **19,8** / 20,1 | 4,9 | sim (mediana) |
| 1 | 12 | arrastar tela | 178,6 / 74,6 | 22,5 / 22,5 | 7,5 | não (p95) |
| 1 | 12 | zoom | **178,6 / 178,6** | **16,6 / 16,7** | 3,5 | **sim** |
| 1 | 12 | arrastar nó | 178,6 / 169,5 | 22,6 / 23,1 | 8,7 | não (p95) |
| 1 | 0-3 | arrastar tela | 175,4 / 54,9 | 22,5 / 22,9 | 7,1 | não (p95) |
| 1 | 0-3 | zoom | **178,6 / 59,9** | **16,7** / 22,8 | 3,6 | sim (mediana) |
| 1 | 0-3 | arrastar nó | 178,6 / 56,5 | 22,4 / 22,5 | 6,6 | não (p95) |
| 2 | 12 | arrastar tela | **60,2 / 59,9** | **16,8** / 22,5 | 2,0 | sim (mediana) |
| 2 | 12 | zoom | **178,6** / 55,6 | **16,7** / 22,2 | 3,9 | sim (mediana) |
| 2 | 12 | arrastar nó | **59,9** / 53,2 | **16,7** / 21,2 | 0,9 | sim (mediana) |
| 2 | 0-3 | arrastar tela | **60,2 / 59,9** | **16,8** / 24,5 | 2,8 | sim (mediana) |
| 2 | 0-3 | zoom | **178,6 / 90,9** | **16,7** / 22,4 | 4,5 | sim (mediana) |
| 2 | 0-3 | arrastar nó | **60,2 / 60,2** | **16,7 / 16,7** | 1,3 | **sim** |
| 3 | 12 | arrastar tela | 57,8 / 56,5 | 20,6 / 20,9 | 9,9 | não (no limite) |
| 3 | 12 | zoom | 59,9 / 59,5 | 21,1 / 22,2 | 10,5 | não (no limite) |
| 3 | 12 | arrastar nó | 55,9 / 55,6 | 19,4 / 20,0 | 0,4 | não (p50) |
| 3 | 0-3 | arrastar tela | 59,9 / 57,1 | 20,4 / 20,5 | 8,2 | não (no limite) |
| 3 | 0-3 | zoom | 56,5 / 56,2 | 21,0 / 21,5 | 11,8 | não (no limite) |
| 3 | 0-3 | arrastar nó | 55,2 / 55,2 | 19,7 / 19,8 | 0,7 | não (p50) |

Nota de leitura: o Chrome no Wayland alterna o ritmo de quadros entre 180 Hz e 60 Hz de uma execução para outra
(em 5 das 24 execuções o rAF ocioso já saiu em 59,9 Hz). Por isso o p50 pula entre ≈ 60 e ≈ 178 fps sem mudança de
carga real. O que importa para a meta é que o **pior** p50 no degrau 0 ficou em ≥ 59,9 fps nos três cenários; o p95 é
a métrica que separa os casos.

### 5.3 Sondagens exploratórias (fora da matriz, 1 execução de 3 s cada, WebKitGTK degrau 0)

Feitas antes da matriz para descartar configuração errada. São indícios, não resultados (amostra curta, máquina com carga):

| Variável | arrastar tela | zoom | arrastar nó |
|---|---|---|---|
| padrão | 18 fps | 26 fps | 30 fps |
| `WEBKIT_DISABLE_DMABUF_RENDERER=1` | 11 fps | 10 fps | 44 fps |
| `GDK_BACKEND=x11` (XWayland) | 21 fps | 33 fps | 32 fps |
| `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` | 32 fps | 29 fps | 44 fps |
| `WEBKIT_DISABLE_COMPOSITING_MODE=1` | 24 fps | 29 fps | 59 fps |

Nenhuma variável resolve o degrau 0. Desligar o DMA-BUF (o contorno citado na §12.1 para NVIDIA) **piora** nesta GPU AMD.
A rasterização por CPU (Skia) pareceu melhor que a por GPU, o que vale investigar no M5 (ver riscos).

## 6. Degraus aplicados e decisão

O Linux no degrau 0 ficou **abaixo do piso** (não "entre 45 e 58"), então aplicamos a escada inteira, em ordem, medindo a cada degrau:

1. **Nível de detalhe por zoom:** o maior ganho. Arrastar tela vai de 26 para ≈ 60 fps e arrastar nó de 45 para ≈ 60 fps
   no WebKit, ambos dentro da meta. O zoom sobe de 34 para 42–44 fps, ainda abaixo do piso.
2. **`onlyRenderVisibleElements`:** leva o zoom acima do piso (48–56 fps). Efeito colateral: com 12 CPUs o p95 de
   arrastar tela piorou (18 → 25 ms), porque montar/desmontar nós ao entrar e sair da vista custa quadros.
3. **Arestas em `<canvas>`:** no WebKit estabiliza tudo (arrastar tela e nó em ≈ 60 fps, p95 18 ms; zoom 55,6 fps com
   12 e com 4 CPUs). **No Blink piora** (p50 55–60, p95 ≈ 20–21 ms): o SVG do Blink já é barato e o redesenho
   do canvas inteiro a cada quadro custa mais.
4. **Renderizador próprio:** **não aplicado**. Registro: seria necessário só para o zoom no Linux bater a meta cheia.
   Em nenhum degrau o zoom do WebKit ficou com p95 ≤ 20 ms (melhor: 46 ms). Durante o zoom o WebKitGTK re-rasteriza
   os nós visíveis a cada mudança de escala; isso não some removendo DOM.

**Decisão: seguir com `@xyflow/react` e aplicar o recuo no M5.**

- **Todas as plataformas:** degraus 1 e 2 ligados por padrão (nível de detalhe abaixo de 50% e `onlyRenderVisibleElements`).
- **Linux:** também o degrau 3 (arestas em `<canvas>`). No Windows, arestas continuam em SVG do xyflow.
- **Meta no Linux:** arrastar tela e arrastar nó batem a meta cheia; o **zoom fica acima do piso (≈ 56 fps) mas abaixo da
  meta** (p95 ≈ 46 ms), medido numa tela de 180 Hz. **Lançar no Linux fica condicionado** a repetir a matriz do zoom
  numa tela de 60 Hz com GPU integrada antes de fechar o M5: a 60 Hz um quadro de 18 ms perde o vsync e vira 33 ms, o
  que pode levar o p50 do zoom para perto de 30 fps, abaixo do piso de 45 (§7). Se isso acontecer, o degrau 4 volta à mesa
  só para o zoom.
- **Não mudar de biblioteca nem partir para o degrau 4 agora.** O modelo do documento e o protocolo (§9) não mudam.

## 7. Limitações (o que este spike não prova)

- **Windows não medido.** O Blink do Chrome 158 no Linux/Wayland é um proxy: o WebView2 usa o mesmo motor, mas outro
  compositor (DirectComposition), outro driver de GPU e outro ritmo de quadros. Confirmar no Windows 11 da referência.
- **Hardware mais forte que a referência.** CPU de 6 núcleos/12 threads e **GPU dedicada RX 5700 XT**; a referência tem
  4 núcleos/8 threads e **GPU integrada**. O `taskset -c 0-3` restringe a CPU, mas **não dá para simular a GPU integrada**.
  Como o gargalo do WebKit parece ser rasterização/composição (restringir a CPU pareceu mudar pouco, mas os degraus foram medidos em momentos de carga diferente, então isso não está provado), a GPU
  integrada é justamente o que pode piorar o resultado. O 4600G tem iGPU Vega, mas ela não está ativa nesta máquina.
- **Tela de 180 Hz, referência de 60 Hz.** Aqui um quadro atrasado custa 5,6 ms a mais; numa tela de 60 Hz custa 16,7 ms.
  Quadros de 18–22 ms medidos aqui podem virar 33 ms a 60 Hz, o que pioraria o p95. Não alteramos a taxa da tela do usuário.
- **Máquina com carga.** Outros agentes compilavam durante a matriz (load 3,5–8,9). O `taskset -c 0-3` não impede que
  outros processos usem os mesmos núcleos. As 3 repetições e a coluna "pior" mostram o espalhamento.
- **rAF mede o ritmo do thread principal**, não quadros descartados pelo compositor depois dele. Precisão de 1 ms no WebKit.
- **Entrada sintética:** eventos de mouse e roda despachados por JS a cada quadro (1 evento por quadro). Mouse real gera
  mais eventos; navegadores agrupam por quadro, então o efeito deve ser pequeno, mas não foi medido.
- **Ubuntu 24.04 não medido** (a referência da §12.1). O Fedora 45 traz WebKitGTK 2.54.3; o Ubuntu 24.04 LTS traz uma
  versão mais antiga, que pode ter desempenho diferente.
- **Repetições refeitas:** 4 das 48 execuções da primeira passada foram descartadas porque a autoverificação de
  deslocamento tinha um erro (o caminho circular volta ao ponto de partida); a verificação foi corrigida e essas 4
  execuções foram refeitas. As outras 44 vêm da primeira passada.
- **Travamento ocasional:** numa sondagem curta, 1 execução do WebKit não terminou (a janela provavelmente perdeu o
  foco e o rAF foi suspenso). Na matriz completa nenhuma falhou; o `run.sh` registra e segue se acontecer.

## 8. Riscos que sobram e próximos passos

| Risco | Impacto | O que fazer |
|---|---|---|
| Zoom no Linux abaixo da meta (≈ 56 fps, p95 ≈ 46 ms) | zoom "pesado" no Linux | M5: testar escalar o viewport por `transform` com `will-change` durante o gesto e re-rasterizar só no fim (não medido aqui); se não bastar, degrau 4 só para o zoom |
| GPU integrada e tela de 60 Hz da referência podem derrubar o Linux abaixo do piso | lançamento no Linux | medir de novo na máquina de referência (Ubuntu 24.04, iGPU, 60 Hz) antes de fechar o M5, com o mesmo `./run.sh` |
| WebView2 real não medido | meta no Windows não confirmada | rodar o mesmo build no Windows 11 (Tauri + WebView2) quando houver máquina; o roteiro e a coleta já funcionam pelo comando Tauri `finish` |
| Rasterização por GPU do WebKitGTK 2.54 lenta nesta GPU (indício da 5.3) | desempenho varia por driver/distro | investigar no M5 se forçar Skia por CPU melhora de forma consistente; manter `WEBKIT_DISABLE_DMABUF_RENDERER` desligado por padrão |
| Degrau 2 piora o p95 ao arrastar a tela no WebKit com 12 CPUs | engasgos ao entrar/sair nós da vista | no M5, só ligar `onlyRenderVisibleElements` abaixo do zoom em que os nós viram caixas, ou medir com margem de pré-renderização |
| Degrau 3 piora no Blink | Windows mais lento se usar canvas | manter arestas SVG no Windows (decisão acima) |

## 9. Como reproduzir

```sh
cd spikes/s01-canvas
./run.sh                    # degrau 0, os dois motores, 12 e 4 CPUs, 3 repetições
LADDERS="0 1 2 3" ./run.sh  # matriz completa deste relatório (~45 min)
```

Requisitos e detalhes no [`README` do spike](../../spikes/s01-canvas/README.md).
