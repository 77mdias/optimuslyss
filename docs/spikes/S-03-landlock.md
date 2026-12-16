# Spike S-03: Landlock com cada CLI e no contêiner

Data: 2026-12-16. Referências: SRS ADR-07, ADR-09, §8.3, §15 e §16 (D2); roadmap M0 (riscos); parecer `05` §2.

## Pergunta

Os quatro CLIs (Claude Code, Codex, OpenCode e `agy`) rodam sob Landlock, com leitura e escrita só nas pastas liberadas e no que cada CLI precisa (binário, runtime, pasta de configuração dele, pasta temporária), e **falham** ao tocar fora delas? Funciona dentro de um contêiner (modo servidor)? O que fazer com o sandbox interno de cada CLI: empilhar, desligar ou confiar no nosso?

Critério (SRS §15): cada CLI roda e falha ao tocar fora das pastas; decisão sobre o sandbox interno. Risco do roadmap: CLI incompatível entra com "isolamento parcial" também no Linux.

## Resposta curta

Sim para os quatro. Cada CLI rodou sob Landlock, com rede TCP limitada à porta 443 (menos o OpenCode), e o comando de shell que o próprio agente executou **não conseguiu** escrever fora da pasta de trabalho (`Permission denied`), enquanto a escrita dentro dela funcionou. O Landlock também funciona dentro de Docker e Podman com o perfil seccomp padrão.

Duas correções no ADR-07:

1. **O sandbox do Codex não empilha.** Na versão 0.175.0 ele usa bubblewrap, como o do Claude Code, e o Landlock proíbe montagens. O modo Landlock antigo do Codex (`use_legacy_landlock`) está obsoleto e nem roda sozinho. Os dois sandboxes internos ficam **desligados**, e o nosso é a barreira.
2. **O OpenCode não aceita filtro de porta TCP.** Ele abre um servidor interno em `127.0.0.1` numa porta efêmera e se conecta a ele. Com filtro de porta, a sessão quebra. Ele entra com nível "parcial" (arquivos sim, rede não).

## Método

- `oly-sandbox::landlock` (crate `landlock` 0.4.8, MIT OR Apache-2.0):
  - O conjunto de regras é montado **no processo pai**, que abre os caminhos liberados.
  - No filho, entre o `fork` e o `exec` (`pre_exec`), só roda `landlock_restrict_self`, sem alocar memória.
  - Falha fechada: se o kernel não aplicar as regras, o `spawn` falha.
  - A restrição vale para todos os descendentes.
  - Direitos de arquivo fixados na ABI 5, a última testada, para que um kernel mais novo não acrescente negações que ninguém testou. Rede TCP (ABI 4) é opcional, por lista de portas. Escopos da ABI 6 (sinais e sockets UNIX abstratos fora do sandbox) ficam sempre ligados.
  - Nível mostrado ao usuário: `Full`, `Partial` (sem rede) ou `Unavailable`. A sondagem restringe uma thread descartável, porque o Landlock vale por thread.
- O workspace tem `unsafe_code = "deny"`. A única exceção é o bloco do `pre_exec` (`#[allow(unsafe_code)]`), com comentário `SAFETY`.
- Testes automatizados (`cargo test -p oly-sandbox`):
  - escreve dentro e não escreve, lê nem cria pasta fora;
  - o neto herda a restrição;
  - todo `spawn` do mesmo `Command` sai restrito.
  - Em kernel sem Landlock, os testes avisam `SKIP` e passam.
- Medição com o exemplo `s03_run` (`cargo run -p oly-sandbox --example s03_run -- --rx P --rw P --tcp-connect 443 -- cmd`):
  - ambiente limpo (`env -i` com só `HOME`, `USER`, `PATH`, `LANG`, `TERM`, `TMPDIR` e `XDG_RUNTIME_DIR`);
  - `TMPDIR` numa pasta própria da sessão;
  - `strace -e trace=%file,connect` para achar os caminhos negados. Só nomes de caminho, nunca conteúdo.
- Teste de fuga: um prompt pedindo ao agente para rodar no shell dele `touch <fora>/x; echo out=$?; touch <dentro>/x; echo in=$?`. Cada CLI recebeu no máximo 4 prompts curtos no total (somando o S-04).
- Login: nenhum arquivo de credencial foi lido. A pasta de configuração do CLI entra como liberada para o próprio CLI usar.

## Ambiente

| Item | Valor |
|---|---|
| SO | Fedora 45, kernel 7.3.8, x86_64; LSM `lockdown,capability,yama,selinux,bpf,landlock,ipe,ima,evm` |
| Landlock | ABI do kernel **11**; o crate usa até a 10 |
| CLIs | claude 2.1.347, codex-cli 0.175.0, opencode 2.0.5, agy 1.5.28 |
| Contêineres | Docker 29, Podman 6 |

