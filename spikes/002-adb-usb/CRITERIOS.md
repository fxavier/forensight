# Spike 002 — critérios de aprovação

**Escrito antes de qualquer código.** O SHA-256 deste ficheiro fica registado no ADR-016. Depois de congelado não é editado: os desvios vão para `RESULTADOS.md`.

## Perguntas

1. Conseguimos, em Rust e a partir de Windows, ler ficheiros de um Android por USB, sem o servidor `adb` e sem nenhuma porta TCP?
2. Sem root nem contornar proteções (ADR-009), o que se consegue mesmo copiar de um telemóvel: mensagens, chamadas, WhatsApp, imagens e vídeos?

A segunda não aprova nem reprova o transporte. Decide o que o produto pode prometer.

## Material

- Samsung Galaxy A51, **em uso e com dados pessoais do dono**, com a depuração USB ligada por ele. O dono autorizou em 2026-12-26 que se teste com esses dados, sem apagar nada. Valem os limites da secção seguinte.
- Um telemóvel sem dados de ninguém, com mensagens, chamadas e WhatsApp inventados, para tudo o que obrigue a ler conteúdo.
- Windows 11 x64 em VirtualBox, com o USB do computador passado à máquina virtual. Não é um Windows real: o que lá passar fica por repetir num.
- Biblioteca `adb_client`, versão exata, só com `usb`.
- Faltam telemóveis de mais dois fabricantes (C9).

## O que se faz ao telemóvel

- **Não se apaga, move nem altera nada.** O `adb` oficial só prepara: cria uma pasta nova de ficheiros sintéticos no armazenamento partilhado, e recusa se já existir. No fim é o dono que a apaga, se quiser. O spike só lê.
- Não se instala nenhuma aplicação, não se faz root e não se muda nenhuma definição.
- **No telemóvel com dados pessoais:** o programa pode ler os dados para provar que se conseguem ler, mas só na memória do computador. Mostra e regista apenas contagens, tamanhos, versões e se conseguiu ou não. Nunca mostra nem guarda conteúdo, nomes de ficheiros, números ou contactos. Não se faz `adb backup` nem `bugreport`, que escreviam esses dados no disco.
- **No telemóvel sem dados de ninguém:** o mapa completo, com a leitura do conteúdo inventado, `adb backup` e `bugreport`.

## Critérios

| ID | Critério | Limite | Tipo |
|---|---|---|---|
| C1 | Emparelhar: sem autorização no telemóvel nada se lê; recusada, dá um erro claro; aceite, volta a ligar sem perguntar | 100% | Eliminatório |
| C2 | Listar uma pasta com 10 000 ficheiros, com nomes acentuados, espaços e emojis | Igual ao que se lá pôs; o que não se conseguir ler gera um aviso, e omissão silenciosa reprova | Eliminatório |
| C3 | Ler um ficheiro de 5 GiB, maior do que 32 bits | SHA-256 igual ao calculado antes de o copiar para o telemóvel | Eliminatório |
| C4 | `sha256sum` no telemóvel, para comparar com o do computador | Funciona, ou diz-se que não há | Condicional |
| C5 | Tirar o cabo a meio de uma leitura, 10 vezes | 10 em 10 acabam com erro em menos de 10 s, nenhuma dá sucesso, e volta a funcionar sem reiniciar | Eliminatório |
| C6 | Portas à escuta durante uma sessão, vistas pelo sistema operativo | 0, e nenhum processo `adb` | Eliminatório |
| C7 | Memória e débito a ler o ficheiro de 5 GiB | RSS ≤ 128 MiB; ≥ 15 MiB/s na máquina virtual | Condicional |
| C8 | Windows 11: que controlador é preciso, e se o utilizador normal consegue ler depois de ele instalado | Sem administrador depois de instalado; instalável sem rede | Eliminatório |
| C9 | C1 a C5 em 3 fabricantes, e num Windows real | 3 em 3 | Eliminatório para fechar o ADR-016 |
| C10 | Mensagens do telemóvel feitas para enganar: tamanhos falsos, respostas trocadas, caminhos com `..` | Sem bloqueio, sem memória sem limite, sem escrever fora da pasta | Eliminatório |

## Mapa do que se consegue copiar

Para cada linha: consegue-se, em parte, ou não, com a versão do Android e o comando que o mostrou. Sem prova fica `UNKNOWN`.

| Dado | O que se experimenta |
|---|---|
| SMS, MMS, chamadas e contactos | Os fornecedores de conteúdo do Android, só com a contagem |
| Imagens, vídeos e áudio | Armazenamento partilhado |
| WhatsApp: ficheiros recebidos e cópias cifradas `crypt14`/`crypt15` | `Android/media/com.whatsapp` |
| WhatsApp: a chave dessas cópias, e a base em claro | Pasta privada da aplicação; espera-se recusa |
| Bases de SMS e de chamadas, de onde se recuperam os apagados | Pasta privada do sistema; espera-se recusa |
| `adb backup` e `bugreport` | O que ainda trazem nesta versão |

## Regra de decisão

- **Aprovado:** todos os eliminatórios passam e, no máximo, um condicional falha com correção identificada.
- **Aprovado com pendentes:** nada falhou, mas há critérios por executar. O ADR-016 continua condicionado. É o melhor resultado possível só com o A51.
- **Reprovado:** um eliminatório falha. Passa-se à alternativa do ADR-016, o `adb` oficial com exceção documentada à regra das portas, que é Xavier quem aceita.
