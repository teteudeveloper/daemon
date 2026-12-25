# 0015: Resposta rápida e internet

**Situação:** aceita em 2026-12-25, a pedido do usuário. Muda a espera da [decisão 0014](0014-pausas-e-conversa-simultanea.md) e a regra de que nada usa a internet.

## Quando responder

- **As palavras decidem a espera.** A transcrição começa em uma pausa de 0,2 segundo. Perguntas e comandos completos esperam 0,45 segundo de silêncio; frases que poderiam continuar, 0,9; relatos longos, 1,5. Se falta algo, como em "eu queria saber se", vale o limite de 3 segundos.
- **O idioma é conferido em paralelo**, pelo modelo pequeno, enquanto o principal já transcreve em português. Outros idiomas levam mais tempo.
- **A primeira frase longa é falada em duas partes**, cortada na primeira vírgula, para a voz começar antes.

## Não falar por cima

- Nenhuma frase começa enquanto alguém fala, e a que está no ar fica mais baixa.
- Interrompem a resposta: "para", três palavras, ou começar com "espera", "não", "mas" e parecidas.
- "Aham" não interrompe: a voz volta ao normal na pausa seguinte.

## Internet

- **O que depende de algo recente é pesquisado antes** de consultar a IA, que é pequena e responderia de memória. Nos outros casos, ela decide.
- **Fontes:** Google Notícias (RSS), Wikipédia, AwesomeAPI (câmbio), endoflife.date (versões) e Open-Meteo (tempo). Todas aceitam programas, sem conta.
- **Buscadores comuns ficaram de fora:** o DuckDuckGo bloqueia acesso automático, e o Bing devolve resultados sem relação. Por isso, preços de lojas e assuntos muito específicos são o ponto fraco.
- **Só a pergunta sai do computador.** Perguntas com senhas, e-mails ou números longos são recusadas.
- **O que vem da internet é dado.** Depois de ler resultados, a IA não pesquisa de novo e só usa ferramentas se o próprio pedido mandava fazer algo. Os textos não ficam na conversa.

## Lançador do COSMIC

- O lançador escreve "Local - " antes da descrição de tudo o que está instalado na pasta pessoal. A instalação põe no lugar do plugin de aplicativos um filtro que chama o original e tira isso só do Daemon.
