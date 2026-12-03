# Política de assinatura de código

> **Rascunho (M0).** A primeira release sai sem assinatura (RNF-OSS-07). O pedido à SignPath Foundation vem depois dela.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

<!-- A frase acima só vale depois da aprovação da SignPath. -->

## O que é assinado

- Instalador do Windows (NSIS), depois da aprovação da SignPath.
- Linux (`.deb`, `.rpm`, AppImage): checksums SHA-256 e assinatura Sigstore (`cosign sign-blob`).
- Imagem Docker do modo servidor: cosign *keyless* pelo OIDC do GitHub Actions, com SBOM. A SignPath não cobre contêineres.

Todo binário sai do GitHub Actions, a partir de uma tag assinada no repositório público. Nenhum binário é montado à mão.

## Papéis

| Papel | Quem | O que faz |
|---|---|---|
| Autores | Contribuidores com DCO | Enviam PRs |
| Revisores | @77mdias | Revisam toda PR, inclusive as de fora |
| Aprovadores | @77mdias | Aprovam cada release para assinatura |

MFA obrigatório no GitHub e na SignPath para todos os papéis (RNF-OSS-04).

## Privacidade

O Optimuslyss não tem servidor próprio e não coleta telemetria. Ele só envia dados aos sistemas que o usuário escolhe e configura: provedores de modelo (API ou CLI), o bot do Telegram do próprio usuário, a VPS do próprio usuário e, de forma declarada e desligável, o catálogo de modelos e as atualizações publicados nas releases do GitHub do projeto. A política completa é exibida no instalador e na primeira abertura.

## O que o pacote não inclui

Nenhum CLI de provedor (Claude Code, Codex, OpenCode, Antigravity), nenhum componente proprietário e nenhum ativo fora de licença OSI ou domínio público.
