# User guide

## Talking

Daemon decides from the words whether you are done. A complete request is answered right away. One left in the air ("eu queria saber se...") waits up to `assistant.answer_after_seconds`. If you go on talking before the answer begins, both parts become a single request.

- "Para" stops the answer. So does saying three words or more over it.
- "Desliga o microfone" stops listening. The answer in progress goes on until the end.
- "Pode encerrar" closes the assistant.
- "Nova conversa" starts over, and "retoma a conversa sobre..." brings back an older one.
- "Esquece isso", "esquece sobre..." and "apaga todas as memórias" erase what was kept.

## Reminders, timers and agenda

- "Me lembra de pagar a conta amanhã às 9"
- "Me avisa daqui a meia hora"
- "Coloca um timer de 10 minutos"
- "Quais são os meus lembretes?"
- "Cancela o lembrete da conta"
- "Marca uma reunião com o João na sexta às 15h"
- "O que eu tenho amanhã?"

They survive a restart, are spoken on the computer even with the microphone off, and also show a notification. One that comes due while the assistant is closed is announced when it opens.

## Routines

A phrase can do several things at once. Write it in `~/.config/daemon/daemon.toml` and restart the service:

```toml
[routines]
"modo trabalho" = ["abre o Firefox", "coloca o volume em 30%"]
```

Then say "modo trabalho" or "ativa o modo trabalho". Requests that need a confirmation are skipped.

## Answering only you

Say "aprende a minha voz" near the computer and talk normally for about fifteen seconds. From then on, other voices are ignored on that microphone. If it ignores you too often, teach it again in the place where you usually talk.

"Esquece a minha voz" makes it answer everyone again. Paired phones always work, whoever is speaking.

## Using a phone or another computer

1. Turn it on and restart the service:

   ```sh
   daemond set remote.enabled true
   systemctl --user restart daemond
   ```

2. If you use a firewall, allow the port only for your own network, for example:

   ```sh
   sudo ufw allow from 192.168.0.0/24 to any port 8443 proto tcp
   ```

3. Right-click the application icon and choose **Conectar outro aparelho**, or run `daemond connect`.
4. Point the phone's camera at the code. It is valid once, for five minutes.

The browser warns about the certificate on the first visit, because your computer issued it. The page explains how to install the certificate so that the warning does not return.

`daemond devices` lists paired devices, and `daemond disconnect` removes all of them.

The page is operated by voice. It has a large microphone button, and a panel with volume, music, browser and screen lock. Leave the microphone on and talk as you would at the computer: it waits for you to finish the sentence, and the screen stays on meanwhile.

The settings are the ones of the computer, and can only be changed there. A paired device controls the computer, so pair only your own, and keep this off on public networks.

## Indicator

Two eyes stay in a corner of the screen while Daemon is open. Click them to turn the microphone on or off. Right-click them to close the assistant.

| Appearance | Meaning |
|---|---|
| grey blue | waiting for you |
| blue, open | listening |
| white, half closed | starting, thinking or acting |
| cyan | speaking |
| amber | waiting for "confirmo" |
| red, briefly | something failed |
| grey, closed | microphone off |

For a keyboard shortcut, bind it to `~/.local/bin/daemond toggle`.

## Troubleshooting

- Logs: `journalctl --user -u daemond -e`. They never include what you said.
- Actions taken: `~/.local/share/daemon/audit.jsonl`.
- After five failures in two minutes the service stops trying. Open it from the menu to try again.
- Names it often misses belong in `stt.vocabulary`.

## Uninstalling

```sh
./scripts/uninstall.sh
```

It asks before erasing memories, models and settings. `--purge` erases them without asking.
