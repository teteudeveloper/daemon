# 0012: Indicador e instalação

**Situação:** aceita em 2026-12-24.

## Indicador

- **Processo separado, `daemon-orb`:** recebe do serviço só o estado, o volume da voz e a contagem de falhas, nunca o que foi dito. Se ele cair, a voz continua.
- **Layer shell no Wayland; janela X11 sem decoração nos outros casos**, como no GNOME, onde passa pelo Xwayland.
- **Não recebe foco nem cliques.** A exceção é o círculo com o microfone desligado: clicar nele volta a ouvir, já que a voz não pode fazer isso.
- **Até 30 quadros por segundo**, e nada é desenhado quando está oculto ou parado.
- **A continuação sem o nome aparece como "ouvindo"**, porque o microfone está mesmo sendo usado.

## Aplicativo

- O Daemon não tem janela. O ícone do menu inicia o serviço, se for preciso, e ele responde por voz que está ouvindo. Falhas ao abrir viram notificação.
- O menu do ícone permite parar de ouvir, voltar a ouvir e encerrar. Para usar um atalho de teclado, associe-o a `~/.local/bin/daemond mute` ou `unmute`.

## Serviço

- `daemond.service` acompanha a sessão gráfica e é reiniciado se cair, até cinco vezes em dois minutos.
- **Sem `NoNewPrivileges` no serviço:** isso impediria o polkit de pedir a senha ao instalar pacotes. Os comandos livres continuam com essa proteção.

## Instalação

- Só para o usuário e sem `sudo`. O instalador confere os programas necessários e mostra o comando para instalar os que faltam.
- Compila na máquina, com menos tarefas ao mesmo tempo quando há pouca memória livre.
- O desinstalador para o serviço e apaga o que foi instalado. Memórias, modelos e configuração só são apagados com confirmação ou `--purge`.
