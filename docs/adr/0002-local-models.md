# 2. Local models that fit in 6 GB

**Status:** accepted

## Context

Everything has to run together on a laptop with 6 GB of video memory and 8 GB of RAM.

## Decision

- `qwen3:4b-instruct` through Ollama. The plain `qwen3:4b` reasons before every answer and took over 10 seconds for the same requests.
- Whisper `large-v3-turbo-q5_0` on the graphics card, through Vulkan, which needs no vendor toolkit. A `base` model stays on the processor.
- Voices run on the processor with ONNX Runtime.
- Only an Ollama server on this computer is accepted, and models that it runs in the cloud are refused.

## Consequences

The graphics card holds about 4.4 GB with everything loaded. The model is small, so sentences that claim an action that did not happen are held back, and facts are searched before being answered. This reduces mistakes without removing them.
