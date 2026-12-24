# 0007: escuta

**Situação:** aceita em 2026-12-24.

- **Duas checagens do nome:** o modelo pequeno ouve só o começo da fala. Se achar o nome, o modelo principal transcreve tudo e precisa confirmá-lo, com mais tolerância na grafia. Isso reduz os acionamentos por engano.
- **Modelo pequeno na CPU, principal na GPU:** o pequeno analisa toda fala do ambiente e manteria a placa de vídeo sempre acordada.
- **Vulkan em vez de CUDA:** funciona com o driver já instalado e dispensa vários GB de ferramentas da NVIDIA.
- **Fala rejeitada é apagada na hora:** o detector ignora o resto até a próxima pausa, sem guardar áudio nem registrar a transcrição.
- **Continuação limitada:** após três pedidos seguidos sem o nome, ele volta a ser exigido. Sem isso, uma TV ligada poderia manter a conversa sozinha.
- **Respostas iniciadas no prazo valem:** se o usuário começou a falar antes dos 8 segundos, o Daemon espera a frase terminar.
- **Pergunta repetida uma vez:** palavras curtas como "confirmo" às vezes são mal transcritas. Em vez de aceitar palavras parecidas ou induzir o modelo a ouvi-la, o Daemon pergunta de novo, uma única vez por ação.
- **Não escuta enquanto fala:** até a etapa 6, o microfone é ignorado durante as respostas, para o Daemon não ouvir a si mesmo.
- **Nome novo sem variações:** ao trocar o nome por voz, as grafias alternativas antigas são apagadas. Se o novo nome não for bem reconhecido, basta acrescentar variações em `aliases`.
- **Correção no Whisper:** a versão usada tem um erro que o `glslc` atual recusa. O script em `tools/vulkan/bin/glslc` contorna o problema e deve ser removido quando a biblioteca for corrigida.
