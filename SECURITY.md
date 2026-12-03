# Política de segurança

## Versões com suporte

O projeto ainda não tem release. Depois da 0.1, só a última versão recebe correções de segurança.

## Como relatar uma falha

**Não abra issue pública.** Use o relato privado do GitHub: aba **Security** do repositório → **Report a vulnerability**.

Inclua: versão ou commit, sistema operacional, passos para reproduzir e impacto esperado. Nunca envie chaves, tokens ou dados de terceiros reais.

## O que esperar

- Confirmação de recebimento em até 7 dias.
- Avaliação e plano de correção em até 30 dias, conforme a gravidade.
- Crédito no aviso de segurança, se você quiser.

## Escopo de interesse

Fuga das pastas liberadas a um agente (sandbox e permissões), vazamento de segredos (cofre, redator, logs), leitura de credenciais de CLIs, autenticação do modo servidor (senha, TOTP, sessão), webhooks e o bot do Telegram.
