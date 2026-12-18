# Avatares dos agentes

16 avatares do conjunto inicial (EST-01), um por papel, com os ids da seção 6.3 de `docs/design/m2-estudio-de-agentes.md`. WebP 256 × 256, sem metadados.

## Licença

Dedicados ao domínio público pela [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/), na medida em que houver direitos sobre eles (RNF-OSS-10 aceita domínio público).

## Origem

Gerados em 2026-12-17 pela API do Google AI Studio (modelo `gemini-nano-banana-3`, 1K, 1:1) e reduzidos para 256 px. Os termos da API dizem que o Google não reivindica a propriedade do conteúdo gerado. Toda imagem traz a marca d'água invisível SynthID do Google.

Estilo escolhido pelo Jean: pelúcias em formas geométricas com curvas, cada uma diferente, com rosto expressivo e o objeto do papel. Todas em **branco, com fundo transparente, para a interface pintar na cor que o usuário escolher** (multiplicar a imagem pela cor, que preserva sombra e textura; os olhos continuam pretos).

Como o modelo não devolve transparência, cada imagem foi gerada sobre verde puro (#00FF00), sem sombra, e recortada por chroma key com remoção do verde nas bordas.

Prompt base, com a forma e o objeto de cada um:

> Portrait avatar of a soft plush toy shaped as {forma}, not an animal. The whole toy is made of a single plain off-white plush fabric, no other colors anywhere except the black glossy eyes: the shape, the face details and the small held object are all the same off-white felt and plush. Expressive and lively face on its front: glossy black eyes with catchlights, subtle stitched eyebrows, a warm friendly stitched smile. Visible fabric texture: velvety plush, fine stitched seams along the curved edges. Centered, facing the viewer, three-quarter view, the whole shape visible with margin around it. Background: perfectly flat solid pure chroma green #00FF00, uniform, no gradient, no floor, no cast shadow, no reflection, no other objects, no text. Even soft studio lighting with gentle shading on the toy, high-end toy product photography, square composition.

| id | Forma e objeto |
|---|---|
| `generalist` | esfera com caneca e bloco de notas |
| `architect` | pirâmide arredondada com esquadro |
| `developer` | cápsula com fone e broche `{ }` |
| `reviewer` | cubo fofo com lupa |
| `researcher` | cilindro com luneta e livros |
| `writer` | gota com caneta-tinteiro |
| `designer` | estrela com paleta |
| `analyst` | prisma hexagonal com gráfico de barras |
| `tester` | lua crescente com prancheta |
| `coordinator` | rosquinha com apito e bandeirinha |
| `translator` | nuvem com balões de fala |
| `support` | feijão com headset |
| `security` | arco com escudo |
| `ops` | cone com chave inglesa e engrenagem |
| `teacher` | coração com quadrinho e triângulo |
| `assistant` | espiral com calendário de mesa |
