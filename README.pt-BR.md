# Daemon

Assistente pessoal por voz para Linux que ouve, entende, age e responde no seu próprio computador. Escrito em Rust.

[English](README.md)

> **Situação: experimental.** O Daemon é desenvolvido e testado em uma única máquina (CachyOS, COSMIC, NVIDIA RTX 3050).

## Destaques

- **Local por princípio.** Transcrição, IA e voz rodam no seu computador. Áudio, transcrições e memórias não saem dele, a não ser para os aparelhos que você conectar.
- **Conversa natural.** Percebe pelas palavras se você terminou, junta o que você acrescenta antes da resposta e para quando você fala por cima.
- **Age no sistema.** Aplicativos, arquivos, volume, música, energia, pacotes e comandos.
- **Pergunta antes do que é arriscado.** A IA só propõe. Ações arriscadas exigem o seu "confirmo", e tudo fica registrado.
- **Lembra do que você pedir**, e esquece de verdade quando você mandar.
- **Funciona pelo celular**, em uma página criptografada na sua rede local.
- **Aceita plugins**: um arquivo pequeno que descreve um comando.
- **Pesquisa na internet** quando é preciso. Só a pergunta sai do computador.

## Instalar

No Arch e derivados:

```sh
sudo pacman -S --needed rustup espeak-ng cmake clang pkgconf curl vulkan-headers vulkan-icd-loader spirv-headers shaderc pipewire-audio wireplumber glib2 libnotify xdg-utils ollama-cuda
rustup default stable
sudo systemctl enable --now ollama

git clone https://github.com/teteudeveloper/daemon.git
cd daemon
./scripts/install.sh
```

Sem placa da NVIDIA, use o pacote `ollama` no lugar de `ollama-cuda`. Sem nenhuma placa de vídeo dedicada, instale com `./scripts/install.sh --light`, que escolhe modelos menores. Eles respondem mais rápido no processador, mas erram mais.

O instalador não usa `sudo`: compila, baixa os modelos (cerca de 1,8 GB de voz e 3,4 GB da IA) e instala tudo na sua pasta pessoal. Execute-o de novo para atualizar. Depois, procure **Daemon** no menu de aplicativos.

## Usar

Com o microfone ligado, é só falar:

- "Que horas são?"
- "Abre o Spotify."
- "Acha o PDF mais recente e abre."
- "Lembra que a reunião é na quinta."
- "Me lembra de ligar para a Ana às 15h."
- "Coloca um timer de 10 minutos."
- "O que eu tenho amanhã?"
- "Para." interrompe a resposta.
- "Desliga o microfone."
- "Pode encerrar." fecha o Daemon.

Diga "aprende a minha voz" e fale por uns quinze segundos para ele ignorar as outras pessoas. É um filtro, não uma senha.

Tudo o que é dito com o microfone ligado vira pedido. Para desligá-lo, clique nos olhos na tela. Para ele só atender pelo nome:

```sh
daemond set wake.name_required true
systemctl --user restart daemond
```

Se o comando não for encontrado, use `~/.local/bin/daemond`.

## Personalizar

```sh
daemond set assistant.address_user_as "senhora Ana"
daemond set assistant.name Jarvis
```

Escreva em `~/.config/daemon/profile.md` o que ele deve saber sobre você, sem senhas. A [referência de configuração](docs/configuration.md) lista todas as opções.

## Remover

```sh
./scripts/uninstall.sh
```

## Mais

- [Guia de uso](docs/user-guide.md): celular, indicador e solução de problemas
- [Arquitetura](docs/architecture.md)
- [Como contribuir](CONTRIBUTING.md)
- [Segurança](SECURITY.md)

## Licença

[MIT](LICENSE-MIT) ou [Apache 2.0](LICENSE-APACHE), à sua escolha. Os modelos têm [termos próprios](docs/third-party.md).