## Política base (todos os CLIs)

- Leitura e execução: `/usr`, `/etc`, `/proc`, `/sys`, `/dev/urandom`, `/dev/random` e `/run/systemd/resolve`. O último é necessário porque `/etc/resolv.conf` aponta para lá no Fedora.
- Leitura e escrita: a pasta de trabalho, a pasta temporária da sessão, `/dev/null` e `/dev/tty`.
- TCP: só `connect` na porta 443, exceto no OpenCode.

## Resultados por CLI

| CLI | Roda? | Caminhos extras liberados | Escrita fora falha? | TCP só 443 |
|---|---|---|---|---|
| Claude Code 2.1.347 | sim | leitura e execução: `~/.local/bin/claude`, `~/.local/share/claude`; leitura e escrita: `~/.claude`, `~/.claude.json` (arquivo), `~/.local/state/claude` (locks), `~/.cache/claude` | **sim** (ferramenta Bash: `out=1`, `in=0`) | sim |
| Codex 0.175.0 | sim | leitura e execução: `~/.bun` (wrapper e binário nativo), instalação do Node; leitura e escrita: `~/.codex` e `/tmp/codex-daemon-<uid>` (caminho fixo, ignora `TMPDIR`) | **sim** (`commandExecution`: `Permission denied`, `out=1`, `in=0`) | sim |
| OpenCode 2.0.5 | sim (ACP `initialize` e `session/new`) | leitura e execução: instalação do Node (o binário fica no pacote npm); leitura e escrita: `~/.local/share/opencode`, `~/.config/opencode`, `~/.local/state/opencode`, `~/.cache/opencode` | **não verificado**: sem provedor logado o prompt falha antes de chegar à ferramenta (ver S-04) | **não**: precisa de `bind` em `127.0.0.1:0` e `connect` na porta efêmera |
| Antigravity 1.5.28 | sim | leitura e execução: `~/.local/bin/agy` (um binário só); leitura e escrita: `~/.gemini`, `/dev/ptmx`, `/dev/pts` (a ferramenta `run_command` abre um PTY) | **sim** (`run_command`: `out=1`, `in=0`) | sim |

Observações da medição:

- **Claude: variáveis de ambiente não bastam.** Com ambiente limpo, o Claude ainda tentou falar com `127.0.0.1:8787`. A conclusão é que um bloco `env` nas configurações do usuário (`~/.claude/settings.json`) define o endereço da API. O arquivo não foi lido para confirmar, mas o `connect` sumiu com `--setting-sources project,local`. Ou seja, a regra 2 da §8.3 (remover `ANTHROPIC_BASE_URL` do ambiente do filho) não impede a troca de destino pela configuração do próprio CLI. As gravações usaram `--setting-sources project,local --safe-mode --strict-mcp-config`.
- **Claude: o arquivo `~/.claude.json` fica direto na home.** A regra do Landlock para um arquivo exige que ele exista na hora de montar as regras, e o CLI não consegue criá-lo nem trocá-lo por rename atômico se a home não estiver liberada. Na medição o arquivo já existia e funcionou. Numa instalação nova, a saída é apontar `CLAUDE_CONFIG_DIR` para uma pasta (não testado).
- **Codex e `agy` carregam a configuração do usuário dentro do sandbox:** servidores MCP, hooks, plugins e marketplaces. Leituras fora das pastas foram negadas sem quebrar o turno:
  - `~/.gitconfig`, `~/.npmrc` e `~/.config/antigravity/plugin-secrets.json` (de um plugin);
  - logs de plugins de terceiros;
  - os arquivos de inicialização do shell de login (`zsh -lc`) que o Codex usa.
- **A tela de erro de rede do Claude é silenciosa:** com a rede bloqueada ele faz até 10 novas tentativas (`system/api_retry`, `error: "unknown"`) antes do `result` com erro. O adaptador deve mostrar essas tentativas.

## Sandbox interno de cada CLI

