# Spike 002 — resultados

**Estado em 2026-12-27: por decidir.** Nenhum critério falhou, mas a maior parte está por executar com um telefone verdadeiro. O ADR-016 continua condicionado.

## Resumo

| ID | Resultado | Prova |
|---|---|---|
| C1 | Em parte | Com a `adb_client`, no A51 e em macOS: ligou depois de aceite, e sem resposta no ecrã nada se leu. Não ficou provado que volte a ligar sem perguntar, nem se experimentou recusar. Por repetir com o cliente do produto |
| C2 | Por executar | Os 10 000 ficheiros estão no A51. A única tentativa parou na autorização |
| C3 | Por executar | O ficheiro de 5 GiB está no A51. A única tentativa parou na autorização |
| C4 | Passa no A51 | `sha256sum` existe no telefone. O produto não o usa: calcula o resumo no computador, sobre o que recebe |
| C5 | Por executar | Só com um telefone falso, nos testes de `provider-android` |
| C6 | Por executar | 0 portas TCP e nenhum `adb`, mas numa sessão que parou na autorização: não conta |
| C7 | Por executar | |
| C8 | Por executar | Ver «O que já se sabe do Windows» |
| C9 | Por executar | Faltam dois fabricantes e um Windows real |
| C10 | Passa | 100 000 conversas com um telefone falso que troca, corta, acrescenta e repete blocos, em metade delas sem as somas que os apanhavam: nenhum bloqueio nem erro interno, e 10 MiB de memória no máximo. Tamanhos acima do teto e quem nunca se cala são recusados. Um nome com `/`, como `../../fora`, é recusado noutro teste, e o programa não escreve ficheiros do telefone. `FUZZ_ADB=100000 cargo test --release -p provider-android --test phone` |

## Mapa do que se consegue copiar

Samsung Galaxy A51 (SM-A515F), Android 13, correções de 2023-08-01, em macOS, com o programa do commit `85bfb55`. Só se contou.

| Dado | Resultado | Prova |
|---|---|---|
| SMS | Consegue-se | `content query --uri content://sms`: há registos, sem erros |
| MMS | `UNKNOWN` | A pergunta é aceite, mas este telefone não tem nenhum |
| Chamadas | Consegue-se | `content://call_log/calls`: há registos, sem erros |
| Contactos | Consegue-se | `content://com.android.contacts/contacts`: há registos, sem erros |
| Imagens e vídeos | Veem-se | `find /sdcard/DCIM`. A leitura de um ficheiro é o C3 |
| WhatsApp: ficheiros recebidos e cópias cifradas | Veem-se | `find /sdcard/Android/media/com.whatsapp` |
| WhatsApp: a chave e a base em claro | Não | `ls` da pasta privada: recusado |
| Bases de SMS e de chamadas, de onde se recuperam os apagados | Não | `ls` das pastas privadas: recusado |
| `adb backup` e `bugreport` | `UNKNOWN` | Não se fazem num telefone com dados pessoais |

**Consequência:** sem root, as mensagens e chamadas já apagadas de um Android não saem por esta via.

## O que já se sabe do Windows

Lido no código da `nusb` 0.2.10; falta vê-lo com um telefone (C8).

- As interfaces vêm do descritor do telefone, e não do controlador. Um telefone que só se apresente com a interface ADB é encontrado, ao contrário do que a revisão do #84 receava.
- Um telefone que o Windows não configurou, por não ter nenhum controlador, não é encontrado; no `spike ver` deve aparecer com 0 interfaces. A mensagem do produto para «não se encontrou» já fala do controlador.
- Se aparece mas a interface ADB não tem o controlador WinUSB, abrir falha como «sem acesso», que também tem a sua mensagem.

## Desvios aos critérios

1. **Biblioteca.** Os critérios dizem `adb_client`. Experimentou-se a 4.0.1 e pôs-se de lado: desiste ao fim de 10 segundos à espera de quem aceita no telefone, e traz a `libusb`, que é LGPL. O produto tem um cliente próprio sobre a `nusb` (`crates/providers/android`), e é esse que o programa do spike mede desde 2026-12-27.
2. **Teste do C10.** O telefone falso parava o próprio teste quando o número do canal vinha estragado, e o teste desistia antes de ler o ficheiro, e quase nenhum estrago passava das somas de cada bloco. Corrigiu-se tudo; os casos anteriores a esta data não contam.
