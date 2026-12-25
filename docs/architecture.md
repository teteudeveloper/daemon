# Arquitetura

O Daemon usa arquitetura hexagonal: o núcleo define contratos e os adaptadores os implementam. A especificação completa está em [INSTRUÇÕES.md](../INSTRUÇÕES.md); as mudanças feitas nela estão em [decisions/](decisions/).

## Crates

| Crate | Papel | Situação |
|---|---|---|
| `daemon-domain` | tipos, estados, contratos, aprovação de ações e normalização de texto | em uso |
| `daemon-config` | configuração, dicionário de pronúncia e pastas XDG | em uso |
| `daemond` | montagem e ponto de entrada | escuta, confirma, executa e responde |
| `daemon-speech` | voz com Supertonic ou Kokoro; transcrição com Whisper | em uso |
| `daemon-web` | página e servidor para outros aparelhos da rede | em uso |
| `daemon-audio` | reprodução, captura e detecção de fala com Silero | em uso |
| `daemon-actions` | ferramentas, comando livre, pacotes e auditoria | em uso |
| `daemon-brain` | comandos diretos e IA | em uso |
| `daemon-memory` | conversas e memória permanente em SQLite | em uso |
| `daemon-ipc` | protocolo do socket local, usado pelo serviço, pelo indicador e pelos comandos | em uso |
| `daemon-orb` | indicador visual, em um processo separado | em uso |

Cada crate é criado quando tiver conteúdo real. `daemon-domain` não depende de nenhum outro crate do projeto; os adaptadores dependem dele e nunca uns dos outros; só `daemond` conhece todos. `daemon-orb` conhece apenas o `daemon-ipc`.

## Garantias dadas pelo compilador

- **Voz:** o sintetizador só recebe `SpeakableText`, que só `Normalizer` cria.
- **Ações:** `Tool::execute` exige um `ApprovedAction`, que só o módulo `approval` cria. Ele vale para uma ferramenta, com aqueles argumentos, uma única vez.

```
resolve ─► evaluate ─┬─ livre ─────► ApprovedAction ─► Tool::execute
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

## Caminho da escuta

```
microfone ─► buffer circular ─► Silero ─► começo da fala ─► Whisper pequeno (CPU) ─┬─ sem o nome ─► apagada
                                                                                   └─ com o nome ─► fala inteira ─► Whisper principal (GPU) ─► pedido
```

- A transcrição começa em uma pausa de 0,2 segundo, e as palavras dizem quanto esperar: pouco para um pedido completo, até `assistant.answer_after_seconds` para uma frase incompleta. As regras estão na [decisão 0015](decisions/0015-resposta-rapida-e-internet.md).
- Por padrão, o nome não é exigido: tudo o que é dito é um pedido, menos ruídos e interjeições. Com `wake.name_required = true`, vale o caminho acima, e só uma continuação ou confirmação dispensa o nome.
- Nada muda nas ações arriscadas: elas continuam exigindo "confirmo". As regras estão na [decisão 0013](decisions/0013-conversa-aberta.md).
- Enquanto o Daemon fala ou pensa, o microfone passa pelo cancelamento de eco do PipeWire, e o nome interrompe a resposta. As regras estão na [decisão 0011](decisions/0011-comando-livre-e-interrupcao.md).
- Sem placa de vídeo dedicada, o modelo principal roda no processador, bem mais devagar.
- `daemond mute` libera o microfone, sem calar uma resposta em andamento, e `daemond unmute` volta a ouvir, por um socket só do usuário. "Para de ouvir" faz o mesmo que `mute`.

## Caminho de um pedido

```
pedido ─► controles do assistente ─► comandos diretos ─► ferramenta ─► registro ─► execução ─► verificação ─► resposta
                                            │
                                            └─ não reconhecido ─► IA local ◄─► ferramentas (mesmas regras) ─► resposta, frase a frase