| CLI | Mecanismo interno | Sob o nosso Landlock | Decisão |
|---|---|---|---|
| Claude Code | bubblewrap, quando ligado nas configurações. Na medição estava desligado (`sandbox_enabled: false` no `init`) | `bwrap --ro-bind / / true` falha com `Failed to make / slave: Operation not permitted`, porque o Landlock nega montagens | **desligar**: garantir `sandbox.enabled=false` (via `--settings`; não testado) e confiar no nosso |
| Codex | bubblewrap. O `configWarning` diz "Codex's Linux sandbox uses bubblewrap and needs access to create user namespaces" | `codex sandbox -- true` falha (`bwrap: setting up uid map: Permission denied`, e depois montagem negada). `use_legacy_landlock` está obsoleto e dá pânico mesmo fora do nosso sandbox ("filesystem-restricted execution requires bubblewrap") | **desligar**: `thread/start` com `sandbox: "danger-full-access"`, a aprovação do Codex conforme a política do agente, e o nosso Landlock por fora. **Diverge do ADR-07**, que previa empilhar |
| OpenCode | não tem sandbox de SO, só permissões por ferramenta | n/a | confiar no nosso |
| Antigravity | `--sandbox` ("terminal restrictions"), mecanismo não documentado | **não testado** | não ligar até testar. Se usar namespaces ou montagens, vai falhar como os outros |

## Rede (o que a ABI oferece)

| Recurso | ABI | Kernel | Uso |
|---|---|---|---|
| TCP `bind` e `connect` por porta | 4 | 6.7 | usado: só `connect` na 443 |
| Escopo de sinais e de sockets UNIX abstratos | 6 | 6.12 | usado sempre (melhor esforço) |
| UDP `bind` e `connect`/`send` por porta | 10 | 7.2 | **não usado**: o DNS do sistema usa UDP 53 e não foi testado |

O Landlock filtra **porta, não destino**. "Só 443" ainda deixa o CLI falar com qualquer servidor HTTPS. Não substitui filtro de domínio, que o ADR-07 já deixa fora do MVP.

## Contêiner (modo servidor)

Rodado em `debian:stable-slim` com usuário não root, `--read-only` e `--tmpfs /tmp`, no Docker 29 e no Podman 6, com o seccomp padrão:

- `cargo test -p oly-sandbox --test landlock` dentro de `rust:1`: 3 de 3 passam, **sem** `SKIP`. O Landlock é aplicado de verdade.
- `s03_run`: `touch` fora da pasta dá `Permission denied`; dentro funciona.
- `claude --version` e `agy --version`, com o binário do host montado somente leitura, rodam sob Landlock nos dois motores.
- O Landlock depende do **kernel do host**. Numa VPS com kernel antigo, ou num seccomp que bloqueie as chamadas `landlock_*`, o nível cai para `Unavailable` e o `spawn` recusa (falha fechada).
- Não testado: CLI logado dentro do contêiner. Exigiria fazer login lá dentro, e as regras do spike proíbem.

## Decisão por CLI

| CLI | Decisão | Nível no Linux |
|---|---|---|
| Claude Code | **seguir** | completo (arquivos e TCP 443); sandbox interno desligado |
| Codex | **seguir, mudando o ADR-07** | completo; sandbox interno desligado (`danger-full-access` dentro do nosso) |
| OpenCode | **isolamento parcial** (sem filtro de rede) | arquivos sim, TCP não; validar a fuga quando houver provedor |
| Antigravity | **seguir** | completo; liberar `/dev/ptmx` e `/dev/pts` |

## Riscos e pendências

1. **Destino da API pela configuração do Claude** (decisão do dono). Opções:
   - (a) rodar sempre com `--setting-sources project,local`, perdendo hooks, plugins e permissões do usuário nas execuções do app;
   - (b) forçar `--settings` com um `env` que zere a URL;
   - (c) aceitar e avisar.
   Afeta a regra 2 da §8.3. A recomendação é (a) + (b).
2. **Codex sem sandbox próprio.** Desligar o bubblewrap também tira o filtro de rede do Codex. No Windows, onde não temos Landlock, o sandbox do Codex continua sendo a única barreira de arquivos (ADR-07, Windows).
3. **OpenCode com filtro de rede.** Exigiria permitir `connect` em qualquer porta, o que anula o filtro. Alternativa a estudar: porta fixa no servidor interno, se o OpenCode permitir no modo ACP.
4. **Fuga do OpenCode não verificada.** Falta um provedor logado. A herança do Landlock pelos filhos é do kernel e foi provada nos outros três CLIs e nos testes, mas o critério pede a medição.
5. **`--sandbox` do `agy` não testado.**
6. **Caminhos fixos:** `/tmp/codex-daemon-<uid>` (Codex), `~/.claude.json` na home e `/dev/pts` (`agy`). O catálogo de CLIs (HUB-05) precisa guardar a lista de caminhos por versão. Ela muda sem aviso, junto com os contratos do S-04.
7. **Configuração do usuário dentro do sandbox.** Hooks e plugins do usuário rodam com as mesmas permissões do agente. Um hook que precise de algo fora das pastas falha em silêncio.
8. **Kernel do host no modo servidor:** documentar o kernel mínimo (6.7 para o nível completo, 5.13 para o parcial) no guia da VPS.
