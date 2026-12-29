# Spike 003 — resultados

**Data:** 2026-12-29
**Decisão pela regra congelada:** **nenhum candidato passa.** O A falha nos erros, nos acentos e no texto inventado. O B lê bem, e falha no tempo e na declaração dos dados de treino: dois condicionais, e a regra só deixa um.
**Critérios:** `CRITERIOS.md`, SHA-256 `f482ca45ed29013a3edc9e77072b2be5c3be85b0b37a91e98269d21086fb751c`, inalterado desde antes do código. Congelado por delegação do Xavier, **por confirmar por ele**.

## Medições

Conjunto de avaliação: 40 capturas, 40 recibos, 40 documentos e 60 imagens sem texto, **todas sintéticas**. Os parâmetros foram fechados num commit antes de o ler.

| ID | Limite | A: `ocrs` por omissão | B: PP-OCRv5 latin, com o `rten` |
|---|---|---|---|
| O1 capturas | CER ≤ 3% | 6,20% (1318 em 21 274): **falha** | 0,61% (129 em 21 274): passa |
| O2 documentos | CER ≤ 3% | 5,84% (3005 em 51 488): **falha** | 0,07% (34 em 51 488): passa |
| O3 recibos | CER ≤ 10% | 11,84% (2193 em 18 529): **falha** | 0,38% (71 em 18 529): passa |
| O4 acentos | ≥ 90% | 0 em 2984: **falha** | 2984 em 2984: passa. Nos recibos, 558 em 568 |
| O5 texto inventado | ≤ 3 de 60, até 10 letras | 34 de 60, até 338 letras: **falha** | 2 de 60, com 10 e 3 letras: passa **à justa** |
| O6 tempo | mediana ≤ 5 s, p95 ≤ 10 s | **falha** | **falha** (tabela seguinte) |
| O7 memória | módulo ≤ 512 MiB, processo ≤ 768 MiB | 320 e 303 MiB: passa | 135 e 210 MiB: passa |
| O8 tamanho | modelos ≤ 25 MiB, módulo ≤ 10 MiB | 11,6 e 3,9 MiB: passa | 12,3 e 3,9 MiB: passa |
| O9 determinismo | 100% em 3 execuções | não medido: uma só execução | 180 em 180 iguais, nas 3 execuções: passa |
| O10 isolamento | só 3 importações; ≥ 500 entradas estragadas | 3 importações; entradas não medidas | 3 importações; 500 entradas estragadas e os 3 limites, 0 falhas do anfitrião: passa |
| O11 licença | distribuição comercial fechada | passa, com atribuição | passa |
| O12 dados de treino | listados, com licença | passa: HierText, CC BY-SA 4.0 | **falha**: não estão declarados |

«Tesseract»: **não medido**. Não está instalado neste Mac, e o combinado era não o instalar.

### Tempo do B

Um fio, com a descodificação e o carregamento dos modelos. Mediana de 3 execuções por imagem.

| Grupo | Mediana | p95 | Processador, mediana | Processador, p95 | Instruções, mediana |
|---|---|---|---|---|---|
| Capturas | 27,9 s | 42,0 s | 16,1 s | 21,3 s | 75 mil milhões |
| Recibos | 35,5 s | 42,0 s | 18,9 s | 21,5 s | 84 mil milhões |
| Documentos | 51,1 s | 84,3 s | 33,6 s | 43,1 s | 154 mil milhões |
| Sem texto | 4,5 s | 7,0 s | 3,6 s | 4,9 s | 15 mil milhões |

- **A máquina estava muito ocupada por outros trabalhos** (carga média de 1 minuto entre 10 e 509, mediana 105, em 16 fios). O tempo de relógio está inflacionado, e por isso se regista também o de processador, que sofre menos.
- **A conclusão não depende disso.** A captura que menos processador gastou, na melhor execução, gastou 7,9 s, e o limite da mediana são 5 s. Num ensaio de afinação com 8 imagens e a carga entre 9 e 16, as capturas levaram 10 a 12 s de relógio, e os documentos 29 a 48 s.
- Os documentos demoram mais porque têm mais linhas. Uma imagem sem texto custa só a deteção.
- Num perfil do módulo com um documento, 47% do tempo era a multiplicação de matrizes, que já usa SIMD, e 34% a convolução em profundidade, que o `rten` faz com código genérico. Mesmo que essa custasse zero, os documentos continuavam acima do limite.
- **Correção possível:** repartir as linhas por vários processos, e pesos de 8 bits. Nenhuma se experimentou.

### Entradas estragadas (B)

500 imagens truncadas, alteradas ou ao acaso: 309 acabaram com erro e 191 ainda se leram, por o estrago deixar a imagem abrir. De 100 em 100, e no fim, o anfitrião leu uma imagem boa com o mesmo resultado. Os limites de memória, instruções e tempo pararam o módulo, cada um com a sua razão.

- A mais demorada levou 143,7 s de relógio, com a máquina ocupada, abaixo do limite de 300 s do spike. Um produto precisa de um limite mais curto, e de o dizer.
- O módulo sai sempre pela mesma instrução: não se distingue um erro previsto de um `panic`.

## Onde o B erra

- Círculos de ícones lidos como «O», «0» ou «C»: é quase todo o erro das capturas.
- O travessão «–» não está no alfabeto do modelo, e sai como hífen.
- Nos recibos, «º» como «°», «x» como «X», e «í» como «i» (10 vezes). Uma vez perdeu-se a quantidade de um artigo.
- Nos documentos, «0» como «o» (12 vezes, em horas e números) e pontos finais perdidos.
- Em imagens sem texto, inventa «1», «/» e «I».

