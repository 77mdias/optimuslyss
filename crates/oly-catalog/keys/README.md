# Chaves públicas do catálogo

Cada arquivo `*.pub` desta pasta (formato minisign, Ed25519) entra no binário como chave confiável do catálogo (`build.rs`). Devem ficar aqui duas: a atual e a reserva, para a rotação (S-17, D-4).

**Nenhuma chave privada entra no repositório nem no CI.** A privada de produção é do Jean: fica fora do CI, cifrada com senha, com a reserva já gerada e um backup (D-4).

## Enquanto não houver assinatura de produção (M1)

Sem `catalog/catalog.json.minisig` commitado, o `build.rs` gera uma chave Ed25519 descartável a cada build, assina o `catalog.json` com ela e confia na pública só naquele binário. A privada só existe na memória do `build.rs` e some com ele, então ninguém assina outra coisa com ela. Build `release` nesse estado mostra um `cargo:warning`, e `Catalog::embedded_is_dev_signed()` devolve `true`.

## Assinar para um release (Jean, fora do CI)

1. Gerar o par uma vez, Ed25519, com senha (`minisign -G -p catalog-1.pub -s catalog-1.key`) e a reserva (`catalog-2`). Copiar só os `.pub` para esta pasta.
2. A cada release que mude o catálogo: subir `seq` e `version`, atualizar `published_at` e assinar os **bytes** do arquivo com o comentário confiável que o app confere:

   ```sh
   minisign -S -s catalog-1.key -m crates/oly-catalog/catalog/catalog.json \
     -t "seq:<seq> published_at:<published_at>"
   ```

   A assinatura precisa ser *pre-hashed* (padrão do minisign atual); assinatura legada é recusada.
3. Commitar `catalog/catalog.json.minisig`. Com ele presente, o `build.rs` não gera chave nenhuma e só as chaves desta pasta valem; o teste `embedded_catalog_verifies` falha no CI se a assinatura não bater.
