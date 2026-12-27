# Daemon

[![CI](https://github.com/teteudeveloper/daemon/actions/workflows/ci.yml/badge.svg)](https://github.com/teteudeveloper/daemon/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

A personal voice assistant for Linux that listens, understands, acts and answers on your own computer. Written in Rust.

[Português](README.pt-BR.md)

> **Status: experimental.** Daemon is developed and tested on a single machine (CachyOS, COSMIC, NVIDIA RTX 3050). Expect rough edges elsewhere.

![The phone page: idle, speaking, computer controls and settings](docs/images/phone.webp)

## Highlights

- **Local by design.** Speech recognition, language model and voice run on your computer. Audio, transcripts and memories never leave it, except for devices you pair yourself.
- **Natural conversation.** Decides from the words whether you finished, joins what you add before it answers, and stops when you talk over it.
- **Acts on the system.** Applications, files, volume, media, power, packages and shell commands.
- **Asks before anything risky.** The language model can only propose. Risky actions run after you say "confirmo", and every action is recorded.
- **Remembers what you ask it to**, and forgets for real when told to.
- **Works from your phone.** A web page on your local network, encrypted and paired with a one-time code.
- **Extensible.** A plugin is a small file that describes a command.
- **Looks things up.** News, exchange rates, sports, software versions and weather. Only the question is sent.

The assistant is built for **Brazilian Portuguese**. It also takes requests in English, Spanish and Italian and answers in the same language, a little slower, because the local model translates them. The phone page is in Portuguese.

## Requirements

| | Minimum | Recommended |
|---|---|---|
| System | Linux with PipeWire and systemd | Arch-based, Wayland |
| Memory | 8 GB | 16 GB |
| Graphics | none, with slower answers | 6 GB of video memory with Vulkan |
| Disk | 6 GB, plus about 5 GB to compile | |

## Install

On Arch and derivatives:

```sh
sudo pacman -S --needed rustup espeak-ng cmake clang pkgconf curl vulkan-headers vulkan-icd-loader spirv-headers shaderc pipewire-audio wireplumber glib2 libnotify xdg-utils ollama-cuda
rustup default stable
sudo systemctl enable --now ollama

git clone https://github.com/teteudeveloper/daemon.git
cd daemon
./scripts/install.sh
```

Without an NVIDIA card, use the `ollama` package instead of `ollama-cuda`. Without any dedicated graphics card, install with `./scripts/install.sh --light`, which picks smaller models. They answer faster on the processor but make more mistakes.

The installer never uses `sudo`. It compiles the project, downloads the models (about 1.8 GB for speech and 3.4 GB for the language model) and installs everything in your home directory. Run it again to update.

There is also an [Arch package](packaging/aur/README.md) to build with `makepkg`.

Then open **Daemon** from your application menu.

## Usage

With the microphone on, just talk:

| Say | What happens |
|---|---|
| "Que horas são?" | Tells the time |
| "Abre o Spotify" | Opens an application |
| "Acha o PDF mais recente e abre" | Finds a file and opens it |
| "Lembra que a reunião é na quinta" | Keeps a memory |
| "Me lembra de ligar para a Ana às 15h" | Speaks up and notifies you on time |
| "Coloca um timer de 10 minutos" | Starts a timer |
| "O que eu tenho amanhã?" | Reads your agenda |
| "Desliga o computador" | Asks for "confirmo" first |
| "Para" | Stops the answer |

Everything said while the microphone is on is treated as a request. Turn it off by clicking the eyes on the screen, or require the name with `daemond set wake.name_required true`.

The [user guide](docs/user-guide.md) covers the phone page, the indicator and troubleshooting. The [configuration reference](docs/configuration.md) lists every option.

## Architecture

Daemon follows a hexagonal architecture: the domain defines contracts, the application layer holds the behaviour, and adapters connect it to the outside world.

```
apps/
  daemond/        service, command line and wiring
  orb/            on-screen indicator
crates/
  domain/         types, contracts and approval rules, without I/O
  application/    conversation, understanding and the agent
  config/         settings and paths
  ipc/            local socket protocol
  adapters/
    audio/        microphone, speaker and voice detection
    speech/       transcription and synthesis
    llm/          Ollama
    memory/       SQLite
    system/       tools that act on the computer
    web/          page and server for other devices
```

Read more in [docs/architecture.md](docs/architecture.md) and in the [decision records](docs/adr/README.md).

## Known limitations

- It answers anyone near an open microphone until you teach it your voice. Even then, a recording or a similar voice can pass.
- The language model is small and can be wrong. Check what matters.
- Package installation was tested only with `pacman`. GNOME and other distributions are untested.

## Contributing

Contributions are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.

The models are downloaded separately and keep their own terms. See [third-party components](docs/third-party.md).
