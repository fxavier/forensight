"""Frases inventadas, em português de Moçambique. Nenhuma pessoa, número ou empresa é real.

Cada lista divide-se em duas metades: a afinação usa as posições pares e a avaliação as ímpares, para
que nenhuma frase apareça nos dois conjuntos. Os rótulos fixos ("Subtotal", "Página 1") repetem-se.
"""

CONVERSA = [
    "Olá, já chegaste a casa?", "Não te esqueças do pão e do açúcar.",
    "Amanhã às {h} estou aí, está bem?", "A reunião ficou para terça-feira às {h}.",
    "O João disse que não vem.", "A Conceição já pagou a prestação.",
    "Manda-me a localização, por favor.", "Está a chover muito em {l}.",
    "Quanto custa a viagem até {l}?", "Já falei com o mecânico, são {v} MT.",
    "Obrigado pela atenção, até amanhã!", "Não consigo ouvir o áudio, escreve.",
    "Transferi {v} MT para a tua conta.", "Recebeste a transferência de {v} MT?",
    "A avó está melhor, graças a Deus.", "O avô vai ao médico na próxima semana.",
    "Preciso da tua opinião sobre o orçamento.", "Vou enviar as fotografias à noite.",
    "Ninguém atende o telefone lá em casa.", "Liga-me quando saíres do serviço.",
    "Então fica combinado: sábado, {h}, à porta do mercado.", "Perdi o cartão, vou tratar de outro.",
    "É urgente! Responde assim que puderes.", "A chave está debaixo do tapete.",
    "Já comprei os bilhetes para {l}.", "O autocarro só parte às {h}.",
    "Quem é que vai buscar as crianças à escola?", "Fala com a Inês, ela sabe onde é.",
    "O número novo é {t}.", "Guarda este contacto: {t}.",
    "Não há luz desde ontem.", "Faltou a água outra vez no bairro.",
    "Traz também feijão, arroz e óleo.", "O preço subiu, agora são {v} MT.",
    "Ok, sem problema.", "Está bem, irmão.",
    "Depois explico-te tudo com calma.", "Fizeste muito bem, parabéns!",
    "Vamos à praia no domingo?", "Só se não houver trânsito na ponte.",
]
PESSOAS = ["João Mucavele", "Conceição Sitoe", "Inês Machava", "André Nhantumbo", "Lúcia Cossa", "Tomás Bila",
           "Mãe", "Família Guambe", "Júlio Macuácua", "Fátima Abdul", "Turma de Inglês", "António Chissano",
           "Oficina São José", "Célia Matusse", "Sr. Magalhães", "Trabalho – avisos"]
LUGARES = ["Maputo", "Inhambane", "Quelimane", "Chókwè", "Xai-Xai", "Lichinga", "Nampula", "Vilankulo", "Matola",
           "Moçambique", "Mocímboa da Praia", "Ressano Garcia"]
DEFINICOES = [
    ("Rede e Internet", "Wi-Fi, rede móvel, ponto de acesso"), ("Dispositivos ligados", "Bluetooth, emparelhamento"),
    ("Aplicações", "Permissões, aplicações predefinidas"), ("Notificações", "Histórico, conversas"),
    ("Bateria", "{p}% – cerca de 9 h restantes"), ("Armazenamento", "{p}% utilizado, 41,3 GB disponíveis"),
    ("Som e vibração", "Volume, não incomodar"), ("Ecrã", "Tema escuro, tamanho da letra, brilho"),
    ("Imagem de fundo e estilo", "Cores, ícones com tema"), ("Acessibilidade", "Ecrã, interação, áudio"),
    ("Segurança e privacidade", "Bloqueio de ecrã, impressão digital"), ("Localização", "Ligada – 7 aplicações têm acesso"),
    ("Palavras-passe e contas", "Sincronização automática"), ("Sistema", "Idiomas, gestos, data e cópia de segurança"),
    ("Atualização do sistema", "Última verificação às {h}"), ("Acerca do telemóvel", "Versão, número de série"),
]
MOVIMENTOS = ["Transferência para {n}", "Pagamento de energia", "Recebido de {n}", "Compra de crédito", "Levantamento no agente",
              "Mensalidade da escola", "Depósito em numerário", "Subscrição de televisão", "Comissão de operação",
              "Devolução de {n}", "Pagamento de água", "Pacote de dados móveis"]
