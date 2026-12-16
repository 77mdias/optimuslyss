# Modelo de ameaças do M1 (primeiro agente: API e modelos locais)

- **Escopo:** o que o M1 entrega (`docs/04-ROADMAP-MVP.md`, M1): `oly-secrets`, `oly-catalog`, `oly-store`, `oly-providers` (Anthropic, OpenAI-compatível, Gemini, Ollama, LM Studio), runtime nativo com streaming, casca Tauri com o catálogo de comandos, telas de provedores, conversa e custo. Histórias: HUB-01, HUB-02, HUB-05, CUS-01, CUS-02.
- **Base:** PRD §7.1 e §7.4, SRS ADR-03, ADR-04, ADR-08, §5, §7, §8.1, §8.3, §8.4, §11 e §16 D1, parecer `05` §2, e o código em `main` (46e0ca5).
- **Fora:** modo servidor (M7), CLIs de assinatura, ferramentas e permissões de agente (M2), Telegram, OAuth. A seção "Fica para depois" lista o que deixamos de fora e por quê.
- **Severidade:** Crítica e Alta bloqueiam a saída do M1. Probabilidade e impacto consideram um app desktop de um usuário.

## 1. Fluxo de dados e fronteiras de confiança

```mermaid
flowchart LR
  subgraph SO["Sessão do usuário no SO (fronteira A: outros processos do mesmo usuário)"]
    subgraph WV["Webview (NÃO confiável, fronteira B)"]
      UI["React: telas de provedor, conversa, custo<br/>renderiza Markdown do modelo"]
    end
    subgraph CORE["Processo do núcleo (confiável)"]
      HOST["Hospedeiro Tauri<br/>capabilities por comando"]
      SEC["oly-secrets<br/>envelope + redator"]
      PROV["oly-providers<br/>cliente HTTP"]
      CAT["oly-catalog<br/>verifica minisign"]
      STORE["oly-store<br/>escritor único"]
    end
    VAULT[("Cofre do SO<br/>Secret Service / Credential Manager<br/>chave mestra")]
    DB[("SQLite + WAL + backups<br/>segredos cifrados")]
    LOCAL["Ollama :11434 / LM Studio :1234<br/>(loopback, sem autenticação)"]
  end
  NET["Internet / LAN (fronteira C)<br/>Anthropic, OpenAI, Gemini, OpenRouter,<br/>endpoint OpenAI-compatível com URL do usuário"]
  GH["Releases do GitHub<br/>catalog.json + .minisig"]

  UI -- "IPC (comandos + Channel de streaming)" --> HOST
  HOST --> SEC & PROV & CAT & STORE
  SEC <-- "keyring" --> VAULT
  STORE <--> DB
  PROV -- "HTTPS + chave no header" --> NET
  PROV -- "HTTP loopback" --> LOCAL
  CAT -- "HTTPS, 1x/dia, desligável" --> GH
```

Fronteiras: **A** separa o núcleo dos outros processos do mesmo usuário (um malware nessa conta lê o cofre e a memória, e isso fica fora do que conseguimos impedir; ver S-02). **B** separa o núcleo da webview, que recebe conteúdo do modelo e por isso é tratada como não confiável (RNF-SEG-02, SRS T2). **C** separa o app da rede: provedores, URL base escolhida pelo usuário e GitHub.

Ativos: API keys; chave mestra; conversas (dado pessoal, LGPD); registros de uso e custo; integridade do catálogo (preços e termos); IP do usuário.

## 2. Ameaças

Formato: **ID · título** · STRIDE · probabilidade / impacto · **severidade** · dono. Em cada uma: ameaça, mitigação (o que o código deve fazer) e teste que prova.

### 2.1 Chave mestra e cofre do SO

**S-01 · Cofre indisponível ou trancado tratado como "chave perdida"** · D/T · Média / Alto · **Alta** · kepler-backend
- Ameaça: em sessão sem Secret Service (Xvfb, SSH, WSL, KDE sem a ponte do Secret Service, coleção trancada, D-Bus lento), o app conclui que não há chave, gera outra e grava por cima. Resultado: todos os segredos viram texto cifrado inútil, sem volta. Outro caso: o crate `keyring` sem a *feature* de plataforma cai num armazenamento simulado em memória (`mock`) e a chave some ao fechar o app. Isso vale para o 3.x, em que nenhuma feature vem ligada por padrão; no 4.x a API foi para o `keyring-core`, com um crate por cofre.
- Mitigação:
  1. Fixar os cofres explicitamente: `keyring` 3.x com `sync-secret-service` + `crypto-rust` (Linux) e `windows-native`, ou `keyring-core` com `dbus-secret-service-keyring-store` / `windows-native-keyring-store`. Proibir o cofre `mock` fora de `cfg(test)`. Não usar `linux-native` (keyutils) como armazenamento persistente: ele não sobrevive ao reboot.
  2. Em `oly_secrets::MasterKey::load()`, separar `NoEntry` (não existe) de `NoStorageAccess`/`PlatformFailure`/trancado (indisponível agora). Indisponível nunca cria chave: o app abre com os segredos trancados (`secrets_locked`), mostra o motivo e tenta de novo.
  3. Só gera chave nova se for `NoEntry` **e** a tabela `secrets` estiver vazia. Com `NoEntry` e segredos gravados, segue a S-04.
  4. Sem Secret Service, usar o modo senha da ADR-08 (decisão D-1): uma chave mestra aleatória de 256 bits é cifrada com uma KEK derivada por Argon2id (crate `argon2`, `m=64 MiB, t=3, p=1`, sal de 16 bytes) e gravada em `instance_meta`. Um verificador (valor fixo cifrado) distingue senha errada de chave perdida. Trocar a senha recifra só a chave mestra. Nunca gravar a chave em arquivo no modo desktop.
