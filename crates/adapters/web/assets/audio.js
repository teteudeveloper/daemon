// Everything that is played and heard. The microphone stays open during the
// conversation, so that it is possible to cut in at any moment.

const SPEECH_RATE = 16000;
/// How long a silence ends what was said, in seconds.
const PAUSE = 0.75;
const LONGEST = 110;
/// Enough voice to believe that someone is talking.
const ONSET = 0.09;
/// Over an answer it takes more, or a cough would end it.
const CUT_IN = 0.32;
/// Kept from before the voice was noticed, or the first sound is lost.
const LEAD = 0.4;
const LOWERED = 0.25;

function loudness(samples) {
  let sum = 0;
  for (const sample of samples) sum += sample * sample;
  return Math.sqrt(sum / samples.length);
}

/// On an iPhone, without this the page is silent while the side switch is off,
/// as if the voice were only a sound effect.
function session(type) {
  if (navigator.audioSession) {
    try {
      navigator.audioSession.type = type;
    } catch {
      // Whatever it was is kept.
    }
  }
}

export class Audio {
  /// Tells whether an answer is on its way or being spoken.
  isBusy = () => false;
  /// Someone cut in.
  oninterrupt = () => {};
  /// With what was said.
  onspeech = () => {};
  /// The microphone was turned on or off, even by the system.
  onmicrophone = () => {};
  /// Sound is only allowed after a touch.
  onblocked = () => {};

  #context = null;
  #volume;
  #meter;
  #wave = new Float32Array(512);
  #worklet = null;

  #stream = null;
  #nodes = [];
  #pieces = [];
  #kept = 0;
  #level = 0;
  #floor = 0.004;
  /// How much of its own voice comes back through the microphone.
  #echo = 0.5;
  #voiced = 0;
  #speaking = false;
  #silent = 0;

