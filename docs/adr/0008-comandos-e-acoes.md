# 0008: comandos diretos e ações

**Situação:** aceita em 2026-12-24.

- **Alvo exato antes da pergunta:** `Tool::resolve` troca o que foi dito ("o contrato") pelo item encontrado. Risco, confirmação e execução usam esse mesmo resultado. Para arquivos, também se guarda a identidade no disco: se outro arquivo ocupar o lugar depois da pergunta, nada é feito.
- **Na dúvida entre itens, não age:** apagar, mover e renomear recusam quando há mais de um item igualmente parecido. Pastas padrão, como Downloads, e as que contêm pastas protegidas também são recusadas.
- **Regras cobrem a frase inteira:** "não desliga o computador" ou "abre o Chrome e aumenta o volume" não são executados pela metade; ficam para a IA.
- **Registro antes e depois:** cada ação é anotada em `~/.local/share/daemon/audit.jsonl` antes de executar. Se isso falhar, uma ação confirmada não é executada.
- **Sucesso só quando observado:** as ferramentas releem o volume, o estado do player, os processos e o disco. Quando não dá para saber, como ao abrir um arquivo, a resposta diz só que o pedido foi feito.
- **Fechar aplicativos:** os processos são reconhecidos pela unidade do systemd ou por um programa que só aquele aplicativo usa. Assim, fechar um jogo não fecha a Steam.
- **Fica para a etapa 6:** instalar pacotes e executar programas ou scripts avulsos, junto do comando livre e de seus limites.
