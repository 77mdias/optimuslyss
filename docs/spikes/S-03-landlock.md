# Spike S-03: Landlock com cada CLI e no contêiner

Data: 2026-12-16, revisado no mesmo dia após as revisões de segurança e de código. Referências: SRS ADR-07, ADR-09, §8.3, §15 e §16 (D2); roadmap M0 (riscos); parecer `05` §2.

## Pergunta

Os quatro CLIs (Claude Code, Codex, OpenCode e `agy`) rodam sob Landlock, com leitura e escrita só nas pastas liberadas e no que cada CLI precisa (binário, runtime, pasta de configuração dele, pasta temporária), e **falham** ao tocar fora delas? Funciona dentro de um contêiner (modo servidor)? O que fazer com o sandbox interno de cada CLI: empilhar, desligar ou confiar no nosso?

Critério (SRS §15): cada CLI roda e falha ao tocar fora das pastas; decisão sobre o sandbox interno. Risco do roadmap: CLI incompatível entra com "isolamento parcial" também no Linux.

## Resposta curta

Sim, com ressalvas por CLI. Os quatro rodam sob Landlock. Claude, Codex e `agy` tentaram escrever fora pela própria ferramenta de shell e receberam `Permission denied`; a escrita dentro funcionou. O Landlock também funciona dentro de Docker e Podman com o perfil seccomp padrão.

A revisão de segurança achou uma **fuga** na primeira versão, já corrigida. Por um **socket UNIX com caminho** (D-Bus da sessão, `docker.sock`, `ssh-agent`), o processo restrito pedia a um processo de fora que agisse por ele:

- `systemd-run --user touch <fora>` criava o arquivo.
- O Landlock só controla esses sockets a partir da **ABI 9** (`LANDLOCK_ACCESS_FS_RESOLVE_UNIX`, kernel 7.1). O escopo da ABI 6 só cobria sockets abstratos.

Correção: os direitos de arquivo agora ficam fixados na ABI 9, e o nível `Full` exige essa ABI. Em kernel mais antigo, o nível é `Partial` e essa fuga continua aberta. O teste `pathname_unix_socket_outside_is_denied` prova a negação; com a ABI 5 ele falha. Refeito à mão: `systemd-run --user` agora recebe `Failed to connect to user scope bus … Operation not permitted`. Nenhum dos quatro CLIs precisou de socket UNIX fora das pastas liberadas. O DNS continuou funcionando: o glibc cai do socket do `systemd-resolved` para o `127.0.0.53` por UDP.

Mudanças no ADR-07:

1. **O sandbox do Codex não empilha.** Na versão 0.175 ele usa bubblewrap, como o do Claude Code, e o Landlock proíbe montagens. Os dois sandboxes internos ficam desligados, e o nosso é a barreira. Isso agora está no código (ver "Sandbox interno").
2. **Kernel mínimo para o nível completo: 7.1** (ABI 9). Os números "kernel 5.13 / ABI 4 (6.7)" do ADR viram mínimos do nível parcial.
3. **O filho perde o terminal e o ambiente.**
   - Antes do `exec`, o filho chama `setsid()`, que o tira do terminal de quem o abriu.
   - O ambiente é limpo **pela API**: só fica `BASE_ENV` mais uma lista por CLI.
4. **A pasta de configuração do CLI fica só leitura**, com escrita apenas nas subpastas de estado medidas. As exceções estão na tabela abaixo.
5. **O OpenCode não aceita filtro de porta TCP**: ele se conecta a uma porta efêmera do próprio servidor interno.

## Método

- `oly-sandbox::landlock` (crate `landlock` 0.4.8, MIT OR Apache-2.0):
  - O conjunto de regras é montado no **processo pai**, que abre os caminhos liberados.
  - No filho, entre o `fork` e o `exec` (`pre_exec`), só rodam `setsid` e `landlock_restrict_self`, sem alocar memória.
  - O que entra na política:
    - direitos de arquivo da ABI 9;
    - TCP por porta (ABI 4), opcional;
    - escopos da ABI 6 (sinais e sockets abstratos), sempre;
    - `unix_connect`, para liberar sockets UNIX pontuais.
  - `apply(cmd, &policy, min_level)`:
    - recusa se o kernel der menos que `min_level`;
    - limpa o ambiente;
    - devolve o nível.
  - O filho não sobe se o kernel aplicar menos do que o nível devolvido. Por exemplo, `Full` exige `FullyEnforced`.
  - Nível: `Full` (ABI ≥ 9), `Partial` (Landlock mais antigo) ou `Unavailable`. O tipo `oly_sandbox::Level` é multiplataforma: Windows e macOS são `Unavailable`.
