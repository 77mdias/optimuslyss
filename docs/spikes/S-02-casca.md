# Spike S-02: tamanho e memória da casca Tauri v2

## Pergunta
Quanto pesam o instalador e a memória ociosa de uma casca Tauri v2 com React + shadcn? (SRS §15)

Critério de saída: NSIS, `.deb` e `.rpm` ≤ 30 MB; memória ociosa ≤ 250 MB (núcleo + processos da webview, tela inicial, 10 min parado, RSS somado da árvore); núcleo sozinho ≤ 80 MB; AppImage medido (estimativa 70–100 MB).

## O que foi medido
- **Casca:** `apps/desktop` (Tauri 2.13.0, o mesmo do S-06) com o build do `web/`: React 19, Tailwind CSS 4.3, componentes no padrão shadcn/ui (`Button`, `Card`, com `class-variance-authority`, `tailwind-merge`, `@radix-ui/react-slot`) e ícones Lucide. A tela inicial chama `app.hello` e mostra o resultado. Sem telas de produto. JS 260,7 kB (82,4 kB gzip), CSS 10,7 kB.
- **Tamanho:** `tauri build` (`node web/node_modules/@tauri-apps/cli/tauri.js build`, em `apps/desktop`). Localmente gera deb, rpm e AppImage; o workflow `.github/workflows/desktop-build.yml` gera o NSIS no `windows-latest` (`webviewInstallMode = downloadBootstrapper`, instalação por usuário, ADR-14) e deb/rpm/AppImage no `ubuntu-22.04`, publica a tabela no resumo do job e falha se NSIS/deb/rpm passarem de 30 MiB.
- **Memória:** `scripts/measure-rss.sh <binário> 600 60` abre o app, deixa parado na tela inicial e, a cada 60 s, soma para a árvore de processos (o processo do app, `WebKitWebProcess`, `WebKitNetworkProcess`) três medidas:
  - **RSS:** o que o SRS pede; conta as bibliotecas compartilhadas (libwebkit2gtk, GTK, Mesa) em cada processo, então é um teto que conta a mesma página várias vezes;
  - **USS:** só as páginas privadas de cada processo, o que some quando o app fecha (piso);
  - **PSS:** divide cada página compartilhada entre os processos que a usam; cai quando outro app WebKitGTK está aberto.

## Ambiente
- Fedora 45, GNOME em Wayland, kernel 7.3.4, WebKitGTK 2.54.3 do sistema. AMD Ryzen 5 4600G (6 núcleos / 12 threads), 15 GB de RAM, GPU AMD Radeon RX 5600/5700 (Navi 10). Mais forte que a máquina de referência (SRS §12.1) em CPU e GPU; a memória ociosa depende pouco da CPU, mas o driver de GPU muda a memória da webview.
- Durante as medições a máquina estava sob pressão de memória (outros agentes compilando; swap 7 de 8 GB em uso) e havia outro app WebKitGTK aberto (o spike S-01), o que baixa o PSS. Ver "Riscos".
- Build: release, `CARGO_BUILD_JOBS=4`, Rust 1.100.0.

## Resultados

### Tamanho
| Artefato | Local (Fedora 45) | CI (Ubuntu 22.04 / Windows) | Meta |
|---|---:|---:|---|
| NSIS `Optimuslyss_0.0.0_x64-setup.exe` | — | 2.036.717 B (1,94 MiB) | ≤ 30 MB: ok |
| `.deb` | 3.293.860 B (3,14 MiB) | 3.247.726 B (3,10 MiB) | ≤ 30 MB: ok |
| `.rpm` | 3.299.338 B (3,15 MiB) | 3.253.231 B (3,10 MiB) | ≤ 30 MB: ok |
| AppImage | 113.109.496 B (107,87 MiB) | 81.558.008 B (77,78 MiB) | só medir; estimativa 70–100 MB |
| Binário `oly-desktop` (release, sem strip extra) | 11.073.144 B | — | — |

- O rpm instalado ocupa 11,3 MB e depende de `libwebkit2gtk-4.1.so.0` e `libgtk-3.so.0` do sistema.
- O AppImage embute o WebKitGTK da máquina que gerou: `libwebkit2gtk-4.1` 91 MiB, `libjavascriptcoregtk` 34 MiB, `libicudata` 32 MiB (316 MiB descompactado no Fedora 45). Por isso o do Fedora 45 (WebKitGTK 2.54) é maior que o do Ubuntu 22.04. O bundler do Tauri também baixa `linuxdeploy`, `AppRun` e um plugin GStreamer do GitHub na hora do build.
- Run do CI com os artefatos: https://github.com/77mdias/optimuslyss/actions/runs/47195559449

### Memória ociosa (Linux, tela inicial)
Três execuções de 10 min (amostra a cada 60 s), binário release do sistema (o mesmo do deb/rpm, usa o WebKitGTK 2.54.3 do Fedora) e AppImage local, abertos ao mesmo tempo. Valores em MiB.

