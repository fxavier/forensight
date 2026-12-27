# Spike 002 — resultados

**Estado em 2026-12-27: aprovado com pendentes.** Com o A51 nada falhou, em macOS e num Windows 11 em máquina virtual. Faltam o corte do cabo (C5) em Windows e o C9: mais dois fabricantes e um Windows real. O ADR-016 continua condicionado.

## Resumo

Com o cliente do produto e o Samsung Galaxy A51 (SM-A515F, Android 13). O programa de Windows é o do commit `f5e68ab`, compilado na CI. Os de macOS compilaram-se à mão, antes e depois desse commit, com a mesma correção da lista; do C5 em diante só mudou a mensagem que pede o corte.

| ID | Resultado | Prova |
|---|---|---|
| C1 | Passa | Sem resposta no ecrã: `NotAuthorised` ao fim de 2 minutos, nada lido. Pediu-se a quem estava ao pé que cancelasse, e deu `NotAuthorised`; o programa dá o mesmo erro a quem recusa e a quem não responde. Aceite com «Permitir sempre»: as ligações seguintes demoram 0,2 a 0,5 s, sem perguntar, em macOS e em Windows |
| C2 | Passa | 10 000 encontrados, 0 em falta, 0 a mais, em macOS e em Windows. Na lista completa há mais 27 280 a 27 286 entradas do telefone, 310 delas com o motivo de não se lerem; 28 a 49 s |
| C3 | Passa | 5 368 709 120 bytes, SHA-256 igual, em macOS e em Windows |
| C4 | Passa | `sha256sum` existe no telefone. O produto não o usa: calcula o resumo no computador, sobre o que recebe |
| C5 | Passa, em macOS | 10 cortes em 10 acabaram em erro, notado até 0,1 s depois dos últimos bytes, e voltou a ligar sem reiniciar. Foram 9 numa execução e 1 noutra (desvio 3). Em Windows não se fez |
| C6 | Passa | Durante a leitura dos 5 GiB: 0 portas e nenhum `adb`. Em macOS viram-se todos os sockets, em 34 amostras; em Windows as portas TCP à escuta |
| C7 | Passa | macOS: 32,1 MiB/s e 15,5 MB. Windows 11 em máquina virtual: 28,0 MiB/s e 18,4 MiB |
| C8 | Passa na máquina virtual | Windows 11 (10.0.26100) sem rede: o WinUSB, que já vem com o sistema, ficou na interface ADB sem se instalar nada. Lido por um processo sem administrador |
| C9 | Por executar | Faltam dois fabricantes e um Windows real |
| C10 | Passa | 100 000 conversas com um telefone falso que troca, corta, acrescenta e repete blocos, em metade delas sem as somas que os apanhavam: nenhum bloqueio nem erro interno, e 10 MiB de memória no máximo. Tamanhos acima do teto e quem nunca se cala são recusados. Um nome com `/`, como `../../fora`, é recusado noutro teste, e o programa não escreve ficheiros do telefone. `FUZZ_ADB=100000 cargo test --release -p provider-android --test phone` |

## Defeitos do produto que só o telefone verdadeiro mostrou

Os dois estão corrigidos, com um teste que falha sem a correção.

1. **A lista parava na primeira pasta recusada.** Depois de recusar um pedido (`FAIL`), o telefone fecha o canal do serviço de ficheiros. O cliente ainda o usava para o pedido seguinte e dava a ligação por perdida: nenhuma extração deste telefone chegava ao fim. O telefone falso não o fechava; agora fecha.
2. **A lista de aplicações era recusada.** Neste telefone, com um segundo utilizador ou perfil (o 10), o Android recusou `pm list packages` para todos. Pede-se agora só a do utilizador principal. **O que está no outro perfil não se extrai**, e o produto passou a dizê-lo (#91): este telefone responde que tem um além do principal.

## Mapa do que se consegue copiar

Samsung Galaxy A51 (SM-A515F), Android 13, correções de 2023-08-01, em macOS, com o programa do commit `85bfb55`. Só se contou.

| Dado | Resultado | Prova |
|---|---|---|
| SMS | Consegue-se | `content query --uri content://sms`: há registos, sem erros |
| MMS | `UNKNOWN` | A pergunta é aceite, mas este telefone não tem nenhum |
| Chamadas | Consegue-se | `content://call_log/calls`: há registos, sem erros |
| Contactos | Consegue-se | `content://com.android.contacts/contacts`: há registos, sem erros |
| Imagens e vídeos | Veem-se | `find /sdcard/DCIM`. Só se leu o ficheiro de teste (C3) |
| WhatsApp: ficheiros recebidos e cópias cifradas | Veem-se | `find /sdcard/Android/media/com.whatsapp` |
| WhatsApp: a chave e a base em claro | Não | `ls` da pasta privada: recusado |
| Bases de SMS e de chamadas, de onde se recuperam os apagados | Não | `ls` das pastas privadas: recusado |
| `adb backup` e `bugreport` | `UNKNOWN` | Não se fazem num telefone com dados pessoais |

Com o cliente do produto, em macOS e em Windows, as perguntas de SMS, MMS, chamadas, contactos, propriedades e aplicações vêm inteiras, em 0,1 a 6,9 s cada.

**Consequência:** sem root, as mensagens e chamadas já apagadas de um Android não saem por esta via.

## Windows sem controlador

O A51 não precisou de nenhum. Para outros telefones, lido no código da `nusb` 0.2.10 e por ver:

- As interfaces vêm do descritor do telefone, e não do controlador. Um telefone que o Windows não configurou não é encontrado; no `spike ver` deve aparecer com 0 interfaces.
- Se aparece mas a interface ADB não tem o WinUSB, abrir falha como «sem acesso», que tem a sua mensagem no produto.

## Desvios aos critérios

1. **Biblioteca.** Os critérios dizem `adb_client`. Experimentou-se a 4.0.1 e pôs-se de lado: desiste ao fim de 10 segundos à espera de quem aceita no telefone, e traz a `libusb`, que é LGPL. O produto tem um cliente próprio sobre a `nusb` (`crates/providers/android`), e é esse que o programa do spike mede desde 2026-12-27.
2. **Teste do C10.** O telefone falso parava o próprio teste quando o número do canal vinha estragado, e o teste desistia antes de ler o ficheiro, e quase nenhum estrago passava das somas de cada bloco. Corrigiu-se tudo; os casos anteriores a esta data não contam.
3. **C5 em duas execuções.** Na primeira, o décimo corte não chegou a ser feito e o programa acabou em erro, como devia; fez-se depois, com `cabo 1`. A mensagem que pedia o corte dava a entender que já estavam feitos, e mudou.
4. **C8, o utilizador.** A conta é do grupo dos administradores, mas o processo correu sem esses direitos. A resposta a «voltou a perguntar?» foi dada pelo tempo de ligação (0,3 s).