  /// Must be called from a touch.
  wake() {
    if (!this.#context) {
      session(this.#stream ? "play-and-record" : "playback");
      const context = new AudioContext();
      this.#context = context;
      this.#volume = context.createGain();
      this.#meter = context.createAnalyser();
      this.#meter.fftSize = 512;
      this.#volume.connect(this.#meter).connect(context.destination);
      // A call, or the microphone being opened, may stop it.
      context.onstatechange = () => this.resume();
    }
    this.resume();
  }

  resume() {
    const context = this.#context;
    if (!context || context.state === "running" || context.state === "closed") return;
    context.resume().catch(() => {});
    setTimeout(() => {
      if (context.state !== "running" && this.isBusy()) this.onblocked();
    }, 600);
  }

  get context() {
    return this.#context;
  }

  get output() {
    return this.#volume;
  }

  get isOpen() {
    return this.#stream !== null;
  }

  /// How loud whoever is talking is, from 0 to 1.
  level() {
    const played = this.#played() * 4.5;
    return Math.max(played, this.#stream && !this.isBusy() ? (this.#level - this.#floor) * 7 : 0);
  }

  #played() {
    if (!this.#meter) return 0;
    this.#meter.getFloatTimeDomainData(this.#wave);
    return loudness(this.#wave);
  }

  async open() {
    if (this.#stream) return;
    if (!navigator.mediaDevices) throw new Error("Este navegador não libera o microfone. Escreva o pedido.");
    session("play-and-record");
    let stream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
    } catch {
      session("playback");
      throw new Error("Sem acesso ao microfone. Libere nas permissões do navegador ou escreva o pedido.");
    }
    this.#stream = stream;
    stream.getAudioTracks()[0].onended = () => this.close();
    this.resume();
    this.#worklet ??= this.#context.audioWorklet.addModule("/capture.js");
    await this.#worklet;
    if (this.#stream !== stream) return;
    const source = this.#context.createMediaStreamSource(stream);
    const capture = new AudioWorkletNode(this.#context, "capture", { numberOfOutputs: 0 });
    capture.port.onmessage = ({ data }) => this.#hear(data);
    source.connect(capture);
    this.#nodes = [source, capture];
    this.#forget();
    this.onmicrophone(true);
  }

  /// Only stops hearing: what is being answered goes on. What was already said
  /// is still sent.
  close() {
    const stream = this.#stream;
    if (!stream) return;
    this.#stream = null;
    for (const node of this.#nodes) node.disconnect();
    this.#nodes = [];
    // The system stops showing that it is listening.
    for (const track of stream.getTracks()) track.stop();
    session("playback");
    this.#lower(false);
    this.resume();
    if (this.#speaking) this.#finish();
    this.#forget();
    this.#level = 0;
    this.onmicrophone(false);
  }

  #forget() {
    this.#pieces = [];
    this.#kept = 0;
    this.#voiced = 0;
    this.#silent = 0;
    this.#speaking = false;
  }

  #lower(quiet) {
    this.#volume?.gain.setTargetAtTime(quiet ? LOWERED : 1, this.#context.currentTime, 0.04);
  }

  #hear(piece) {
    if (!this.#stream) return;
    const rate = this.#context.sampleRate;
    const seconds = piece.length / rate;
    this.#level = loudness(piece);
    this.#pieces.push(piece);
    this.#kept += seconds;
    if (this.#speaking) {
      const isLoud = this.#level > Math.max(0.009, this.#floor * 2.5);
      this.#silent = isLoud ? 0 : this.#silent + seconds;
      if (this.#silent > PAUSE || this.#kept > LONGEST) {
        this.#finish();
        this.#forget();
      }
      return;
    }

    const busy = this.isBusy();
    const played = this.#played();
    const isLoud = this.#level > Math.max(0.012, this.#floor * 3.5, played * this.#echo * 2.2);
    if (isLoud) {
      this.#voiced += seconds;
    } else {
      this.#voiced = Math.max(this.#voiced - seconds * 0.7, 0);
      if (played > 0.02) {
        this.#echo += (Math.min(this.#level / played, 1.5) - this.#echo) * 0.06;
      } else {
        // Follows the noise of the room, but not the voice.
        this.#floor += (Math.min(this.#level, 0.03) - this.#floor) * 0.04;
      }
    }
    if (busy) this.#lower(this.#voiced > ONSET);
    if (this.#voiced > (busy ? CUT_IN : ONSET)) {
      this.#speaking = true;
      this.#silent = 0;
      this.#lower(false);
      if (busy) this.oninterrupt();
      return;
    }
    const lead = LEAD + (busy ? CUT_IN * 2 : 0);
    while (this.#kept > lead) this.#kept -= this.#pieces.shift().length / rate;
  }

  #finish() {
    this.onspeech(encode(this.#pieces, this.#context.sampleRate));
  }
}

/// Joins the pieces at the rate that the computer understands. Averaging each
/// group of samples also removes what would become noise.
function encode(pieces, rate) {
  const total = pieces.reduce((sum, piece) => sum + piece.length, 0);
  const all = new Float32Array(total);
  let offset = 0;
  for (const piece of pieces) {
    all.set(piece, offset);
    offset += piece.length;
  }
  const ratio = rate / SPEECH_RATE;
  const output = new Int16Array(Math.floor(total / ratio));
  for (let i = 0; i < output.length; i++) {
    const from = Math.floor(i * ratio);
    const to = Math.max(Math.min(Math.floor((i + 1) * ratio), total), from + 1);
    let sum = 0;
    for (let j = from; j < to; j++) sum += all[j];
    output[i] = Math.max(-1, Math.min(1, sum / (to - from))) * 32767;
  }
  return output;
}

/// Plays one answer, piece after piece.
export class Speaker {
  #audio;
  #next = 0;
  #sources = new Set();
  #timers = new Set();
  #stopped = false;

  constructor(audio) {
    this.#audio = audio;
  }

  play(rate, encoded) {
    if (this.#stopped) return;
    const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const samples = new Int16Array(bytes.buffer);
    if (!samples.length) return;
    const { context, output } = this.#audio;
    this.#audio.resume();
    const buffer = context.createBuffer(1, samples.length, rate);
    const channel = buffer.getChannelData(0);
    for (let i = 0; i < samples.length; i++) channel[i] = samples[i] / 32768;
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(output);
    const start = Math.max(this.#next, context.currentTime + 0.05);
    source.start(start);
    this.#next = start + buffer.duration;
    this.#sources.add(source);
    source.onended = () => this.#sources.delete(source);
  }

  /// Runs when what was queued until now has been heard.
  after(action) {
    const delay = Math.max(this.#next - this.#audio.context.currentTime, 0) * 1000;
    const timer = setTimeout(() => {
      this.#timers.delete(timer);
      if (!this.#stopped) action();
    }, delay);
    this.#timers.add(timer);
  }

  stop() {
    this.#stopped = true;
    for (const timer of this.#timers) clearTimeout(timer);
    for (const source of this.#sources) source.stop();
  }
}