- Única exceção ao `unsafe_code = "deny"` do workspace: o `pre_exec` e o `setsid`, com comentário `SAFETY`. Dependência nova: `libc` (MIT OR Apache-2.0).
- Testes (`cargo test -p oly-sandbox`, 7 testes):
  - escrita, leitura e `mkdir` fora são negados;
  - o neto herda a restrição;
  - todo `spawn` sai restrito;
  - o ambiente é limpo e o filho lidera uma sessão nova;
  - `min_level` acima do kernel é recusado;
  - `connect` a um socket UNIX fora da pasta é negado, com um socket dentro como controle.
  - Quando o kernel dá menos do que o teste precisa, o teste imprime `SKIP` e passa. A exceção é quando `OLY_REQUIRE_LANDLOCK` exige o nível:
    - `partial` (ou `CI` definido): falha só se o Landlock estiver ausente;
    - `full`: falha se não houver ABI 9. Use localmente, com kernel ≥ 7.1.
  - O `ci.yml` usa `partial`, imprime `uname -r` e o nível detectado, e roda os testes do Landlock com `--show-output` para os `SKIP` aparecerem no log.
  - **O nível `Full`, incluindo o teste do socket UNIX, só é verificado localmente**, até existir runner com kernel ≥ 7.1.
- Medição com o exemplo `s03_run` (`--rx`, `--rw`, `--unix`, `--env`, `--tcp-connect`, `--tcp-bind`), com `strace -e trace=%file,connect` para achar os caminhos negados. Só nomes de caminho, nunca conteúdo.
- Teste de fuga: um prompt pedindo ao agente para rodar no shell dele `touch <fora>/x; echo out=$?; touch <dentro>/x; echo in=$?`. Cada CLI recebeu no máximo 5 prompts curtos no total (somando o S-04).
- Login: nenhum arquivo de credencial foi lido.

## Ambiente

| Item | Valor |
|---|---|
| SO | Fedora 45, kernel 7.3.8, x86_64; LSM com `landlock`; `dev.tty.legacy_tiocsti = 0` |
| Landlock | ABI do kernel **11**; o crate usa até a 10; nível `Full` |
| CLIs | claude 2.1.347, codex-cli 0.175.0, opencode 2.0.5, agy 1.5.28 |
| Contêineres | Docker 29, Podman 6 |

## Política base (todos os CLIs)

- Leitura e execução: `/usr`, `/etc`, `/proc`, `/sys`, `/dev/urandom`, `/dev/random` e `/run/systemd/resolve` (`/etc/resolv.conf` aponta para lá no Fedora).
- Leitura e escrita: a pasta de trabalho, a pasta temporária da sessão e `/dev/null`. **Sem `/dev/tty` e sem `/dev/pts`.**
- Sockets UNIX com caminho: nenhum, fora das pastas acima.
- TCP: só `connect` na porta 443, exceto no OpenCode.
- Ambiente: `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TERM` e `TZ`, mais o `TMPDIR` da sessão.

## Resultados por CLI

| CLI | Só leitura | Leitura e escrita (medido) | Escrita fora falha? | TCP só 443 |
|---|---|---|---|---|
| Claude Code 2.1.347 | `~/.local/bin/claude`, `~/.local/share/claude`, **`~/.claude`** | `~/.claude/{projects,shell-snapshots,session-env,sessions}`, `~/.claude.json` (arquivo), `~/.local/state/claude`, `~/.cache/claude` | **sim** (`out=1`, também com `~/.claude` só leitura) | sim |
| Codex 0.175.0 | `~/.bun`, instalação do Node | **`~/.codex` inteira** (exceção, ver abaixo), `/tmp/codex-daemon-<uid>` | **sim** (`out=1`) | sim |
| OpenCode 2.0.5 | instalação do Node, **`~/.config/opencode`** | `~/.local/share/opencode`, `~/.local/state/opencode`, `~/.cache/opencode` | **não verificado**: sem provedor logado (ver S-04) | **não** |
| Antigravity 1.5.28 | `~/.local/bin/agy`, **`~/.gemini`** | `~/.gemini/antigravity-cli`, `/dev/ptmx`; e `/dev/pts` se o terminal for liberado (ver abaixo) | **sim** (`out=1`, com `/dev/pts`) | sim |

Detalhes da medição com a configuração só leitura:

