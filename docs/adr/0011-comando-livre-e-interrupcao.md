# 0011: Comando livre e interrupção

**Situação:** aceita em 2026-12-24. Encerra as pendências das decisões [0003](0003-ordem-das-etapas.md) e [0008](0008-comandos-e-acoes.md).

## Comando livre

- **Sempre confirmado, e lido por inteiro:** comandos com mais de 160 letras são recusados, porque ninguém os confere de ouvido. Quando há pipes ou redirecionamento, a pergunta diz que usará o interpretador de comandos e explica cada símbolo.
- **Programa e argumentos separados:** se a IA mandar a linha inteira no lugar do programa, ela é separada antes da verificação.
- **Isolamento:** cada comando roda em uma unidade própria do systemd, sem poder virar root (`NoNewPrivileges`), por até 60 segundos, com 1 GB de memória e sem acesso às pastas protegidas. Só os primeiros 3.000 bytes da saída são usados.
- **Lista de bloqueio:** recusa administrador, formatação, escrita em dispositivos, exclusão definitiva (existe a lixeira), mudanças na pasta pessoal inteira e qualquer coisa que envolva o próprio Daemon. É uma camada extra e pode ser contornada; as proteções principais são a confirmação e o isolamento.
- **Scripts do usuário:** os de shell são lidos antes e passam pela mesma lista.

## Pacotes

- Só dos repositórios da distribuição, com o nome exato conferido antes da pergunta. O AUR fica de fora, porque compilar um pacote executa código de terceiros.
- A senha é pedida pelo polkit, na janela do sistema. O Daemon nunca a recebe.
- Pacotes essenciais não são removidos, nem os que outros programas usam.
- Testado com `pacman`. `apt`, `dnf` e `zypper` estão escritos, mas não foram testados em um sistema real.

## Interrupção

- **Cancelamento de eco do PipeWire em um processo próprio**, iniciado quando o Daemon começa a pensar e encerrado 12 segundos depois de falar. A configuração de áudio do usuário não muda, e em repouso não há custo.
- **O nome silencia na hora**, antes de o pedido terminar. "Daemon, para" encerra; "Daemon, que horas são" já é atendido.
- **O volume baixa quando alguém fala por cima**, para que o nome seja entendido. Se não era com ele, volta ao normal.
- **Contra a própria voz:** além do cancelamento, uma frase com o nome é ignorada se as outras palavras forem as que ele está dizendo.
- **Pergunta interrompida não confirma nada.**
- **Ações em andamento não são canceladas**, porque não há como saber se é seguro. A exceção são comandos que só leem.
- **Sem o módulo do PipeWire**, o microfone é ignorado durante a fala, como antes.
