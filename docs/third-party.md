# Third-party components

These are not part of this repository. `scripts/download-models.sh` downloads the speech models at fixed versions and checks their SHA-256.

| Component | Used for | License |
|---|---|---|
| [Pocket TTS Erinome](https://huggingface.co/marcosremar2/pocket-tts-erinome-pt), by marcosremar2, based on [Pocket TTS](https://huggingface.co/kyutai/pocket-tts), by Kyutai | Portuguese voice | CC-BY-4.0 |
| [Supertonic 3](https://huggingface.co/Supertone/supertonic-3) | Voice in other languages, and alternative voices | OpenRAIL, with use restrictions |
| [Kokoro 82M](https://huggingface.co/hexgrad/Kokoro-82M) | Alternative voice | Apache-2.0 |
| [Whisper](https://github.com/openai/whisper) | Transcription | MIT |
| [Silero VAD](https://github.com/snakers4/silero-vad) | Voice detection | MIT |
| [3D-Speaker CAM++](https://github.com/modelscope/3D-Speaker) | Speaker recognition | Apache-2.0 |
| [Qwen3.5](https://huggingface.co/Qwen) | Language model, through Ollama | Apache-2.0 |
| [Qwen2.5 1.5B](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct) | Lighter language model, through Ollama | Apache-2.0 |
| [espeak-ng](https://github.com/espeak-ng/espeak-ng) | Phonemes for Kokoro, as a separate program | GPL-3.0-or-later |

The author of Erinome states that it was trained on synthetic speech and that the rights to the reference voice were confirmed. This project has not verified that claim.

Read the terms of Supertonic before redistributing the audio or offering a service based on it.

Web searches use Google News, Wikipedia, AwesomeAPI, endoflife.date and Open-Meteo, each under its own terms.
