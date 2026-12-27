# Configuration

Defaults live in [config/daemon.toml](../config/daemon.toml). Your own file, `~/.config/daemon/daemon.toml`, only needs what you want to change.

```sh
daemond set assistant.name Jarvis
daemond check-config
systemctl --user restart daemond
```

The most common options are also in the settings screen, which needs `remote.enabled`: right-click the application icon and choose **Configurações**, or tap the sliders on the phone page.

Unknown options are rejected, and all invalid values are listed together.

## `[assistant]`

| Option | Default | Description |
|---|---|---|
| `name` | `"Daemon"` | Name it answers to |
| `aliases` | spellings of Daemon | How the name tends to be transcribed |
| `address_user_as` | `""` | How to address you, such as `"senhora Ana"` |
| `default_language` | `"pt-BR"` | `pt-BR`, `en`, `es` or `it`. Used for requests that are too short to tell the language |
| `answer_after_seconds` | `3.0` | Longest wait for an unfinished sentence, from 0.5 to 10 |
| `follow_up_seconds` | `8` | Time to go on without repeating the name, from 1 to 60 |

## `[wake]`

| Option | Default | Description |
|---|---|---|
| `name_required` | `false` | Only answer when the name is heard |
| `similarity_threshold` | `0.85` | Above 0 and up to 1. Higher is stricter |
| `max_word_position` | `4` | The name must be among the first words, from 1 to 10 |

## `[stt]`

| Option | Default | Description |
|---|---|---|
| `wake_model` | `"base"` | Small Whisper model that looks for the name |
| `main_model` | `"large-v3-turbo-q5_0"` | Whisper model for requests |
| `vocabulary` | `[]` | Names and terms you say often. Installed applications are already included |

## `[tts]`

| Option | Default | Description |
|---|---|---|
| `speed` | `1.0` | From 0.5 to 2.0. `erinome` ignores it |
| `pitch` | `1.1` | From 0.8 to 1.3. Higher is thinner |
| `steps` | `6` | From 2 to 30, only for Supertonic. More is better and slower |

`[tts.voices]` has one voice for each language. `erinome` is a Brazilian voice and only speaks Portuguese. `F1` to `F5` and `M1` to `M5` belong to Supertonic. Names such as `pf_dora` and `pm_alex` belong to Kokoro. The `pt-BR` voice decides which engine is loaded.

## `[llm]`

| Option | Default | Description |
|---|---|---|
| `endpoint` | `"http://127.0.0.1:11434"` | Ollama server. Only addresses of this computer are accepted |
| `model` | `"qwen3.5:4b"` | Must support tools |
| `max_tool_calls` | `6` | Tools used in a single request, from 1 to 6 |

## `[remote]`

| Option | Default | Description |
|---|---|---|
| `enabled` | `false` | Serve the page to other devices in the network |
| `port` | `8443` | From 1024 to 65535 |

## `[web]`

| Option | Default | Description |
|---|---|---|
| `enabled` | `true` | Allow web searches. Only the question is sent |
| `private_terms` | `[]` | Subjects that are never looked up automatically |

## `[security]`

| Option | Default | Description |
|---|---|---|
| `confirmation_seconds` | `15` | Time to confirm an action, from 1 to 60 |
| `confirmation_words` | `["confirmo"]` | Weak words such as "sim" are rejected |
| `allowed_directories` | `["~"]` | Where files can be found |
| `excluded_directories` | `["~/.ssh", "~/.gnupg"]` | Added to the ones that are always protected, such as keyrings and browser profiles |

## `[indicator]`

| Option | Default | Description |
|---|---|---|
| `enabled` | `true` | Show the eyes |
| `corner` | `"bottom-right"` | `top-left`, `top-right`, `bottom-left` or `bottom-right` |

## `[memory]`

| Option | Default | Description |
|---|---|---|
| `conversation_idle_minutes` | `10` | When a conversation ends by itself, from 1 to 1440 |

## `[routines]`

Each routine is a phrase and up to 10 direct requests, done in order when you say the phrase:

```toml
[routines]
"modo trabalho" = ["abre o Firefox", "abre o Spotify", "coloca o volume em 30%"]
```

Requests that need a confirmation are skipped.

## Plugins

Each `.toml` file in `~/.config/daemon/plugins/` gives the language model one more tool. The file name, with only `a` to `z` and `_`, is the name of the plugin:

```toml
description = "Turns the light of a room on or off"
command = ["/usr/local/bin/light", "{room}", "{state}"]
confirm = false

[parameters]
room = "Name of the room, as in sala"
state = "on or off"
```

- Each `{name}` becomes a single argument. No shell is involved, and values that start with `-` are refused.
- The first line that the command prints is what the assistant says.
- `confirm` is `true` by default, so the plugin only runs after "confirmo".
- Plugins run with the same limits as other commands: no new privileges, one minute, 1 GB of memory and no access to protected directories.

Restart the service after adding a plugin.

## Other files

| File | Purpose |
|---|---|
| `~/.config/daemon/profile.md` | What the assistant should know about you, in free text |
| `~/.config/daemon/pronunciation.toml` | How to speak names and foreign terms, in the format of [config/pronunciation.toml](../config/pronunciation.toml) |

The learned voice is `~/.local/share/daemon/voice.json`. Delete it and restart the service to answer everyone again.