- Teste: unidade com cofre falso que devolve cada variante de erro; trancado e indisponível não geram chave e a tabela continua intacta. Teste de CI que falha se `cargo tree -p oly-desktop -e features` mostrar o `keyring` sem o cofre de plataforma. Teste de integração no Linux com `gnome-keyring-daemon` instalado no job do CI gravando a chave, encerrando o processo e lendo de novo.

**S-02 · Outro processo do mesmo usuário lê a chave mestra** · I · Baixa / Crítico · **Média (risco aceito)** · kepler-backend + halley-dispositivos
- Ameaça: o Secret Service (gnome-keyring, KWallet) libera qualquer item da coleção desbloqueada para qualquer processo da sessão. O Credential Manager faz o mesmo para qualquer processo do usuário. Um malware nessa conta também lê a memória do núcleo.
- Mitigação: não prometer o que o SO não dá. Documentar na política e no `SECURITY.md` que o modelo de ameaças não cobre malware na conta do usuário. Endurecer o que é barato:
  - entrada com atributos próprios (`service = io.github.optimuslyss.desktop`, `account = master-key:v<N>:<instance_id>`), sem o valor no rótulo;
  - no Linux, `prctl(PR_SET_DUMPABLE, 0)` no início do processo do núcleo, que impede `ptrace` por processos do mesmo usuário (com `ptrace_scope=0`) e o *core dump* com chaves na memória.
- Teste: no Linux, um teste que lê `/proc/self/status` e confere que o processo não é *dumpable*.

**S-03 · Rotação da chave mestra interrompida** · T/D · Baixa / Alto · **Média** · kepler-backend
- Ameaça: uma queda no meio da rotação deixa linhas cifradas com uma chave que já não está no cofre.
- Mitigação: o M1 grava `key_version` em cada linha e guarda cada versão numa entrada própria do cofre (`master-key:v<N>`). A rotação segue esta ordem: (1) gerar e gravar `v<N+1>` no cofre; (2) recifrar todas as linhas numa única transação; (3) dar commit; (4) manter `v<N>` enquanto algum backup (ADR-04, últimos 3) usar essa versão; (5) só então apagar. Ao abrir, o app carrega todas as versões presentes. O comando de rotação pode ficar para depois do M1, mas o formato e a ordem acima entram já.
- Teste: injetar uma falha depois de cada passo; reabrir e decifrar todos os segredos.

**S-04 · Perda da chave mestra (SO reinstalado, chaveiro apagado, outro perfil, backup restaurado em outra máquina)** · D · Média / Médio · **Média** · kepler-backend + nova-frontend
- O que o usuário perde: **só os segredos** (API keys). Conversas, uso, custo e catálogo não são cifrados e continuam legíveis. As API keys podem ser reemitidas no provedor.
- Mitigação: com `NoEntry` e linhas em `secrets` (ou decifração falhando em todas as linhas), o app entra no estado `key_lost`. A tela lista os provedores afetados e oferece "Cadastrar as chaves de novo". Só depois da confirmação do usuário o app apaga as linhas que não decifram e gera uma chave nova. Nenhum caminho apaga sem confirmar. Sem chave de recuperação no M1 (decisão D-5).
- Teste: banco com segredos e cofre vazio leva a `key_lost`, sem apagar nada; depois da confirmação, os provedores ficam com estado `error` e pedem a chave de novo.

### 2.2 Envelope

