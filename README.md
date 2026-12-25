# Daemon

Assistente pessoal por voz para Linux. Ele ouve, entende, age e responde no próprio computador: áudio e memórias não saem dele, a não ser para os aparelhos que você conectar. Só as pesquisas usam a internet, e levam apenas a pergunta.

## Instalar

No Arch e derivados:

```
sudo pacman -S --needed rustup espeak-ng cmake clang pkgconf curl vulkan-headers vulkan-icd-loader spirv-headers shaderc pipewire-audio wireplumber glib2 libnotify xdg-utils ollama-cuda
rustup default stable
sudo systemctl enable --now ollama
./scripts/install.sh
```

Sem placa da NVIDIA, use o pacote `ollama` no lugar de `ollama-cuda`.

O instalador não usa `sudo`: compila, baixa os modelos (cerca de 1,4 GB de voz e 2,5 GB da IA) e instala tudo na sua pasta pessoal. Execute-o de novo para atualizar.

Depois disso, o Daemon inicia com a sessão gráfica. Procure "Daemon" no menu de aplicativos para abri-lo; o mesmo ícone tem as opções de ligar ou desligar o microfone e de encerrar.

## Usar

Com o microfone ligado, é só falar. Não precisa chamar pelo nome:

- "Que horas são?"
- "Abre o Spotify."
- "Acha o PDF mais recente e abre."
- "Lembra que a reunião é na quinta."
- "Quem é você?"
- "Para." interrompe a resposta.
- "Desliga o microfone."
- "Pode encerrar." fecha o Daemon.

Ele percebe pelas palavras se você terminou. Um pedido completo é respondido logo; uma frase que ficou no ar ("eu queria saber se...") espera até 3 segundos, ajustáveis em `answer_after_seconds`, em `[assistant]`. Se você voltar a falar antes de a resposta começar, ele junta tudo em um pedido só.

Para o que é recente, como notícias, cotações, esportes, versões e previsão do tempo, ele pesquisa sozinho. "Pesquisa sobre..." também funciona. Para desligar, use `enabled = false` em `[web]`.

Como tudo o que é dito vira pedido, desligue o microfone em chamadas ou com a TV ligada. Para ele só atender quando ouvir o nome, use `name_required = true` em `[wake]`.

Ações arriscadas só acontecem depois que você diz "confirmo".

## Falar pelo celular ou por outro computador

Funciona com os aparelhos da mesma rede. Primeiro, ligue o acesso em `~/.config/daemon/daemon.toml` e reinicie com `systemctl --user restart daemond`:

```toml
[remote]
enabled = true
```

Se houver um firewall, libere a porta só para a sua rede. Com o `ufw`, trocando o endereço pelo da sua rede:

```sh
sudo ufw allow from 192.168.0.0/24 to any port 8443 proto tcp
```

Depois, clique com o botão direito no ícone do Daemon e escolha **Conectar outro aparelho** (ou use `daemond connect`). Aponte a câmera do celular para o código. Na primeira vez, o navegador avisa que a conexão não é particular: é o certificado feito pelo seu computador, e pode continuar.

- Para o aviso não voltar, siga a página que aparece depois de conectar: ela instala o certificado do seu computador, uma única vez.
- Toque no orbe para começar e converse normalmente. Para interromper, é só falar por cima ou tocar no orbe.
- O botão do microfone desliga só a escuta: a resposta continua até o fim. Também dá para escrever.
- Ações arriscadas mostram os botões Confirmar e Cancelar.
- `daemond devices` lista os aparelhos, e `daemond disconnect` desconecta todos.

Quem tem um aparelho conectado controla o computador. Só conecte os seus, e não use em redes públicas.

## Indicador

Dois olhos ficam em um canto da tela enquanto o Daemon estiver aberto.

- **Clique:** liga ou desliga o microfone. Uma resposta em andamento continua até o fim; para calá-la, diga "para".
- **Botão direito:** encerra o Daemon.

| Aparência | Significado |
|---|---|
| azul-acinzentados | esperando você falar |
| azuis, abertos | ouvindo você |
| brancos, semicerrados | iniciando, pensando ou executando |
| cianos | falando |
| âmbar | esperando o seu "confirmo" |
| vermelhos, por um instante | algo falhou |
| cinza, fechados | microfone desligado, sem nada a responder |

O símbolo do microfone fica vermelho sempre que ele está desligado, mesmo durante uma resposta.

Para um atalho de teclado, associe-o a `~/.local/bin/daemond toggle`.

## Configurar

Crie `~/.config/daemon/daemon.toml` só com o que quiser mudar em relação a [config/daemon.toml](config/daemon.toml). Depois:

```
daemond check-config
systemctl --user restart daemond
```

Se o comando não for encontrado, use `~/.local/bin/daemond`.

Para ele saber quem você é, escreva em `~/.config/daemon/profile.md` o que quiser que ele saiba: profissão, projetos, preferências. Não coloque senhas. Nomes que ele costuma entender errado vão em `vocabulary`, na seção `[stt]`.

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
