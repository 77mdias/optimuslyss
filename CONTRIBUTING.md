# Como contribuir

Obrigado pelo interesse. O Optimuslyss é Apache-2.0 e gratuito. Estas regras protegem a licença do projeto e a assinatura de código pela SignPath Foundation.

## 1. DCO: `Signed-off-by` em todo commit

Usamos o [Developer Certificate of Origin](https://developercertificate.org/) em vez de CLA. Ao assinar, você declara que tem o direito de enviar a contribuição sob a licença do projeto.

```sh
git commit -s -m "feat(store): add migration runner"
```

O CI recusa PRs com commit sem `Signed-off-by` igual ao autor do commit. Para corrigir: `git rebase --signoff main` e `git push --force-with-lease`.

## 2. Sala limpa (obrigatória)

O OpenBot usa a licença PolyForm Noncommercial 1.0.0, que **não é open source**. Por isso:

- **Não leia** o código, os testes, os textos de interface nem os prompts do OpenBot se você vai implementar algo aqui. Nem no GitHub.
- **Não copie, traduza nem adapte** nada dele: código, testes, textos, prompts, ícones, esquemas.
- Ideias vêm só dos documentos em `docs/` (`00`, `01`, `02`, `03`). O SRS §14 diz de onde veio cada ideia.
- Textos de interface e prompts são escritos do zero.
- Toda PR marca a declaração do template.

Se você já leu o código do OpenBot, conte na PR; podemos pedir que outra pessoa implemente aquela parte.

## 3. Dependências e ativos

- Só licenças aprovadas pela OSI e sem licença dupla comercial. O CI audita (`cargo-deny` e `web/scripts/check-licenses.mjs`) e bloqueia PolyForm, BUSL, SSPL, Commons Clause e pacotes sem licença.
- Ícones e fontes: só licença OSI ou domínio público (ex.: Lucide/ISC, fontes OFL-1.1). Nada CC-BY. Nenhum logo de provedor.
- Nenhum CLI de provedor (Claude Code, Codex, OpenCode, Antigravity) entra no pacote ou na imagem Docker.

## 4. Fluxo

- Uma mudança por PR, com base na `main`. Branches `feat/<area>-<descricao>`, `fix/...`, `chore/...`.
- Commits em inglês no padrão Conventional Commits (`feat:`, `fix:`, `docs:`...).
- Antes de abrir a PR:
  - Rust: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p <crate alterado>`.
  - Web (`web/`): `pnpm lint`, `pnpm typecheck`, `pnpm test`.
- Documentação e comunicação em português; código e nomes em inglês.

## 5. Segredos

Nunca commite `.env`, chaves ou tokens. Só `.env.example` sem valores. Achou uma falha de segurança? Veja `SECURITY.md`.