**S-05 · Envelope fraco: nonce repetido, segredo trocado de registro, chave usada para mais de um fim** · T/I · Baixa / Alto · **Média** · kepler-backend
- Mitigação:
  - Algoritmo: `chacha20poly1305::XChaCha20Poly1305`, com nonce de 192 bits aleatório do `OsRng` a **cada** cifragem, inclusive ao atualizar um segredo. Nunca contador nem nonce derivado.
  - Separação de uso: a chave de cifra dos segredos vem de `hkdf::Hkdf::<Sha256>` sobre a chave mestra com `info = "oly/secrets/v1"`. Usos futuros (HMAC de webhook, por exemplo) derivam outra chave.
  - AAD com campos prefixados pelo tamanho: `"oly-sec-v1" ‖ instance_id ‖ secret_id ‖ kind ‖ key_version ‖ bound_origin`. O `bound_origin` é a origem (`scheme://host:port`) para onde a chave pode ir: a fixa do vendor (`https://api.anthropic.com` etc.) ou a da URL base do `openai_compat`. Assim, copiar o texto cifrado para outra linha, outro tipo, outra instância ou outra URL base faz a decifração falhar (liga-se à S-12).
- Teste: tabela de casos em que mudar cada campo da AAD faz `decrypt` falhar; 10 mil cifragens do mesmo valor sem nonce repetido; vetor de teste fixo do formato v1.

**S-06 · Segredo em claro sobrando na memória ou saindo por `Debug`/`Serialize`** · I · Média / Médio · **Média** · kepler-backend
- Mitigação:
  - chave mestra e valores decifrados em `secrecy::SecretBox`/`SecretString`, buffers em `zeroize::Zeroizing`;
  - nenhum tipo de segredo implementa `Debug` com o valor, `Display` nem `Serialize`;
  - decifrar na hora de cada pedido em vez de manter um cache em claro;
  - no header, `HeaderValue::set_sensitive(true)`, que tira o valor do `Debug` e da indexação HPACK.
- Limite aceito: cópias internas do `hyper`/`rustls` e a string na memória do JS (que vem do campo de texto) não são zeradas. A interface limpa o campo depois de enviar, e nenhum comando devolve a chave (S-17).
- Teste: teste de compilação (`static_assertions::assert_not_impl_any!`) que falha se o tipo de segredo implementar `Debug`, `Display` ou `Serialize`.

**S-07 · Segredo em backup e export** · I · Média / Alto · **Alta** · gaia-dados + kepler-backend
- Backup antes de migrar (`VACUUM INTO`): leva a tabela `secrets` **cifrada**, o que é aceitável porque a chave fica fora do banco. As permissões seguem a S-24, e a chave das versões usadas pelos backups fica no cofre (S-03).
- Export (`instance.export`): não inclui a tabela `secrets`, troca `providers.secret_id` por `null` e passa **todo** o texto exportado pelo redator com os padrões conhecidos (S-09). O motivo: o usuário pode ter colado uma chave na conversa, e ela está em `messages`.
- Teste: o export de um banco com canário (S-08) não contém o canário em nenhuma forma e não tem a tabela `secrets`.

### 2.3 Redator

**S-08 · Segredo vazando por log, erro, evento ou registro gravado** · I · Alta / Alto · **Alta** · kepler-backend
- Onde aplicar o `oly_secrets::Redactor`. É um único autômato `aho_corasick::AhoCorasick`, recriado quando um segredo é carregado ou removido, mais os padrões da S-09.
  1. **Logs:** um `tracing_subscriber::fmt::MakeWriter` que redige a linha já formatada (campos e mensagem) antes de gravar. Filtro fixo em produção: `hyper=warn,reqwest=warn,rustls=warn`. Nunca registrar corpo de pedido ou resposta, porque prompts são dado pessoal.
  2. **Pânico/crash:** `std::panic::set_hook` que redige a mensagem. No M1 não há envio de crash report.
  3. **Erros para a interface:** todo `ApiError` sai por uma única função de fronteira (ex.: `oly_api::error::to_wire`) que redige `params`. Nenhum outro caminho constrói o erro serializado.
  4. **Streaming:** os deltas de `task.stream` (Channel) passam por um `StreamRedactor` com estado, que segura os últimos `max_len − 1` bytes entre os pedaços, para pegar uma chave partida entre dois deltas. Isso não fere a meta de 100 ms, porque só segura o final de cada lote de 16–33 ms. A SRS T2 exige que nenhum segredo chegue à webview.
  5. **Gravação:** `providers.status_detail`, mensagens de erro em `messages`/`task_steps` e `catalog.status`.
  6. **Export:** S-07.
- Formas cobertas de cada segredo registrado: bruta, base64, base64url, URL-encoded e JSON-escapada (ADR-08). Segredos com menos de 8 caracteres são recusados na entrada.
- Teste (**teste do canário**, critério de saída do M1): registrar `sk-ant-api03-` + canário e rodar contra um servidor falso (`wiremock` ou `axum` no teste) que (a) devolve 401 ecoando a chave no corpo, (b) redireciona com a chave no `Location`, (c) manda SSE com a chave partida em 3 deltas, (d) provoca pânico com a chave na mensagem. Coletar a saída do `tracing`, os erros IPC, os eventos do Channel, o banco (`status_detail`, `messages`) e o zip do export, e verificar que o canário não aparece em nenhuma das formas.

