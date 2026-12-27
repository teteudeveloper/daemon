# 2. Local models that fit in 6 GB

**Status:** accepted

## Context

Everything has to run together on a laptop with 6 GB of video memory and 8 GB of RAM.

## Decision

- `qwen3.5:4b` through Ollama, without reasoning. It replaced `qwen3:4b-instruct`: it got 31 of 32 [everyday questions](../../evals/basics.toml) right instead of 30, and 32 after a fix in the rules, knows more recent facts and uses 0.5 GB less video memory. The first sentence takes about 0.3 seconds longer.
- Whisper `large-v3-turbo-q5_0` on the graphics card, through Vulkan, which needs no vendor toolkit. A `base` model stays on the processor.
- Voices run on the processor with ONNX Runtime.
- Only an Ollama server on this computer is accepted, and models that it runs in the cloud are refused.

## Consequences

The graphics card holds about 4.2 GB with everything loaded. The model is small, so sentences that claim an action that did not happen are held back, and facts are searched before being answered. This reduces mistakes without removing them.

## Without a graphics card

`./scripts/install.sh --light` picks `small-q5_1` for transcription and `qwen2.5:1.5b` for conversation. On an i7-13620H without the graphics card:

| | Default | Light |
|---|---|---|
| Transcribing a short request | 4.7 s | 0.9 s |
| Language model | 12.8 tokens/s | 33.6 tokens/s |
| [Fixed requests](../../evals/requests.toml) answered correctly | 28 of 28 | 24 of 28 |

On the processor, transcription covers only the length of the speech instead of the usual 30 seconds. `qwen2.5:3b` got 25 of 28, but its license forbids commercial use.
