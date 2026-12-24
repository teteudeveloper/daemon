# Daemon

Assistente pessoal por voz para Linux. Ele ouve, entende, age e responde no próprio computador: áudio, transcrições e memórias não saem dele.

## Instalar

No Arch e derivados:

```
sudo pacman -S --needed rustup espeak-ng cmake clang pkgconf curl vulkan-headers vulkan-icd-loader spirv-headers shaderc pipewire-audio wireplumber glib2 libnotify xdg-utils ollama-cuda
rustup default stable
sudo systemctl enable --now ollama
./scripts/install.sh
```

Sem placa da NVIDIA, use o pacote `ollama` no lugar de `ollama-cuda`.

O instalador não usa `sudo`: compila, baixa os modelos (cerca de 1 GB de voz e 2,5 GB da IA) e instala tudo na sua pasta pessoal. Execute-o de novo para atualizar.

Depois disso, o Daemon inicia com a sessão gráfica. Procure "Daemon" no menu de aplicativos para abri-lo; o mesmo ícone tem as opções de parar de ouvir, voltar a ouvir e encerrar.

## Usar

Chame pelo nome e faça o pedido:

- "Daemon, que horas são?"
- "Daemon, abre o Spotify."
- "Daemon, acha o PDF mais recente e abre."
- "Daemon, lembra que a reunião é na quinta."
- "Daemon, seu nome agora é Jarvis."
- "Daemon, para." interrompe a resposta.
- "Daemon, para de ouvir." solta o microfone.

Ações arriscadas só acontecem depois que você diz "confirmo".

## Indicador

Dois olhos aparecem em um canto da tela enquanto ele trabalha:

| Aparência | Significado |
|---|---|
| ausentes | em repouso, esperando o nome |
| azuis, abertos | ouvindo você |
| brancos, semicerrados | pensando ou executando |
| cianos | falando |
| âmbar | esperando o seu "confirmo" |
| vermelhos, por um instante | algo falhou |
| cinza, fechados | microfone desligado; clique neles para ligar |

## Configurar

Crie `~/.config/daemon/daemon.toml` só com o que quiser mudar em relação a [config/daemon.toml](config/daemon.toml). Depois:

```
daemond check-config
systemctl --user restart daemond
```

Se o comando não for encontrado, use `~/.local/bin/daemond`.

## Quando algo não funciona

- Registros: `journalctl --user -u daemond -e`. Eles não incluem o que você disse.
- Ações executadas: `~/.local/share/daemon/audit.jsonl`.
- Depois de cinco falhas em dois minutos, o serviço para de tentar. Abra-o pelo menu para tentar de novo.

## Remover

```
./scripts/uninstall.sh
```

Ele pergunta se deve apagar também as memórias, os modelos e a configuração; `--purge` apaga sem perguntar. O Ollama e o modelo da IA ficam: `ollama rm qwen3:4b-instruct` remove o modelo.

## Desenvolver

Veja a [arquitetura](docs/architecture.md) e as [decisões](docs/decisions/).
