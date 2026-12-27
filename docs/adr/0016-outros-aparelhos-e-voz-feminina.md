# 0016: Outros aparelhos e voz feminina

**Situação:** aceita em 2026-12-25, a pedido do usuário. Muda a regra de que ninguém fala com o Daemon pela rede.

## Outros aparelhos

- **Uma página, e não um aplicativo:** funciona em qualquer celular ou computador, sem instalar nada.
- **Desligado por padrão.** Quem entra controla o computador, então o usuário liga em `[remote]`.
- **Só a rede local:** endereços da internet são recusados, assim como pedidos feitos por outros sites (cabeçalho próprio, conferência do `Host` e cookie `SameSite=Strict`).
- **Conexão criptografada:** o navegador só libera o microfone com HTTPS. O certificado é feito no próprio computador, então o navegador pede para aceitá-lo na primeira vez.
- **Conectar exige estar no computador.** O código aparece na tela dele, vale 5 minutos, serve uma vez e morre após 5 erros. O usuário recebe uma notificação de cada aparelho novo.
- **A chave de cada aparelho** fica em um cookie que a página não lê; o computador guarda só o resumo criptográfico dela.
- **A resposta toca em quem perguntou.** Enquanto isso, o microfone do computador é ignorado.
- **"Confirmo" continua obrigatório**, e só vale vindo de onde a pergunta foi feita. Pela rede, o prazo tem 7 segundos a mais.
- **Um pedido de cada vez.** O áudio enviado não é gravado.

## Voz

- **`pf_dora` é a única voz feminina em português do Kokoro.** O ajuste `tts.pitch` a deixa mais fina: a fala é gerada mais devagar e tocada mais rápido na mesma proporção, sem processar o áudio pronto.
- **A fala segue a voz:** com uma voz feminina, ela diz "sou a assistente".
- **Menos gírias nas instruções.** Pedir interjeições fazia a IA, que é pequena, dizer frases sem sentido.
