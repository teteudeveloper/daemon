# 0001: normalização e aprovação ficam no domínio

**Situação:** aceita em 2026-12-24.

**Contexto:** a especificação coloca `SpeakableText` em `daemon-domain` e o normalizador em `daemon-speech`. Em Rust, um construtor privado não atravessa crates, então a garantia não existiria. Além disso, `Tool::execute` recebia argumentos soltos, e qualquer código poderia chamá-lo sem confirmação.

**Decisão:** a normalização, que é lógica pura, fica em `daemon-domain`. `Tool::execute` passa a receber `ApprovedAction`, criado só pelo módulo `approval`.

**Consequência:** as duas garantias são verificadas na compilação. A segurança ainda depende de cada ferramenta classificar bem o próprio risco em `assess`.