| Execução | Medida | Árvore inteira | Processo do app ("núcleo") | Meta |
|---|---|---:|---:|---|
| 1, binário, t=600 s | RSS | 338 | 147 | árvore ≤ 250, núcleo ≤ 80 |
| 1, binário, t=600 s | PSS | 145 | — | |
| 2, binário, t=300 s ¹ | RSS / PSS / USS | 419 / 213 / 163 | 164 / 76 / 54 | |
| 3, binário, t=600 s | RSS / PSS / USS | 391 / 199 / 147 | 153 / 71 / 47 | |
| 3, AppImage, t=600 s ² | RSS / PSS / USS | 222 / 116 / 96 | 102 / 52 / 42 | |
| 2, AppImage, t=300 s ¹ | RSS / PSS / USS | 405 / 221 / 163 | 159 / 81 / 59 | |

¹ Na execução 2 os dois apps foram encerrados por fora entre 300 e 360 s (sem mensagem no log do app; provavelmente o `systemd-oomd`, com a swap quase cheia). Vale só até 300 s. Na execução 1 o AppImage também foi encerrado nesse intervalo; o script agora registra o código de saída.
² Na execução 3 o AppImage caiu de ~400 para ~222 MiB de RSS no primeiro minuto: páginas de arquivo devolvidas sob pressão de memória. Não é um número de repouso confiável; o do binário do sistema é.

De onde vem o RSS do processo do app (execução 1, aos ~7 min, `/proc/<pid>/status`): `RssAnon` 34 MiB, `RssFile` 113 MiB (bibliotecas GTK, WebKitGTK, Mesa mapeadas), `RssShmem` 4 MiB. Ou seja, o "núcleo" Rust em si (vazio neste spike) é pequeno; o que pesa é a parte de interface do WebKitGTK que roda no mesmo processo.

Leitura contra as metas (binário do sistema, que é o que o deb/rpm instala):
- **Árvore ≤ 250 MB:** falha pelo **RSS somado** (338–419 MiB), passa por **PSS** (145–213 MiB) e por **USS** (147–163 MiB). **Provisório:** a medição foi feita com 7 de 8 GB de swap em uso, e páginas em swap não entram no PSS nem no USS, então esses números estão subestimados. Medir de novo em ambiente limpo (tela inicial, 10 min parado, sem outro app WebKitGTK aberto), somando também o `SwapPss`, que o script agora mostra numa coluna própria; pode ser no fim do M1. A métrica oficial passou a ser PSS somado da árvore e USS do núcleo (PR #7).
- **Núcleo ≤ 80 MB:** falha pelo RSS do processo (147–164 MiB), passa por USS (47–54 MiB) e por PSS (71–76 MiB, perto do limite). Também provisório, pelo mesmo motivo.
- O RSS somado conta a libwebkit2gtk duas vezes (processo do app e `WebKitWebProcess`) e conta bibliotecas que o sistema já tem carregadas para outros apps GTK. Não mede o que o app custa.

## Decisão
- **Tamanho: seguir.** NSIS 1,94 MiB, deb/rpm ~3,1 MiB, muito abaixo de 30 MB. O workflow vira o portão: falha se passar de 30 MiB.
- **AppImage: medido, seguir como formato secundário.** 78 MiB no Ubuntu 22.04 (dentro da estimativa), 108 MiB no Fedora 45 (acima). Depende do WebKitGTK de quem gera.
- **Memória: mudar a métrica, não a stack.** Proposta para o SRS §12.2 (decisão do Jean / `titan-arquitetura`): medir a memória ociosa como **PSS somado da árvore** (meta ≤ 250 MB) e o núcleo como **USS do processo do app** (meta ≤ 80 MB), com `scripts/measure-rss.sh`, que já imprime as três medidas. Com essas métricas a casca passa: PSS 145–213 MiB e USS do app 47–54 MiB. Pelo RSS somado do texto atual nenhuma casca WebKitGTK passaria, porque o RSS repete as bibliotecas compartilhadas.
- **Folga real é pequena:** a casca vazia já usa 145–213 MiB de PSS. Sobram cerca de 40–100 MiB para o núcleo de verdade (tokio, SQLite, agentes) e para as telas, antes do canvas (meta própria de 450 MB). Medir de novo ao fim do M1 e do M2 com o mesmo script.

## Riscos e pendências
- **Windows sem medição de memória:** o NSIS foi gerado e medido no CI, mas a memória ociosa com WebView2 fica **pendente para o M8**, quando houver máquina Windows (decisão do Jean). Os artefatos ficam 7 dias no run do CI para quem tiver Windows testar antes.
- **Ambiente barulhento:** pressão de memória e outro app WebKitGTK aberto. Os números do Linux precisam ser repetidos na máquina de referência (Ubuntu 24.04, GNOME Wayland) com o script, sem outras cargas.
- **AppImage embute o WebKitGTK de quem gerou:** gerar sempre no runner mais antigo suportado (o workflow usa `ubuntu-22.04`); a versão do WebKitGTK embutida não recebe correções de segurança da distribuição. Avaliar no M8 se o AppImage vale o custo ou se fica só deb/rpm (+ Flatpak no futuro).
- **Build do AppImage baixa binários do GitHub** (`linuxdeploy`, `AppRun`, plugin GStreamer) sem versão fixada por nós: risco para o build verificável (RNF-OSS-03). Fixar versões/hashes antes da primeira release.
- **Assinatura e atualizador** (ADR-14, RNF-SEG-06) não fazem parte deste spike.
