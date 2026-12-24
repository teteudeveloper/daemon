# 0009: IA local

**Situação:** aceita em 2026-12-24. Substitui a escolha de modelo da [0002](0002-modelos-para-6gb.md).

- **`qwen3:4b-instruct` no lugar de `qwen3:4b`:** no Ollama, `qwen3:4b` é a variante que sempre raciocina antes de responder, mesmo com `think: false`. Nos mesmos oito pedidos, ela levou de 10 a 13 segundos em cada um, quase sempre sem chegar à resposta. A variante `instruct`, do mesmo tamanho, levou até 1,2 segundo por consulta e escolheu as ferramentas certas.
- **Raciocínio nunca é falado:** se o modelo configurado não souber responder sem raciocinar, o Daemon pede que o raciocínio venha separado e o descarta.
- **Nada sai do computador:** só é aceito um endereço local, sem proxy nem redirecionamento. Modelos que o Ollama executa na nuvem são recusados.
- **Promessa sem ação não é falada:** modelos pequenos às vezes dizem "abri o arquivo" sem chamar a ferramenta. Frases assim são retidas, e o modelo recebe um único aviso para agir ou admitir que não consegue. O mesmo vale para respostas que escondem a falha de uma ferramenta. A verificação usa listas de verbos, então reduz o problema, mas não o elimina.
- **A confirmação continua fora do modelo:** cada chamada passa pelas mesmas regras de risco dos comandos diretos. Depois do "confirmo", o modelo continua o que faltava; se o usuário cancelar, o resto do plano é abandonado.
- **Argumentos conferidos:** os que não seguem o esquema da ferramenta são devolvidos ao modelo uma vez. No segundo erro, o Daemon pede que o usuário reformule.
- **Data nas instruções, hora na ferramenta:** o Ollama reaproveita as instruções já lidas enquanto elas não mudam. Com a hora no texto, tudo seria relido a cada minuto.
- **Conversa só na memória RAM:** o modelo recebe até seis trocas recentes, esquecidas após dez minutos sem uso. A memória permanente está na [0010](0010-memoria-e-idiomas.md).
- **Transcrição durante a pausa:** a fala só termina após 0,7 segundo de silêncio, mas a transcrição começa em 0,3. Se a pessoa continuar, o rascunho é descartado. O nome também é procurado mais cedo, e frases curtas não passam pela detecção de idioma.
