# Plano para a DF-017.7, se o Xavier a quiser

**Não está aprovado, e a história não começa assim:** nenhum candidato passou nos critérios do spike 003 (`RESULTADOS.md`), e o ADR-028 está `Proposed`. Este plano diz o que falta decidir e o que se faria depois.

## Antes de escrever código

1. **O Xavier confirma ou muda os critérios.** O congelamento foi delegado. Se aceitar que o OCR corra em segundo plano, sobre imagens escolhidas, o limite de tempo pode ser outro. Isso faz-se num `CRITERIOS-2.md`, com a razão, e nunca no ficheiro congelado.
2. **Os dados de treino.** O autor do PP-OCRv5 não diz de onde vieram. É uma pergunta para um advogado, com a da redistribuição do modelo. Se a resposta for não, a alternativa é treinar um modelo com dados conhecidos, e isso é outro spike.
3. **Imagens a sério, com consentimento.** Capturas e fotografias de telefones de teste, com a verdade escrita à mão. Os números do spike só valem para imagens sintéticas.
4. **O computador do cliente.** Medir o tempo num como os dele, antes de prometer alguma coisa.

## O que se faria

- `crates/parsers/ocr`: o leitor, só com o `rten`. O `ocrs` não faz falta, e é quem usa a `wasm-bindgen`. O `rten` também a pede em WebAssembly: ou o autor a torna opcional, ou se substitui por uma vazia, como aqui.
- Os modelos vão dentro do executável, cobertos pelo manifesto de componentes, e o SHA-256 de cada um fica com o resultado.
- Um trabalho como o de `read_images`: a pedido, sobre imagens escolhidas, uma de cada vez, que se pode parar sem perder o que já leu. Limites próprios no `wasm-host`.
- **Menos tempo,** pela ordem do que rende mais:
  1. Só detetar primeiro: numa imagem sem texto, não se chega a reconhecer nada.
  2. Repartir as linhas de uma imagem por vários processos. O reconhecimento é quase todo o custo, e as linhas não dependem umas das outras.
  3. Pesos de 8 bits. Muda o modelo, e obriga a medir outra vez os erros.
- Uma migração com uma linha por linha lida: texto, confiança, posição, SHA-256 do módulo e dos modelos.
- No ecrã, na pesquisa e no relatório: sempre «leitura automática», com a confiança, e à parte do texto de documentos (`OCR-001`).

## Riscos

| Risco | Mitigação |
|---|---|
| Alguém toma a leitura pelo que a imagem diz | O rótulo, a confiança, e a imagem ao lado |
| Um valor mal lido num recibo | Nunca se soma nem se compara o que o OCR leu |
| Horas de trabalho num telefone com milhares de imagens | Só sobre imagens escolhidas; estimativa antes de começar |
| A `rten` muda depressa e tem um só autor | Versão fixa; as imagens deste spike servem de teste a cada atualização |

## Testes

`OCR-001`; as imagens sintéticas daqui, com os limites de erro como teste; fuzzing do leitor de imagens e dos modelos; processos reais em `crates/test-support/broker`.
