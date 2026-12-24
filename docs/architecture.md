# Arquitetura

O Daemon usa arquitetura hexagonal: o núcleo define contratos e os adaptadores os implementam. A especificação completa está em [INSTRUÇÕES.md](../INSTRUÇÕES.md); as mudanças feitas nela estão em [decisions/](decisions/).

## Crates

| Crate | Papel | Situação |
|---|---|---|
| `daemon-domain` | tipos, estados, contratos, aprovação de ações e normalização de texto | em uso |
| `daemon-config` | configuração, dicionário de pronúncia e pastas XDG | em uso |
| `daemond` | montagem e ponto de entrada | fala textos de teste; o serviço ainda não faz nada |
| `daemon-speech` | voz com Kokoro; transcrição | voz pronta; transcrição na etapa 2 |
| `daemon-audio` | reprodução; captura e VAD | reprodução pronta; captura na etapa 2 |
| `daemon-actions` | ferramentas e auditoria | etapa 3 |
| `daemon-brain` | comandos diretos e IA | etapas 3 e 4 |
| `daemon-memory` | conversas e memória permanente | etapa 5 |
| `daemon-ipc`, `daemon-orb` | indicador visual | etapa 7 |

Cada crate é criado quando tiver conteúdo real. `daemon-domain` não depende de nenhum outro crate do projeto; os adaptadores dependem dele e nunca uns dos outros; só `daemond` conhece todos.

## Garantias dadas pelo compilador

- **Voz:** o sintetizador só recebe `SpeakableText`, que só `Normalizer` cria.
- **Ações:** `Tool::execute` exige um `ApprovedAction`, que só o módulo `approval` cria. Ele vale para uma ferramenta, com aqueles argumentos, uma única vez.

```
evaluate ─┬─ livre ─────► ApprovedAction ─► Tool::execute
          ├─ confirmar ─► PendingAction ─► (fim da pergunta) ─► AwaitingAction ─► "confirmo" ─► ApprovedAction
          └─ proibida ──► recusa
```

## Caminho da fala

```
texto ─► Normalizer ─► frases ─► espeak-ng (fonemas) ─► Kokoro ─► buffer circular ─► alto-falante
```

- As frases são sintetizadas em sequência, e a primeira toca enquanto as outras são geradas.
- O modelo e a reprodução rodam em threads próprias, fora do `tokio`.
- O callback de áudio só lê o buffer circular; não aloca, bloqueia nem registra logs.
- Se o dispositivo de áudio sumir, a fala continua no novo dispositivo padrão. Após 3 segundos sem fala, ele é liberado.

## Configuração

O arquivo do usuário é aplicado sobre [config/daemon.toml](../config/daemon.toml), a única fonte dos valores padrão, embutida no binário. Campos desconhecidos são recusados e os valores inválidos são listados juntos.

## Privacidade nos logs

`Transcript` e `AudioClip` não mostram o conteúdo ao serem formatados para log.

## Desenvolvimento

É preciso ter `rustup`, `espeak-ng` e os modelos, baixados para `~/.local/share/daemon/models`:

```
./scripts/download-models.sh
```

Para ouvir a voz (a feature `dev-text` não faz parte do produto):

```
cargo run -p daemond --features dev-text -- voice-test
cargo run -p daemond --features dev-text -- voice-test --voice pm_santa
cargo run -p daemond --features dev-text -- say "São 14:30, senhor Carlos."
```

Verificações, iguais às da integração contínua:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

O teste de reprodução precisa de um dispositivo de áudio e só roda a pedido. Ele toca silêncio:

```
cargo test -p daemon-audio -- --ignored
```
