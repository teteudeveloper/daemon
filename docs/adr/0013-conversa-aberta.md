# 0013: Conversa aberta e perfil

**Situação:** aceita em 2026-12-24, a pedido do usuário. O clique durante uma resposta mudou na [decisão 0014](0014-pausas-e-conversa-simultanea.md). Muda a exigência do nome e o indicador da [decisão 0012](0012-indicador-e-instalacao.md).

## Conversa aberta

- **O nome deixa de ser exigido** (`wake.name_required = false`). Com o microfone ligado, tudo o que é dito é tratado como pedido.
- **Custo aceito:** televisão, chamadas e outras pessoas também podem ser atendidas. Não há reconhecimento de quem fala. A resposta para isso é desligar o microfone, a um clique, ou voltar a exigir o nome.
- **Ruídos são descartados:** interjeições soltas e frases que o transcritor inventa sobre ruído, como créditos de legenda.
- **Para interromper uma resposta** basta dizer "para" ou falar pelo menos três palavras. Reações curtas, como "aham", não interrompem.
- **Ações arriscadas** continuam exigindo "confirmo".

## Indicador e microfone

- Os olhos ficam na tela enquanto o Daemon estiver aberto, e somem quando ele é encerrado. Em repouso só piscam, para quase não gastar processador.
- Clicar neles liga ou desliga o microfone, mesmo no meio de uma resposta. O botão direito encerra.
- O microfone desligado continua desligado depois de reiniciar o computador. Abrir o aplicativo pelo menu o liga.

## Jeito de falar

- Ele se apresenta como o assistente pessoal do usuário, só quando perguntam.
- Ao abrir, só cumprimenta. Ligar o microfone não diz nada. O tratamento é usado de vez em quando.

## Perfil e computador

- `~/.config/daemon/profile.md` tem o que o usuário quer que ele saiba sobre si. É texto livre, lido ao iniciar, e nunca sai do computador.
- O modelo do computador, as peças e os programas instalados são lidos do sistema ao iniciar.
- Os nomes dos programas e os termos de `stt.vocabulary` ajudam o transcritor a reconhecê-los.
- Se um aplicativo não é encontrado pelo nome ouvido, a IA local tenta descobrir qual era.