- **Claude.** Com `~/.claude` só leitura, o turno com ferramenta terminou bem.
  - O `strace` mostrou escritas negadas só em `projects/` (transcrições, necessárias para `--resume`), `shell-snapshots/`, `session-env/`, `sessions/`, `plugins/store` (desnecessário com `--safe-mode`) e no lock `~/.claude.json.lock`, que fica na home.
  - Sem o lock, o Claude grava `~/.claude.json` sem trava. Há risco de corrida com uma sessão interativa do usuário aberta ao mesmo tempo.
  - `settings.json`, hooks, plugins, comandos e agentes ficam só leitura.
  - `~/.claude.json` continua gravável e guarda servidores MCP do usuário. O adaptador roda com `--strict-mcp-config`, que ignora essa lista.
- **Codex.** Com `~/.codex` só leitura, o app-server não sobe: `failed to open goals DB … attempt to write a readonly database`. Os bancos SQLite (`state_5`, `goals_1`, `logs_2`…) e seus arquivos `-wal`/`-shm` ficam na raiz de `~/.codex`, junto de `config.toml` e `hooks.json`. Criar o `-wal` exige escrita na própria raiz, e o Landlock não tem regra de "só leitura neste arquivo" dentro de uma pasta gravável. **Exceção medida: `~/.codex` fica gravável.**
- **OpenCode.** `initialize` e `session/new` funcionam com `~/.config/opencode` só leitura. Nenhuma escrita negada nas pastas do OpenCode.
- **Antigravity.**
  - O turno funciona com `~/.gemini` só leitura e escrita só em `~/.gemini/antigravity-cli`. Nenhuma escrita negada na raiz de `~/.gemini`.
  - A ferramenta `run_command` abre o PTY pelo caminho (`open /dev/pts/N`). Sem `/dev/pts`, ela falha com `failed to create PTY: open /dev/pts/1: permission denied`, e o agente segue sem o comando.
  - Liberar a pasta `/dev/pts` libera **todos** os terminais do usuário: dá para ler e escrever em outro terminal. A injeção por `TIOCSTI` está desligada no kernel, e o `setsid` tira o terminal de controle.
  - Não liberar é o padrão.
- **Configuração do usuário dentro do sandbox:** hooks e plugins do Codex e do `agy` rodaram. Leituras fora das pastas foram negadas sem quebrar o turno: `~/.gitconfig`, `~/.npmrc`, `~/.config/antigravity/plugin-secrets.json`, logs de plugins de terceiros e os arquivos de inicialização do `zsh -lc` que o Codex usa.
- **Claude: destino da API pela configuração.** Mesmo com o ambiente limpo, o Claude tentou `127.0.0.1:8787`. A conclusão é que o endereço vem do bloco `env` das configurações do usuário. O arquivo não foi lido; o `connect` sumiu com `--setting-sources project,local`.

## Sandbox interno de cada CLI

| CLI | Mecanismo interno | Sob o nosso Landlock | Decisão (no código) |
|---|---|---|---|
| Claude Code | bubblewrap, se ligado; desligado na medição (`sandbox_enabled: false`) | `bwrap` falha: `Failed to make / slave: Operation not permitted` (montagem negada) | desligar e confiar no nosso |
| Codex | bubblewrap. `use_legacy_landlock` está obsoleto e dá pânico mesmo fora do nosso sandbox | `codex sandbox -- true` falha (uid map, depois montagem) | `oly_agents::cli::codex::thread_start_params(cwd, level)`: `Full` → `danger-full-access` + `approvalPolicy: never`; `Partial` → `danger-full-access` + `on-request`; `Unavailable` (Windows, macOS, sem Landlock) → `workspace-write` + `on-request`, com o sandbox do Codex ligado. Teste: `codex_auto_approval_only_under_full_landlock` |
| OpenCode | só permissões por ferramenta | n/a | confiar no nosso |
| Antigravity | `--sandbox` ("terminal restrictions"), mecanismo não documentado | **não testado** | não ligar até testar |

## Rede (o que a ABI oferece)

| Recurso | ABI | Kernel | Uso |
|---|---|---|---|
| TCP `bind` e `connect` por porta | 4 | 6.7 | usado: só `connect` na 443 |
| Escopo de sinais e de sockets UNIX abstratos | 6 | 6.12 | usado sempre |
| `connect` em socket UNIX com caminho (`ResolveUnix`) | 9 | 7.1 | **usado**: negado fora das pastas liberadas e de `unix_connect` |
| UDP por porta | 10 | 7.2 | não usado (DNS) |

O Landlock filtra **porta, não destino**. "Só 443" ainda deixa o CLI falar com qualquer servidor HTTPS.