ARTIGOS = ["Pão de forma", "Açúcar 1 kg", "Óleo alimentar 1 L", "Feijão manteiga", "Leite em pó 400 g", "Sabão azul",
           "Maçã importada", "Café solúvel", "Água s/ gás 1,5 L", "Limão kg", "Atum em lata", "Farinha de milho",
           "Lâmpada LED 9 W", "Pilhas alcalinas", "Camarão congelado", "Amêndoa caju", "Iogurte de baunilha",
           "Detergente loiça", "Piripíri moído", "Chá preto 25 un", "Ovos dúzia", "Arroz agulha 5 kg",
           "Coração de alface", "Salsichas"]
LOJAS = ["Mercearia Boa Esperança", "Farmácia Avenida", "Supermercado Baía Azul", "Papelaria Três Irmãos",
         "Talho São Miguel", "Padaria Pão Quente", "Estação de Serviço Norte", "Ferragens União"]
RUAS = ["Av. da Independência, 1204", "Rua dos Coqueiros, 37", "Praça da Estação, 5", "Av. Eduardo Mondlane, 880",
        "Rua da Resistência, 96", "Estrada Nacional n.º 1, km 14"]
TITULOS = ["Declaração de responsabilidade", "Ata da reunião ordinária", "Relatório de manutenção",
           "Contrato de arrendamento", "Comunicação aos condóminos", "Informação sobre inscrições",
           "Requerimento de certidão", "Pedido de esclarecimento"]
PROSA = [
    "A presente declaração é válida pelo período de {d} dias a contar da data da sua assinatura.",
    "O arrendatário obriga-se a conservar o imóvel em bom estado e a comunicar qualquer avaria.",
    "Foi lida e aprovada, por unanimidade, a ata da sessão anterior.",
    "A comissão propôs a aquisição de três computadores, no valor de {v} MT.",
    "As inscrições decorrem até às {h} do último dia útil do mês, na secretaria da instituição.",
    "Não são aceites pedidos incompletos nem cópias ilegíveis dos documentos exigidos.",
    "O técnico verificou o quadro elétrico e substituiu dois disjuntores com sinais de sobreaquecimento.",
    "Recomenda-se nova inspeção dentro de {d} dias, sobretudo na ligação à terra.",
    "O pagamento far-se-á por transferência bancária, até ao dia oito de cada mês.",
    "Em caso de atraso, acresce à renda uma indemnização de cinquenta por cento.",
    "A água será cortada na próxima quinta-feira, entre as {h} e o fim da tarde, para reparação da conduta.",
    "Agradecemos a compreensão de todos e pedimos desculpa pelos incómodos causados.",
    "O requerente nasceu em {l} e reside nesta cidade há mais de {d} anos.",
    "Pede, por isso, que lhe seja passada certidão do que constar nos respetivos livros.",
    "Os encargos com a manutenção do elevador são repartidos em função da permilagem de cada fração.",
    "A administração informará os proprietários logo que haja decisão sobre as obras da fachada.",
    "O relatório anexo descreve as condições de segurança do armazém e as correções necessárias.",
    "Ninguém ficou ferido, mas perderam-se algumas caixas com material de escritório.",
    "A formação terá início às {h} e inclui exercícios práticos com avaliação contínua.",
    "Os participantes recebem um certificado, desde que não faltem a mais de duas sessões.",
    "Segundo o documento n.º {t}, a mercadoria saiu de {l} sem qualquer observação.",
    "A diferença entre o peso declarado e o peso real não ultrapassa três quilogramas.",
    "Qualquer alteração a este contrato só é válida se constar de documento assinado por ambas as partes.",
    "Para a resolução de litígios é competente o tribunal da comarca de {l}, com expressa renúncia a outro.",
]
