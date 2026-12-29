# Spike 003 — critérios de aprovação

**Escrito antes de qualquer código e de qualquer medição. Congelado por delegação do Xavier em 2026-12-29, por confirmar por ele.** Os limites são uma proposta de quem fez o spike: o Xavier pediu o trabalho sem o seu auxílio e ainda não os leu. Se os mudar, faz-se uma versão nova, noutro ficheiro, e volta-se a medir.

O SHA-256 deste ficheiro fica no `README.md` ao lado e na proposta de ADR. Depois de congelado não é editado: os desvios vão para `RESULTADOS.md`.

## Pergunta

Conseguimos ler texto em português, com acentos, em imagens do telemóvel, com um motor só em Rust dentro do Wasmtime, sem WASI e sem rede, com erros, tempo e memória que sirvam para **procurar** imagens num caso?

Não se pergunta se serve de transcrição. Seja qual for o resultado, é uma leitura automática com erros, e quem investiga confirma-a na imagem.

## O que já se sabia ao escrever isto

- O `docs/12-NATIVE-ANALYSIS.md`, secção 5: o alfabeto do modelo por omissão do `ocrs` parece não ter letras acentuadas; o autor do PP-OCRv5 latin declara 84,7% de exatidão nos testes dele.
- O README do `ocrs-models`: treinado com o HierText, CC-BY-SA 4.0.
- O `tesseract` não está instalado neste Mac, e não se instala.
- Nenhum modelo foi descarregado nem corrido.

## Candidatos

| | Deteção de linhas | Reconhecimento |
|---|---|---|
| A | modelo por omissão do `ocrs` | modelo por omissão do `ocrs` |
| B | a do `ocrs` ou a do PP-OCRv5 mobile | PP-OCRv5 mobile, latin |

O motor é sempre o `rten`. A deteção do B e todos os parâmetros escolhem-se só com o conjunto de **afinação**. O Tesseract, se existisse, seria só referência.

## Imagens

Todas sintéticas, feitas por um script com sementes fixas, com a verdade ao lado. Nenhum dado real. Dois conjuntos com sementes e textos sorteados à parte:

- **Afinação:** 10 de cada grupo. Pode ver-se e repetir-se à vontade.
- **Avaliação:** 40 de cada grupo com texto e 60 sem texto. Mede-se com os parâmetros já fechados num commit. Se depois se mudar alguma coisa por causa dela, isso é um desvio e escreve-se.

| Grupo | Conteúdo |
|---|---|
| Capturas | Conversas, definições e listas simuladas, 1080 × 2340, fundo claro e escuro, letra de vários tamanhos, PNG e JPEG |
| Recibos | Recibos simulados «fotografados»: 12 megapixels, rotação até ±5°, perspetiva ligeira, sombra, ruído, desfoque, JPEG |
| Documentos | Páginas A4 a 200 dpi, com e sem serifa, em papel com ruído ligeiro, JPEG |
| Sem texto (controlo negativo) | Cor lisa, gradientes, ruído, texturas, formas, riscas, grelhas e paisagens desenhadas |

## Como se conta

- Verdade e leitura em NFC, com qualquer sequência de espaços e mudanças de linha trocada por um espaço. Maiúsculas, acentos e pontuação contam.
- Ordem de leitura: de cima para baixo e, na mesma linha, da esquerda para a direita.
- **CER** de um grupo: soma das distâncias de Levenshtein, por carácter Unicode, a dividir pela soma dos caracteres da verdade.
- **Acentos:** das letras acentuadas e «ç» da verdade, quantas saem iguais no alinhamento mínimo.
- **Texto inventado:** uma imagem sem texto em que saem 2 ou mais letras ou algarismos, com o mesmo corte de confiança que se usa nas outras.
- **Tempo:** do pedido ao texto, com a descodificação da imagem e o carregamento do modelo, sem a compilação do módulo. Um só fio. Compilação otimizada. Cada imagem 3 vezes, em alturas diferentes; conta a mediana das 3, e regista-se a carga da máquina.
- **Memória:** a memória linear máxima do módulo, e o máximo residente do processo inteiro.

## Critérios

| ID | Critério | Limite | Tipo |
|---|---|---|---|
| O1 | CER nas capturas de ecrã | ≤ 3% | Eliminatório |
| O2 | CER nos documentos | ≤ 3% | Eliminatório |
| O3 | CER nos recibos fotografados | ≤ 10% | Condicional |
| O4 | Acentos certos, em capturas e documentos juntos | ≥ 90% | Eliminatório |
| O5 | Texto inventado no controlo negativo | ≤ 3 de 60 imagens, e nenhuma com mais de 10 letras ou algarismos | Eliminatório |
| O6 | Tempo por imagem no Wasmtime, neste Mac (i9-9880H) | mediana ≤ 5 s e p95 ≤ 10 s, em cada um dos quatro grupos | Condicional |
| O7 | Memória | módulo ≤ 512 MiB (o limite que o conversor de imagens já tem) e processo ≤ 768 MiB, em todas as imagens | Condicional |
| O8 | Tamanho | modelos ≤ 25 MiB; módulo `.wasm` sem os modelos ≤ 10 MiB | Condicional |
| O9 | Determinismo: texto, posições e confiança iguais, byte a byte | 100% das imagens em 3 execuções, em processos diferentes | Eliminatório |
| O10 | Isolamento: o módulo só importa `size`, `read_at` e `emit`; imagens truncadas, alteradas ou ao acaso, e limites de memória, instruções e tempo, acabam com um erro e o anfitrião continua | 0 importações a mais; 0 falhas em ≥ 500 entradas estragadas | Eliminatório |
| O11 | Licença do motor e do modelo, lida na origem | permite distribuir num produto comercial fechado, sem obrigar a abri-lo | Eliminatório |
| O12 | Dados de treino | listados pelo autor do modelo, com a licença de cada um | Condicional |

O determinismo entre Intel, ARM e Windows só se mede se houver onde: se não, fica «não medido».

## Regra de decisão

Aplica-se a cada candidato em separado.

- **Aprovado:** todos os eliminatórios passam e, no máximo, um condicional falha, com correção identificada.
- **Aprovado com pendentes:** nada falhou além disso, mas há critérios por medir.
- **Reprovado:** um eliminatório falha, ou dois condicionais.

Se nenhum passar, a conclusão é essa: a DF-017.7 não começa. Os limites não se ajustam aos resultados.

## O que não vai provar, seja qual for o resultado

- Fotografias e capturas reais, letra manuscrita, ecrãs fotografados, texto sobre fotografias, letras não latinas.
- Línguas de Moçambique além do português.
- Tempo no computador mínimo do cliente (4 núcleos, por confirmar).