**S-09 · Formas de chave por provedor, chave ecoada pelo provedor, chave na URL** · I · Alta / Alto · **Alta** · kepler-backend
- Padrões (além dos segredos registrados), com nomes próprios para o teste:
  - Anthropic: `sk-ant-[a-z0-9]+-[A-Za-z0-9_-]{20,}`
  - OpenAI: `sk-(proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}`
  - OpenRouter: `sk-or-v1-[0-9a-f]{64}`
  - Google: `AIza[0-9A-Za-z_-]{35}`
  - genéricos: `(?i)bearer\s+[^\s"']+`, `(?i)(x-api-key|x-goog-api-key|authorization)\s*[:=]\s*[^\s"']+`, `(?i)[?&](key|api_key|apikey|token)=[^&\s"']+`
- **Chave ecoada:** do corpo de erro do provedor, usar só `error.type`/`error.code`/`error.message`, truncado em 512 caracteres e redigido. Nunca devolver o corpo bruto. Mesmo a chave mascarada que a OpenAI ecoa passa pelo redator.
- **Chave na URL:** a Gemini aceita `?key=`. O cliente usa **só** o header `x-goog-api-key`. `reqwest::Error` inclui a URL no `Display`: sempre chamar `err.without_url()` antes de logar ou converter.
- **Chave na URL base:** `provider.add_api_key` recusa `base_url` com *userinfo* (`user:pass@`), *query* ou fragmento, porque `providers.base_url` fica em claro.
- Teste: tabela de exemplos sintéticos por padrão (sem chaves reais); `base_url` com `user:pass@`, `?api_key=` ou `#x` resulta em `invalid_argument`.

### 2.4 Provedores (cliente HTTP)

**S-10 · Redirecionamento leva a chave para outro host** · I · Média / Alto · **Alta** · kepler-backend
- Ameaça: o `reqwest` segue até 10 redirecionamentos por padrão e, ao trocar de host, só remove `Authorization`, `Cookie`, `Proxy-Authorization` e `WWW-Authenticate`. Os headers `x-api-key` (Anthropic) e `x-goog-api-key` (Gemini) **seguem** para o novo host. Um endpoint `openai_compat` malicioso ou comprometido também pode rebaixar de `https` para `http`.
- Mitigação: `reqwest::redirect::Policy::none()` em todos os clientes de provedor. Um 3xx vira o erro `provider_redirect`, mostrando o host do `Location` (redigido).
- Teste: servidor falso devolve 302 para outro host que registra os headers recebidos; o segundo host não recebe nenhum pedido.

**S-11 · URL base controlada: SSRF na rede local, *rebinding* e `http` sem TLS** · S/I · Média / Médio · **Média** · kepler-backend
- Contexto: no desktop, o próprio usuário já alcança a sua LAN, e usar um vLLM ou LiteLLM na LAN é legítimo. O risco real é a URL vir de quem não é o usuário (webview comprometida, S-12) ou a chave trafegar em claro.
- Mitigação, em `oly_providers::BaseUrl::parse`:
  - só `https` e `http`;
  - `http` só para loopback e faixas privadas (RFC 1918, `fc00::/7`), com aviso na tela (decisão D-3);
  - host público exige `https`;
  - sempre recusar link-local `169.254.0.0/16` e `fe80::/10` (metadados de nuvem);
  - *rebinding*: um `reqwest::dns::Resolve` próprio por provedor recusa endereços de classe diferente da gravada (público ou privado/loopback), para que um host público não passe a resolver para `127.0.0.1` ou para a LAN;
  - nenhum cliente de provedor `http` passa pelo proxy do sistema (`.no_proxy()`).
- Teste: tabela de URLs aceitas e recusadas (`http://8.8.8.8`, `http://169.254.169.254`, `ftp://`, `https://[fe80::1]`); resolvedor falso que devolve `127.0.0.1` para um host público, com a conexão recusada.

**S-12 · Webview comprometida troca a URL base e exfiltra a chave** · T/I/E · Média / Alto · **Alta** · kepler-backend + halley-dispositivos
- Ameaça: um XSS vindo do Markdown do modelo (S-15) ou uma dependência npm maliciosa chama um comando que mude a `base_url` de um provedor com chave salva. Na próxima mensagem, a chave vai para o atacante. O catálogo da SRS 7.2 ainda não tem `provider.update`; a regra vale para qualquer comando que venha a mudar a URL.
- Mitigação: a `bound_origin` na AAD (S-05) faz a chave **só** decifrar para a origem com que foi salva. Trocar a URL base de um provedor com chave exige colar a chave de novo (decisão D-2). Se o Jean recusar a D-2, a alternativa mínima é a troca ser comando ★ (confirmação nativa aberta pelo núcleo, mostrando a origem antiga e a nova).
- Teste: mudar `base_url` no banco sem recifrar faz o pedido falhar com `secret_unavailable`, e nenhum pedido sai.

