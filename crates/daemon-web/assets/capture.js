// Hands the microphone over in pieces, without holding the audio thread.

class Capture extends AudioWorkletProcessor {
  #piece = new Float32Array(1024);
  #filled = 0;

  process([input]) {
    const samples = input[0];
    if (samples) {
      for (const sample of samples) {
        this.#piece[this.#filled++] = sample;
        if (this.#filled === this.#piece.length) {
          this.port.postMessage(this.#piece.slice());
          this.#filled = 0;
        }
      }
    }
    return true;
  }
}

registerProcessor("capture", Capture);
