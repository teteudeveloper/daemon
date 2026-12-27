# 0014: Pausas longas e conversa simultânea

**Situação:** aceita em 2026-12-25, a pedido do usuário. A espera fixa de 3 segundos foi trocada na [decisão 0015](0015-resposta-rapida-e-internet.md). Muda a pausa da [decisão 0007](0007-escuta.md) e o clique no microfone da [decisão 0013](0013-conversa-aberta.md).

## Quando a fala termina

- **São 3 segundos de silêncio**, em `assistant.answer_after_seconds`. Antes era 0,7 segundo, e uma pausa para pensar já virava resposta.
- **Custo aceito:** todo pedido, mesmo curto, espera esse tempo. A meta de 1 segundo por comando deixa de valer.
- **Exceções:** o "confirmo" espera 0,7 segundo, por ser uma palavra só, e "para" cala a resposta logo na primeira pausa.
- **Uma fala pode durar 2 minutos.** Antes era cortada em 28 segundos. Acima de uns 45 segundos, a transcrição demora mais que a espera.

## Ouvir enquanto fala

- O Daemon ouve enquanto pensa e fala, com o eco da própria voz cancelado.
- **Voltar a falar antes de a resposta começar** completa o pedido: as duas partes viram uma só. Se alguma ação já foi feita, ela não é refeita, e a nova fala é um novo pedido.
- **Falar sobre as últimas palavras da resposta** não se perde mais.
- **Não é um modelo de voz para voz.** Os que conversam assim não cabem em 6 GB junto com o resto. As etapas continuam separadas: ouvir, pensar e falar.

## Microfone

- Desligar o microfone só para a captura. O que já foi dito é respondido, e a resposta vai até o fim.
- O que estava sendo dito no momento do clique conta como terminado, menos sobre uma resposta em andamento, que não é interrompida.
- Uma confirmação pendente expira se o microfone não voltar a tempo.
