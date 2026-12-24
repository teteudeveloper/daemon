# Arquitetura

O Daemon usa arquitetura hexagonal: o núcleo define contratos e os adaptadores os implementam. A especificação completa está em [INSTRUÇÕES.md](../INSTRUÇÕES.md); as mudanças feitas nela estão em [decisions/](decisions/).

## Crates

| Crate | Papel | Situação |
|---|---|---|
| `daemon-domain` | tipos, estados, aprovação de ações e contratos | pronto para a etapa 1 |
| `daemon-config` | leitura, validação e pastas XDG | pronto para a etapa 1 |
| `daemond` | montagem e ponto de entrada | só inicia, registra e encerra |
| `daemon-speech` | voz e transcrição | etapa 1 |
| `daemon-audio` | captura, reprodução e VAD | etapas 1 e 2 |
| `daemon-actions` | ferramentas e auditoria | etapa 3 |
| `daemon-brain` | comandos diretos e IA | etapas 3 e 4 |
| `daemon-memory` | conversas e memória permanente | etapa 5 |
| `daemon-ipc`, `daemon-orb` | indicador visual | etapa 7 |

Cada crate é criado quando tiver conteúdo real. `daemon-domain` não depende de nenhum outro crate do projeto; os adaptadores dependem dele e nunca uns dos outros; só `daemond` conhece todos.

## Garantias dadas pelo compilador

- **Voz:** o sintetizador só recebe `SpeakableText`, que só `text::normalize` cria. O que não pode ser lido em voz alta é recusado.
- **Ações:** `Tool::execute` exige um `ApprovedAction`, que só o módulo `approval` cria. Ele vale para uma ferramenta, com aqueles argumentos, uma única vez.

```
evaluate ─┬─ livre ─────► ApprovedAction ─► Tool::execute
          ├─ confirmar ─► PendingAction ─► (fim da pergunta) ─► AwaitingAction ─► "confirmo" ─► ApprovedAction
          └─ proibida ──► recusa
```

## Configuração

O arquivo do usuário é aplicado sobre [config/daemon.toml](../config/daemon.toml), a única fonte dos valores padrão, embutida no binário. Campos desconhecidos são recusados e os valores inválidos são listados juntos.

## Privacidade nos logs

`Transcript` e `AudioClip` não mostram o conteúdo ao serem formatados para log.

## Desenvolvimento

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p daemond -- check-config
```