O corte de confiança ficou em 0,5, o primeiro valor que se experimentou. Não se procurou outro.

## Licenças, lidas na origem em 2026-12-29

| O quê | Licença | Onde |
|---|---|---|
| `rten` 0.28.0 e `ocrs` 0.14.0 | MIT ou Apache-2.0 | [rten](https://github.com/robertknight/rten), [ocrs](https://github.com/robertknight/ocrs) |
| As outras crates do módulo | Todas com uma licença já aceite no `deny.toml`, vista nos metadados do Cargo. O `cargo deny` **não se correu**: não está instalado | — |
| Modelos do `ocrs` | CC BY-SA 4.0: o autor diz que herdam a do HierText. Deixa distribuir com atribuição; um modelo **alterado** tem de sair com a mesma licença | [LICENSE.md](https://github.com/robertknight/ocrs-models/blob/main/LICENSE.md) |
| Dados de treino do `ocrs` | HierText, CC BY-SA 4.0 | [README](https://github.com/robertknight/ocrs-models), [HierText](https://github.com/google-research-datasets/hiertext) |
| Modelos PP-OCRv5 | Apache-2.0 | [deteção](https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx), [latin](https://huggingface.co/PaddlePaddle/latin_PP-OCRv5_mobile_rec_onnx), [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR/blob/main/LICENSE) |
| Dados de treino do PP-OCRv5 | **Não declarados.** Os autores dizem quantas amostras (22,6 milhões) e de que tipo, e que parte veio de PDF e livros eletrónicos, anotados por outro modelo. Não dizem quais, nem com que licença. Do modelo latin só se conhece o tamanho do conjunto de teste | [arXiv 2507.05595](https://arxiv.org/abs/2507.05595), [arXiv 2603.24373](https://arxiv.org/abs/2603.24373), [línguas](https://github.com/PaddlePaddle/PaddleOCR/blob/main/docs/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.en.md) |

Isto não é um parecer jurídico.

## O que o spike apanhou

1. **O alfabeto por omissão do `ocrs` não tem acentos:** está no código, e nenhuma das 2984 letras acentuadas saiu certa.
2. **A `wasm-bindgen` entra no módulo.** O `rten` e o `ocrs` pedem-na sempre em WebAssembly, e ela deixa importações de JavaScript, que o nosso anfitrião recusa. Aqui trocou-se por uma vazia (`sem-js`). Com ela, o módulo só importa `size`, `read_at` e `emit`.
3. **O `min_area_rect` do `rten-imageproc` falha em linhas compridas:** devolvia retângulos minúsculos, e linhas inteiras desapareciam sem aviso. Num documento de afinação perdia-se até 69% do texto. O leitor passou a ter o seu, e o erro nos documentos desceu para menos de 0,1%. Viu-se só porque a verdade estava ao lado: um produto tem de contar as linhas detetadas que ficaram por ler.
4. **Não foi preciso converter nada:** o autor do PP-OCRv5 já o publica em ONNX, e o `rten` lê ONNX.

## Desvios

- **O A correu uma vez, e não três,** no conjunto de avaliação. Já falhava quatro eliminatórios, e a máquina estava ocupada. O tempo dele é de uma só execução, e o determinismo não se mediu.
- **As três execuções do B sobrepuseram-se em parte,** começadas em alturas diferentes, e a par de outros programas.
- **Alguns rótulos fixos** («Subtotal», «Página 1») repetem-se nos dois conjuntos. As frases não.
- **A ordem de leitura do A é a do nosso leitor,** igual à do B, e não a do `ocrs`, que separa as colunas. Favorece-o.
- **O A não dá confiança:** no texto inventado não teve corte nenhum.
- **Determinismo entre Intel, ARM e Windows:** não medido, por não haver onde. O módulo não usa *relaxed SIMD*.
- **Fora dos critérios:** o conjunto de afinação serviu para escolher entre a deteção do `ocrs` e a do PP-OCRv5 com 960, 1280 e 1600 pontos. Com o erro 3 corrigido, só a de 960 se mediu nas 40 imagens; as outras compararam-se em 8. A de 960 foi a mais barata, e ficou dentro de todos os limites de erro. A do `ocrs` errou menos nas capturas.

## O que isto não prova

- **Nada com imagens verdadeiras.** As letras são as do macOS, sobre fundos feitos por um programa. Um erro de 0,07% em páginas sintéticas não se promete a ninguém: o próprio autor declara 84,7% de exatidão no conjunto de teste dele.
- Letra manuscrita, ecrãs fotografados, texto sobre fotografias, letras não latinas, HEIC.
- Outras línguas de Moçambique.
- O tempo num computador como os do cliente.

## Repetir

`./medir.sh <pasta de trabalho>` faz tudo, em horas. Os modelos ficam nessa pasta e nunca no repositório; `modelos.sha256` tem os hashes, e `modelos.sh` a origem exata. `corpus/manifestos/` tem o SHA-256 de cada imagem e as versões. O de afinação fez-se duas vezes, com as mesmas 40 imagens byte a byte. O módulo medido tem o SHA-256 `d4add12c07c1da0970bd83250ec5aaedcc40ce3dba5e54b81f2b88bba608723e`. Rust 1.100.1, Wasmtime 48.0.12 com as opções do produto, macOS, Intel i9-9880H.

O plano para a DF-017.7, se o Xavier a quiser, está em `PLANO-DF-017.7.md`.