**S-13 · TLS e proxy** · S/I · Baixa / Alto · **Média** · kepler-backend
- Mitigação:
  - `reqwest` com `rustls` e raízes do SO (verificador de plataforma), para respeitar a AC corporativa que o usuário instalou;
  - TLS ≥ 1.2;
  - proibir `danger_accept_invalid_certs` e `danger_accept_invalid_hostnames` (lint `clippy::disallowed_methods` no `clippy.toml`);
  - proxy: aceitar o do sistema/ambiente só para `https` (o proxy vê o `CONNECT`, não a chave); Ollama, LM Studio e qualquer `http` com `.no_proxy()`.
- *Certificate pinning*: **não recomendado**. Os provedores trocam certificados, e o pinning quebra proxies corporativos sem ganho proporcional.
- Teste: servidor com certificado autoassinado é recusado; o `clippy.toml` com `disallowed-methods` passa no CI.

**S-14 · Resposta gigante ou streaming sem fim** · D · Média / Médio · **Média** · kepler-backend
- Mitigação:
  - tempos: conexão em 10 s; primeiro byte em 300 s (modelos de raciocínio); ociosidade entre pedaços de SSE em 120 s;
  - limites: corpo sem streaming até 8 MiB (`/models`) e erros até 64 KiB; linha ou evento SSE até 1 MiB; texto total do turno até 16 MiB, cortado com `output_truncated`;
  - `max_tokens` sempre enviado; lista de modelos limitada a 5.000 itens;
  - o botão "parar" derruba o *future* e fecha a conexão;
  - o Channel agrupa deltas (ADR-03), e a interface não re-renderiza a cada byte.
- Teste: servidor falso com SSE infinito (corta no limite, e o app continua respondendo); corpo de 100 MiB em `/models` resulta em erro sem estouro de memória; servidor que para de mandar dados leva a timeout.

**S-15 · Conteúdo do modelo injetado na interface** · T/I/E · Alta / Alto · **Alta** · nova-frontend + halley-dispositivos
- Ameaça: a resposta do modelo é dado não confiável (RNF-SEG-04). Ela pode trazer HTML ou `<script>` via Markdown, link `javascript:`, imagem remota que vaza o IP (rastreamento) e links enganosos.
- Mitigação:
  - Markdown com `react-markdown` **sem** `rehype-raw` e com `skipHtml`; nada de `dangerouslySetInnerHTML` no código da conversa (regra de lint `react/no-danger` como erro);
  - `urlTransform` que só deixa `http:`, `https:` e `mailto:`;
  - imagens do modelo renderizadas como texto ("imagem: host"), nunca carregadas; a CSP já bloqueia imagem remota, e isso é a segunda camada;
  - links abrem pelo comando `app.open_external {url}`, que mostra a URL completa numa confirmação nativa e abre no navegador do sistema;
  - a webview nunca navega: `on_navigation` no hospedeiro só permite a origem do app, e novas janelas são negadas.
- Teste: fixtures de Markdown com `<img src=x onerror>`, `<script>`, `[x](javascript:alert(1))`, `![](https://rastreador/p.png)` e `<iframe>`; o DOM resultante não tem script, iframe nem `img` remoto; um teste do hospedeiro em que a navegação para `https://exemplo.com` é recusada.

### 2.5 Descoberta do Ollama e do LM Studio

**S-16 · Sondagem fora do loopback e processo local se passando por Ollama** · S/I · Baixa / Médio · **Baixa** · kepler-backend
- Mitigação:
  - a detecção automática sonda só `127.0.0.1` e `[::1]` (literais, sem resolver `localhost`), nas portas 11434 e 1234, e nunca varre a LAN;
  - host e porta manuais seguem a S-11;
  - nunca anexar chave a provedor local;
  - um provedor detectado só é usado para conversar depois de o usuário confirmar uma vez ("Ollama em 127.0.0.1:11434, usar?").
- Personificação: em máquina com várias contas, outro usuário pode escutar na 11434 e receber os prompts. No Linux, conferir que o socket que escuta pertence ao mesmo UID (coluna `uid` de `/proc/net/tcp{,6}`) e, se não for, mostrar "serviço de outro usuário". No Windows fica como risco aceito no M1.
- Teste: a sondagem não abre conexão para nenhum endereço fora do loopback (resolvedor e *connector* falsos); no Linux, um *listener* fixture de outro UID é marcado como não confiável (teste com `#[ignore]` quando o runner não permitir).

### 2.6 Catálogo assinado

