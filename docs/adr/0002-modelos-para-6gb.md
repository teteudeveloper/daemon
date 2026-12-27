# 0002: modelos para uma GPU de 6 GB

**Situação:** aceita em 2026-12-24. O modelo de linguagem foi trocado na [0009](0009-ia-local.md).

**Contexto:** a máquina tem uma RTX 3050 de 6 GB e 7,5 GB de RAM, em boa parte já ocupada. `qwen3:8b` usa cerca de 5 GB só para o modelo, sem contexto nem Whisper.

**Decisão:** o padrão é `qwen3:4b`, com `large-v3-turbo-q5_0` para a transcrição.

**Consequência:** respostas menos elaboradas, em troca de caber na GPU. Com tudo carregado, a placa usa cerca de 4,4 GB. Se faltar VRAM, a fala vai para a CPU.
