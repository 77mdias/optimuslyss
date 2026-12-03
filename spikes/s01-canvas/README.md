# Spike S-01: canvas com 300 nós e 400 arestas

App descartável que responde ao spike S-01 do SRS (§15). O relatório com números e decisão está em
[`docs/spikes/S-01-canvas.md`](../../docs/spikes/S-01-canvas.md). Nada daqui entra no produto.

## Reproduzir em 1 comando

```sh
./run.sh
```

Instala, compila (`vite build` + `cargo build --release -j 4`) e roda a matriz padrão: WebKitGTK (casca Tauri)
e Chrome com janela (proxy do WebView2), com todas as CPUs e com `taskset -c 0-3`, 3 repetições,
degrau 0 da escada. Cada execução abre uma janela em tela cheia por ~35 s; não mexa no mouse nem cubra a
janela. Os JSON ficam em `results/` e a tabela em `results/summary.md`.

Variáveis: `LADDERS="0 1 2 3"` (degraus da escada do ADR-02, cumulativos), `ENGINES="webkit chrome"`,
`CPUS="all 0-3"`, `REPS=3`, `SECONDS_PER_SCENARIO=10`.

Requisitos: Node 24, pnpm 11, Rust estável, `webkit2gtk4.1-devel` (Fedora) ou `libwebkit2gtk-4.1-dev`
(Ubuntu), Google Chrome instalado (o Playwright usa `channel: "chrome"`), sessão gráfica.

## O que o roteiro faz

1. Gera o grafo por semente fixa (`src/graph.ts`), abre em `fitView` (todos os nós visíveis).
2. Espera 2 s, mede 1 s parado (taxa de atualização da tela), depois três cenários de 10 s cada,
   com eventos sintéticos de mouse e roda (o mesmo caminho de código do d3-zoom/d3-drag do xyflow):
   arrastar a tela em círculo, zoom de vaivém entre o encaixe e 1,5×, arrastar 1 nó em círculo.
3. Grava o intervalo entre quadros de `requestAnimationFrame` e calcula p50 em fps e p95 em ms.
4. Confere que a entrada sintética mexeu mesmo na tela (`sanity`); `summarize.mjs` recusa execuções em que não mexeu.

Degraus (`?ladder=N`): 1 nível de detalhe abaixo de 50% de zoom; 2 + `onlyRenderVisibleElements`;
3 + arestas numa camada `<canvas>` única.