**S-17 · Catálogo falso, rollback, ausente ou com preços adulterados** · T/S · Baixa / Alto · **Alta** · kepler-backend + forge-plataforma
- Mitigação:
  - **Verificação:** `minisign_verify::PublicKey` embutida como constante (duas chaves: a atual e a próxima, para a rotação). Verificar a assinatura dos **bytes** do arquivo **antes** de qualquer `serde_json`, com `allow_legacy = false`. O comentário confiável (assinado) carrega `seq` e `published_at`, que precisam bater com o JSON.
  - **Rollback:** `seq` inteiro e monotônico. Recusar `seq` ≤ max(aplicado, embutido). Gravar em `catalog_state` os bytes brutos e a assinatura, e verificar de novo a cada carga, o que também protege contra edição direta do banco.
  - **Congelamento:** a tela mostra a data do catálogo e avisa se ele tiver mais de 30 dias.
  - **Ausente ou inválido:** usar o último válido ou a cópia embutida. Aplicação atômica, numa transação, sem aplicar seção pela metade. O erro aparece em `catalog.status`.
  - **Busca:** HTTPS, até 2 MiB, 1 vez por dia, desligável. Redirecionamento só para hosts da lista (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`). Sem identificadores da instância no pedido.
  - **Preços:** só do catálogo assinado. Validar `0 ≤ preço ≤ teto`. Conta em micro-USD inteiros com `checked_mul`; estouro gera `cost_unavailable` em vez de valor errado. `price_version` gravado em cada `usage_event`.
  - **Build:** o CI verifica a assinatura da cópia embutida.
- Teste: catálogo com 1 byte alterado, assinado por outra chave, com `seq` menor, com comentário confiável divergente ou com 3 MiB é recusado, e o anterior continua valendo; `catalog_state` adulterado no banco é recusado na carga; preço negativo ou enorme é recusado; conta que estoura resulta em `cost_unavailable`.

### 2.7 IPC, webview e servidor

**S-18 · Comandos novos sem capability, sem validação ou devolvendo segredo** · E/I · Média / Alto · **Alta** · halley-dispositivos + kepler-backend
- Mitigação:
  - cada comando novo (`provider.*`, `model.list`, `catalog.*`, `usage.summary`, `task.*` da conversa, `app.open_external`) entra **por nome** em `capabilities/main.json`, só para a janela `main`, sem URLs `remote` e sem *plugins* com acesso a `fs`, `shell` ou `http` (a webview nunca fala com a rede);
  - argumentos validados por tipo no núcleo: chave com 8 a 512 caracteres ASCII imprimíveis e sem espaço nem CR/LF (contra injeção de header); `label` ≤ 100; `base_url` pela S-11;
  - **nenhum comando devolve segredo**, só `fingerprint`; não existe comando de "revelar chave";
  - `provider.remove` é ★.
- Teste:
  - o teste atual `capability_grants_every_catalog_command` vira igualdade: o conjunto de permissões é exatamente `{allow-<cmd> do catálogo}`, sem nada a mais;
  - `other_windows_are_denied` cobre os comandos novos;
  - um teste sobre os bindings gerados falha se algum tipo de **retorno** tiver campo `key`, `secret`, `api_key` ou `token`.

**S-19 · CSP atual diverge da SRS §11.2 (achado no código)** · E/I · Média / Alto · **Alta** · halley-dispositivos
- Local: `apps/desktop/tauri.conf.json`, `app.security.csp`. A política atual é `default-src 'self' ipc: http://ipc.localhost; img-src ...; style-src ...`. Faltam `script-src 'self'` explícito (hoje herda `ipc:` e `http://ipc.localhost` do `default-src`), `object-src 'none'`, `frame-ancestors 'none'`, `base-uri 'none'`, `form-action 'none'` e `connect-src` restrito.
- Correção: usar a string da SRS §11.2, mais `base-uri 'none'; form-action 'none'`; ligar `app.security.freezePrototype: true`; manter `dangerousDisableAssetCspModification` desligado; `img-src` nunca com `https:` (S-15).
- Teste: teste de unidade no `oly-desktop` que lê o `tauri.conf.json` e confere cada diretiva (presença das obrigatórias e ausência de `unsafe-eval`, `https:`, `*` e `http:` fora de `http://ipc.localhost`).

**S-20 · Servidor WebSocket exposto pelo M1** · E/I · Baixa / Crítico · **Baixa (hoje controlada)** · forge-plataforma
- Situação em `main`: `apps/server` só escuta em loopback (`bind_addr` recusa outro endereço), recusa `Origin` fora da lista com 403 e limita mensagem (1 MiB) e requisições simultâneas (32). Sem `Origin` (cliente que não é navegador), aceita; isso vale até o M7. O desktop não depende de `axum` nem abre porta, e o `desktop-build.yml` só publica os pacotes do Tauri.
- Requisito: o M1 **não** liga o modo servidor, não empacota o `oly-server`, não abre porta no desktop e não usa `tauri-plugin-localhost`.
- Teste: um passo de CI que falha se `cargo tree -p oly-desktop -e normal` contiver `axum` ou `tauri-plugin-localhost`; os testes atuais `bind_is_loopback_only` e `foreign_origin_is_refused` continuam.

### 2.8 Banco

**S-21 · Banco, WAL e backups legíveis por outros usuários** · I · Média / Alto · **Alta** · gaia-dados
- Local: `crates/oly-store/src/lib.rs`, `open()`, cria o arquivo com o `umask` herdado (em geral `0644` no Linux). Conversas e uso são dado pessoal.
- Mitigação:
  - no Linux, `libc::umask(0o077)` no início do processo, o que cobre o banco, `-wal`, `-shm`, os backups do `VACUUM INTO`, o zip de export e os logs;
  - diretório de dados (`$XDG_DATA_HOME/io.github.optimuslyss.desktop`) com `0700`, corrigido se existir com permissão mais aberta;
  - no Windows, o diretório no perfil do usuário (`%APPDATA%`), com a ACL herdada (usuário, SYSTEM, Administradores); nunca em pasta compartilhada (o `installMode: currentUser` já ajuda);
  - backups no mesmo diretório privado, os 3 últimos, apagados pelo `instance.wipe`.
- Teste: no Linux, abrir o banco, forçar o WAL, fazer o backup e o export, e conferir `mode & 0o077 == 0` em todos os arquivos e `0700` no diretório.

**S-22 · SQL montado com texto** · T · Baixa / Alto · **Média** · gaia-dados
- Mitigação: só `rusqlite` com parâmetros (`params![]`); nada de `format!` em SQL. Nomes dinâmicos (o `group_by` do `usage.summary`) vêm de um `enum` fechado, mapeado para colunas fixas.
- Teste: `usage.summary` com `group_by` fora do enum é recusado na desserialização; o revisor confere com `grep` que não há `format!(` perto de `execute`/`prepare`.

### 2.9 Privacidade (LGPD) no M1

**S-23 · Dados enviados a terceiros e saídas de rede não declaradas** · I · Média / Médio · **Média** · kepler-backend + quill-docs
- Mapa de dados do M1:

  | Dado | Por quê | Onde fica | Prazo | Sai para |
  |---|---|---|---|---|
  | API keys | executar o pedido do usuário | `secrets` (cifrada) | até o usuário remover | só o provedor da própria chave |
  | Conversas | executar o pedido do usuário | `messages` (em claro, protegidas pelas permissões do arquivo e pela cifra de disco do SO) | até o usuário apagar | o provedor escolhido |
  | Uso e custo | CUS-01/02 | `usage_events`, agregado em 13 meses | SRS §5 | nada |
  | IP | busca do catálogo e da cotação | não guardado | não guardado | GitHub e a fonte da cotação |

- Mitigação: a política de privacidade declara as saídas do M1: provedores, GitHub (catálogo) e **a fonte da cotação de moeda** (CUS-02, SRS 8.6), que também precisa ser desligável. Nenhuma telemetria. `instance.wipe` apaga banco, backups, logs e a chave mestra (todas as versões).
- Teste: com catálogo e cotação desligados e sem provedor, abrir o app não gera nenhuma conexão de saída (teste com *connector* falso que registra tentativas).

## 3. Requisitos de segurança do M1

O QA (`argus-qualidade`) e o revisor (`sage-revisao`) cobram cada item. O número da ameaça está entre parênteses.

1. O cofre de plataforma está explícito no `Cargo.toml`. O armazenamento `mock` não existe fora de `cfg(test)` e não se usa keyutils como persistência (S-01).
2. Cofre trancado ou indisponível nunca gera chave nova. Com `NoEntry` e segredos gravados, o app entra em `key_lost` e não apaga nada sem confirmação (S-01, S-04).
3. Linux sem Secret Service: modo senha com Argon2id (`m=64 MiB, t=3, p=1`) e verificador. Nunca há chave em arquivo no desktop (S-01, D-1).
4. `key_version` em cada linha, uma entrada por versão no cofre e a ordem de rotação da S-03 seguida sempre que houver recifragem (S-03).
5. XChaCha20-Poly1305 com nonce aleatório por cifragem, chave derivada por HKDF e AAD `v1 ‖ instance_id ‖ secret_id ‖ kind ‖ key_version ‖ bound_origin` (S-05).
6. Segredos em `secrecy`/`zeroize`, sem `Debug`/`Display`/`Serialize` (provado em compilação), e header marcado `sensitive` (S-06).
7. O export não leva `secrets` e passa pelo redator. Backups com as permissões do item 21 (S-07).
8. Redator aplicado em `tracing`, no *panic hook*, no `to_wire` dos erros, nos deltas do Channel (com estado) e no que se grava (`status_detail`, mensagens de erro) (S-08).
9. Padrões por provedor da S-09; corpo de erro só com campos extraídos e truncados; `reqwest::Error::without_url()`; Gemini só com header; `base_url` sem *userinfo*, *query* nem fragmento (S-09).
10. **Teste do canário** cobrindo log, erro IPC, evento, banco e export, rodando no CI. É o critério de saída "nenhum segredo em log, export ou erro" (S-08).
11. `redirect::Policy::none()` em todos os clientes de provedor (S-10).
12. Regras da `BaseUrl` (esquemas, `http` só em loopback e faixas privadas, link-local recusado), resolvedor contra *rebinding* e `no_proxy` para `http` (S-11).
13. Chave ligada à origem. Trocar a URL base exige colar a chave de novo, ou é comando ★ se a D-2 for recusada (S-12).
14. TLS com raízes do SO, ≥ 1.2, e `danger_*` proibidos por `clippy.toml` (S-13).
15. Tempos e limites de tamanho da S-14, com `max_tokens` sempre enviado (S-14).
16. Markdown sem HTML, `urlTransform` com lista de esquemas, imagens do modelo não carregadas, links por `app.open_external` com confirmação e navegação da webview bloqueada (S-15).
17. Detecção local só em `127.0.0.1`/`[::1]`, confirmação antes do primeiro uso, nenhuma chave para provedor local e checagem de UID no Linux (S-16).
18. Catálogo: `minisign-verify` antes do parse, `seq` monotônico, verificação de novo a cada carga, recuo para a cópia embutida, hosts de redirecionamento na lista, até 2 MiB, preços validados e conta com `checked_mul` (S-17).
19. Capabilities iguais ao catálogo de comandos (teste de igualdade); argumentos validados no núcleo; nenhum retorno com segredo (teste sobre os bindings); `provider.remove` ★ (S-18).
20. CSP da SRS §11.2 + `base-uri 'none'; form-action 'none'`, `freezePrototype: true` e teste que confere a CSP (S-19).
21. `umask 077` e diretório `0700` no Linux, com teste das permissões do banco, WAL, SHM, backup e export (S-21).
22. O desktop não abre porta nem depende de `axum`, e o `oly-server` não é empacotado (teste no CI) (S-20).
23. SQL só com parâmetros e `group_by` por enum fechado (S-22).
24. A política de privacidade declara as saídas do M1 (incluindo a cotação), cada uma desligável, e o `instance.wipe` apaga tudo, inclusive as chaves do cofre (S-23).
25. `prctl(PR_SET_DUMPABLE, 0)` no Linux (S-02). Item Baixa: não bloqueia a release, mas é barato.

## 4. Decisões para o dono (Jean)

- **D-1:** Linux sem Secret Service. Recomendo pedir a senha a cada abertura, sem guardá-la. Alternativas: recusar abrir ou pedir que o usuário instale um chaveiro. Gravar a chave em arquivo fica descartado.
- **D-2:** trocar a URL base de um provedor exige colar a chave de novo. Recomendo sim: fecha a S-12 por criptografia, com um custo pequeno de UX.
- **D-3:** `http` sem TLS aceito para loopback e LAN privada, com aviso. Recomendo sim, porque vLLM e LiteLLM na LAN são uso legítimo. A alternativa seria aceitar só loopback.
- **D-4:** quem guarda a chave privada minisign do catálogo. Recomendo guardá-la fora do CI, cifrada com senha, com o Jean e com um backup, e gerar já a chave "próxima" para embutir junto (S-17).
- **D-5:** sem chave de recuperação no M1. Se a chave mestra for perdida, o usuário cadastra as API keys de novo. Recomendo aceitar.

## 5. Fica para depois

- **Modo servidor (M7):** `OLY_MASTER_KEY_FILE`, autenticação, rejeitar WebSocket sem `Origin`, checagem de `Host` e limite de tentativas (SRS T5, ADR-12).
- **Ferramentas e permissões de agente (M2):** injeção de prompt com efeito (SRS T1), "contaminação por turno" e auditoria encadeada.
- **CLIs de assinatura:** regras da SRS 8.3 (credenciais, integridade, ambiente).
- **Comando de rotação da chave mestra** na interface (o formato entra no M1, S-03).
- **Cifra das conversas em repouso:** hoje dependemos das permissões do arquivo e da cifra de disco do SO. Reavaliar com a biblioteca (M4), por causa do FTS.
- **Windows:** dumps do WER com memória do processo e checagem do dono do socket local (S-16).
- **Sandbox do app inteiro** (Flatpak ou AppContainer) contra outros processos do mesmo usuário (S-02).
- **OAuth (HUB-04) e tokens maiores que 2.560 bytes:** já cobertos pelo desenho do envelope.
