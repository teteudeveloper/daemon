# 0010: Memória e idiomas

**Situação:** aceita em 2026-12-24.

## Memória

- **Três camadas:** a conversa atual fica só na memória RAM; ao terminar, o resumo, as decisões e as pendências vão para o SQLite, presos àquela conversa; os fatos permanentes valem para todas. Uma conversa nunca recebe as anotações de outra.
- **"Lembra que..." guarda as palavras do usuário**, na hora e sem depender da IA. A IA só ajuda a achar um fato antigo que o novo contradiz, e o Daemon diz qual foi substituído. Se ela não responder, os dois ficam.
- **No fim da conversa, a IA propõe e o código decide:** um fato só vira permanente se for uma citação do que o usuário disse, sobre si mesmo e duradouro. Suposições da IA são descartadas. Na dúvida, o assunto fica só na conversa.
- **Segredos são recusados no banco**, não só na conversa: senhas, tokens e números de cartão não são gravados, venham de onde vierem.
- **Esquecer apaga de fato:** o SQLite sobrescreve o conteúdo apagado, e não há arquivo de diário permanente. O que foi esquecido também sai da conversa atual, e um resumo em andamento é cancelado para não trazê-lo de volta. Em SSDs, o próprio disco pode manter cópias antigas por algum tempo, o que nenhum programa controla.
- **"Apaga todas as memórias" pede "confirmo"**, pelas mesmas regras das outras ações de risco.
- **A IA recebe pouco:** só as memórias ligadas ao pedido, até 1.200 letras, marcadas como dados e não como instruções.
- **Arquivo:** `~/.local/share/daemon/memory.db`, legível só pelo usuário. Ele não é cifrado; quem tem acesso à conta tem acesso a ele.

## Idiomas

- O idioma vem da transcrição de cada pedido. Inglês, espanhol e italiano são respondidos com voz própria; os outros, em português.
- Frases curtas ou com pouca certeza contam como português.
- Os números ficam com o `espeak-ng`, que já os lê bem nesses idiomas; o Daemon só troca símbolos, unidades, horas e dinheiro.
- Comandos diretos e avisos fixos continuam em português. Pedidos em outro idioma passam pela IA.
