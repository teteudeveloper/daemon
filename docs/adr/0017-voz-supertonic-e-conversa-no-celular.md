# 0017: Voz Supertonic e conversa contínua no celular

**Situação:** aceita em 2026-12-25, a pedido do usuário. Muda a voz da [decisão 0016](0016-outros-aparelhos-e-voz-feminina.md).

## Voz

- **Supertonic 3 no lugar do Kokoro**, que soava robótico em português. Também roda só no computador, sobre ONNX, e uma única voz fala todos os idiomas. A licença é OpenRAIL.
- **F2 é a padrão:** nas medidas, é a mais aguda e a de melodia mais variada entre as cinco femininas.
- **6 passos de refinamento:** com 8 a voz melhora pouco e demora mais.
- **Frases curtas são lidas juntas**, para não soar como uma lista.
- **O Kokoro continua disponível.** A voz de pt-BR decide qual dos dois é carregado.

## Aviso de segurança

- **O computador tem a sua própria autoridade certificadora.** O aparelho que a instala uma vez não mostra mais avisos.
- **Ela só vale para redes privadas** (`nameConstraints`): mesmo que a chave fosse roubada, não serviria para imitar um site.
- **O certificado acompanha o endereço** do computador, sem precisar instalar nada de novo.
- **Alternativa não usada:** um domínio com certificado público não exigiria instalar nada, mas depende de acesso ao DNS do usuário.

## Conversa

- **O microfone do celular fica aberto** até ser desligado no botão ou a página sair da tela. Desligá-lo não corta a resposta.
- **Falar por cima interrompe:** a voz abaixa ao primeiro som e para após 0,3 segundo de fala. O que volta do alto-falante é estimado e descontado.
- **Se a resposta ainda não tinha começado**, o que foi dito completa o pedido anterior.
- **No iPhone, a sessão de áudio é declarada.** Sem isso, a chave de silencioso cala a página.

## Fatos

- Perguntas sobre lugares, pessoas e história também são pesquisadas antes de consultar a IA, que errava com confiança.