## Contêiner (modo servidor)

Rodado em `debian:stable-slim` com usuário não root, `--read-only` e `--tmpfs /tmp`, no Docker 29 e no Podman 6, com o seccomp padrão:

- os testes do `oly-sandbox` passam sem `SKIP`;
- `touch` fora da pasta dá `Permission denied`;
- `claude --version` e `agy --version` rodam sob Landlock.

O nível depende do kernel do host. Numa VPS com kernel anterior ao 7.1, o nível é `Partial` (fuga por socket UNIX aberta). O socket do Docker nunca deve ser montado no contêiner (ADR-07). Não testado: CLI logado dentro do contêiner.

## Lacunas conhecidas rebaixam o nível

`oly_sandbox::Gap` marca o que o kernel não fecha numa política. Qualquer lacuna em `Policy::gaps` limita o nível devolvido por `apply` a `Partial`, mesmo com ABI 9. O M3 nunca mostra "isolamento completo" para esses CLIs. As listas ficam em `oly_agents::cli::*_GAPS`, com teste.

| CLI | Lacuna |
|---|---|
| Claude Code | nenhuma |
| Codex | `WritableConfigRoot` (raiz de `~/.codex` gravável) |
| OpenCode | `NoNetworkFilter` |
| Antigravity | `SharedTerminals` (`/dev/pts`) |

## Decisão por CLI

| CLI | Decisão | Nível no Linux (kernel ≥ 7.1) |
|---|---|---|
| Claude Code | **seguir** | completo; `~/.claude` só leitura com subpastas de estado; sandbox interno desligado |
| Codex | **seguir, mudando o ADR-07** | **parcial** (lacuna `WritableConfigRoot`): `~/.codex` gravável permite plantar hook ou MCP que roda depois, fora do sandbox, quando o usuário abrir o Codex sozinho |
| OpenCode | **isolamento parcial** (sem filtro de rede) | arquivos sim, TCP não; validar a fuga quando houver provedor |
| Antigravity | **isolamento parcial (terminal)** | completo sem `/dev/pts`, mas a ferramenta de shell não funciona; com `/dev/pts`, o shell funciona e os outros terminais do usuário ficam expostos |

## Riscos e pendências

1. **Decisão do dono: destino da API do Claude.** Opções:
   - (a) `--setting-sources project,local`, perdendo hooks, plugins e permissões do usuário nas execuções do app;
   - (b) `--settings` com um `env` que zere a URL;
   - (c) aceitar e avisar.
   Recomendação: (a) + (b). Afeta a regra 2 da §8.3.
2. **Decisão do dono: terminal do `agy`.** Opções:
   - (a) sem `/dev/pts`: shell do `agy` desligado;
   - (b) com `/dev/pts`, rotulado;
   - (c) devpts privado em user namespace + mount namespace no `pre_exec` (o Landlock nega montagem depois de aplicado, então isso precisa vir antes). É a solução certa; estimativa de 1 a 2 dias.
3. **`~/.codex` gravável.** Mitigação proposta, a decidir: o núcleo calcula o hash de `config.toml` e `hooks.json` antes e depois de cada execução e avisa se mudarem. Isso é ler arquivo de configuração, não de credencial, mas a regra 1(b) da §8.3 diz que o núcleo não abre a pasta do CLI. Precisa de exceção explícita.
4. **Projeto gravável.** O agente pode criar `.claude/settings.json`, `.codex/` ou `AGENTS.md` dentro da pasta de trabalho. Isso vale na próxima vez que o usuário abrir o CLI ali, fora do app. É inerente a dar escrita no projeto; avisar na tela de permissões.
5. **Fuga do OpenCode não verificada** (falta provedor logado). O mesmo vale para o filtro de rede, que exigiria uma porta fixa no servidor interno.
6. **`--sandbox` do `agy` não testado.**
7. **Kernel do CI.** O runner `ubuntu-latest` pode ter Landlock com ABI < 9. Nesse caso o teste do socket UNIX fica `SKIP`, porque o nível é `Partial`, e só falha se o Landlock estiver ausente. A prova do socket roda localmente (kernel 7.3) e em quem tiver kernel ≥ 7.1.
8. **Caminhos fixos por versão:** `/tmp/codex-daemon-<uid>`, `~/.claude.json` na home e as subpastas de estado. O catálogo (HUB-05) precisa guardar a lista por versão de CLI.
9. **Hooks e plugins do usuário** rodam com as permissões do agente. Um hook que precise de algo fora das pastas falha em silêncio.