```

- A IA só propõe. Risco, confirmação e registro são os mesmos dos comandos diretos.
- Sem o Ollama, os comandos diretos continuam funcionando e o Daemon avisa que a IA não respondeu.
- As instruções da IA ficam em [config/prompts/system.md](../config/prompts/system.md) e são embutidas no binário.

- As ferramentas usam `wpctl`, MPRIS, `systemd-logind`, `systemd-run`, `xdg-open` e `gio trash`.
- Comandos livres e scripts rodam isolados, sem root e com limites de tempo, memória e saída.
- Os aplicativos abrem em uma unidade própria e continuam abertos se o Daemon parar.
- Toda ação fica em `~/.local/share/daemon/audit.jsonl`, legível só pelo usuário e sem senhas ou tokens.

## Memória

```
"lembra que..." ─► filtro de segredos ─► SQLite
fim da conversa ─► IA propõe ─► código confere com o que foi dito ─► filtro de segredos ─► SQLite
pedido ─► memórias relacionadas ─► IA local
```

A conversa termina após dez minutos sem uso, com "nova conversa" ou quando o serviço para. As regras estão na [decisão 0010](decisions/0010-memoria-e-idiomas.md).

## Indicador e sessão

```
systemd --user ─► daemond ─► socket local ─► daemon-orb (olhos no canto da tela)
                     ▲
ícone do menu ─► daemond open, mute ou unmute
```

O serviço publica o estado a cada mudança, e o indicador o desenha. Se um dos dois cair, o outro continua e o systemd reinicia o que caiu. As regras estão na [decisão 0012](decisions/0012-indicador-e-instalacao.md), e as instruções de uso, no [README](../README.md).

## Outros aparelhos

`daemon-web` serve a página por HTTPS e entrega cada pedido ao orquestrador por um canal, um de cada vez. Durante o pedido, a saída de áudio é trocada por uma que envia a voz e as legendas ao aparelho, em partes, e o microfone do computador é ignorado. As regras de acesso estão na [decisão 0016](decisions/0016-outros-aparelhos-e-voz-feminina.md).

Para ver a página com um assistente de mentira:

```
cargo run -p daemon-web --example preview -- /tmp/daemon-preview
```

## Configuração

O arquivo do usuário é aplicado sobre [config/daemon.toml](../config/daemon.toml), a única fonte dos valores padrão, embutida no binário. Campos desconhecidos são recusados e os valores inválidos são listados juntos.

## Privacidade nos logs

`Transcript`, `AudioClip` e as memórias não mostram o conteúdo ao serem formatados para log.

## Desenvolvimento

Pacotes no Arch e derivados, e os modelos, baixados para `~/.local/share/daemon/models`:

```
sudo pacman -S --needed rustup espeak-ng cmake clang vulkan-headers vulkan-icd-loader spirv-headers shaderc ollama-cuda
rustup default stable
./scripts/download-models.sh
sudo systemctl enable --now ollama
ollama pull qwen3:4b-instruct
```

Para ouvir a voz (a feature `dev-text` não faz parte do produto):

```
cargo run -p daemond --features dev-text -- voice-test
cargo run -p daemond --features dev-text -- voice-test --voice F2
cargo run -p daemond --features dev-text -- say "São 14:30, senhor Carlos."
```

Para experimentar um pedido sem falar (os que pedem confirmação são só descritos; os outros são executados de verdade):

```
cargo run -p daemond --features dev-text -- try "que horas são"
cargo run -p daemond --features dev-text -- try "acha o PDF mais recente" "agora abre ele"
```

Para ver o que é entendido do microfone, sem gravar nada, ou de arquivos WAV de 16 kHz:

```
cargo run -p daemond --features dev-text -- wake-test
cargo run -p daemond --features dev-text -- hear arquivo.wav
```

Verificações, iguais às da integração contínua:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

O teste de reprodução precisa de um dispositivo de áudio (toca silêncio), e o do isolamento, de uma sessão do systemd. Os dois só rodam a pedido:

```
cargo test -p daemon-audio -- --ignored
cargo test -p daemon-actions -- --ignored
```
