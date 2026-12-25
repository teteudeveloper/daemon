import { Face } from "/face.js";

const $ = (id) => document.getElementById(id);

const SPEECH_RATE = 16000;
/// How long a silence ends what was said, in seconds.
const PAUSE = 0.9;
/// Gives up when nobody speaks.
const NOBODY = 8;
const LONGEST = 110;
/// Kept from before the voice was noticed, or the first sound is lost.
const LEAD = 0.35;

const HINTS = {
  idle: "Toque para falar",
  listening: "Ouvindo… toque para enviar",
  thinking: "Pensando… toque para parar",
  speaking: "Toque para interromper",
  confirming: "Responda, ou toque para falar",
  offline: "Sem conexão com o computador",
};

const face = new Face(document.querySelector("#face canvas"));

let audio = null;
let speaker = null;
let meter = null;
let microphone = null;
/// The code that captures audio, being loaded.
let capturing = null;
/// The conversation goes on by voice until someone stops it.
let conversing = false;
/// What is being asked now. Whatever arrives for a previous one is ignored.
let turn = null;
let countdown = 0;

// ---- Requests ----

async function call(path, options = {}) {
  const response = await fetch(path, {
    ...options,
    headers: { "X-Daemon": "1", ...options.headers },
  });
  if (response.status === 401) {
    show("pairing");
    throw new Error("Este aparelho foi desconectado.");
  }
  if (!response.ok) {
    const { error } = await response.json().catch(() => ({}));
    throw new Error(error || "O computador não respondeu.");
  }
  return response;
}

function show(view) {
  $("pairing").hidden = view !== "pairing";
  $("talk").hidden = view !== "talk";
  if (view === "pairing") silence();
}

function mood(name) {
  face.mood = name;
  $("hint").textContent = HINTS[name] ?? "";
  $("face").setAttribute("aria-label", HINTS[name] ?? "Falar");
}

function fail(message) {
  conversing = false;
  mood("idle");
  $("said").textContent = message;
}

async function refresh() {
  if (document.hidden) return;
  try {
    const status = await (await call("/api/status")).json();
    show("talk");
    document.title = status.name;
    showMicrophone(status.muted);
    if (face.mood === "offline") mood("idle");
  } catch (error) {
    // Being disconnected already shows the other page.
    if ($("pairing").hidden && !turn && !microphone) {
      show("talk");
      mood("offline");
    }
  }
}

function showMicrophone(muted) {
  $("microphone").setAttribute("aria-pressed", String(!muted));
  $("microphone").title = muted ? "Desligado. Toque para ligar" : "Ligado. Toque para desligar";
}

// ---- Playing ----

/// Only works after a touch, so it is called from each one.
function wake() {
  if (!audio) {
    audio = new AudioContext();
    meter = audio.createAnalyser();
    meter.fftSize = 512;
    meter.connect(audio.destination);
  }
  if (audio.state !== "running") audio.resume();
}

function silence() {
  speaker?.stop();
  speaker = null;
}

class Speaker {
  #next = 0;
  #sources = new Set();
  #timers = new Set();
  #stopped = false;

  play(rate, encoded) {
    if (this.#stopped) return;
    const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const samples = new Int16Array(bytes.buffer);
    if (!samples.length) return;
    const buffer = audio.createBuffer(1, samples.length, rate);
    const channel = buffer.getChannelData(0);
    for (let i = 0; i < samples.length; i++) channel[i] = samples[i] / 32768;
    const source = audio.createBufferSource();
    source.buffer = buffer;
    source.connect(meter);
    const start = this.#start();
    source.start(start);
    this.#next = start + buffer.duration;
    this.#sources.add(source);
    source.onended = () => this.#sources.delete(source);
  }

  #start() {
    return Math.max(this.#next, audio.currentTime + 0.04);
  }

  /// Runs when what was queued until now has been heard.
  after(action) {
    const delay = Math.max(this.#next - audio.currentTime, 0) * 1000;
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

const wave = new Float32Array(512);

function playing() {
  if (!meter) return 0;
  meter.getFloatTimeDomainData(wave);
  return loudness(wave) * 5;
}

function loudness(samples) {
  let sum = 0;
  for (const sample of samples) sum += sample * sample;
  return Math.sqrt(sum / samples.length);
}

// ---- Listening ----

class Microphone {
  #stream;
  #nodes = [];
  #pieces = [];
  #kept = 0;
  #level = 0;
  #floor = 0.004;
  #loud = 0;
  #speaking = false;
  #silent = 0;
  #waited = 0;
  #closed = false;
  onfinish = () => {};

  async open() {
    if (!navigator.mediaDevices) throw new Error("Este navegador não libera o microfone. Escreva o pedido.");
    try {
      this.#stream = await navigator.mediaDevices.getUserMedia({
        audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
    } catch {
      throw new Error("Sem acesso ao microfone. Libere nas permissões do navegador ou escreva o pedido.");
    }
    capturing ??= audio.audioWorklet.addModule("/capture.js");
    await capturing;
    if (this.#closed) return this.#release();
    const source = audio.createMediaStreamSource(this.#stream);
    const capture = new AudioWorkletNode(audio, "capture", { numberOfOutputs: 0 });
    capture.port.onmessage = ({ data }) => this.#hear(data);
    source.connect(capture);
    this.#nodes = [source, capture];
  }

  get level() {
    return this.#level * 6;
  }

  #hear(piece) {
    if (this.#closed) return;
    const seconds = piece.length / audio.sampleRate;
    this.#level = loudness(piece);
    this.#pieces.push(piece);
    this.#kept += seconds;
    const isLoud = this.#level > Math.max(0.01, this.#floor * 3);
    if (!this.#speaking) {
      // Follows the noise of the room, but not the voice.
      if (!isLoud) this.#floor += (this.#level - this.#floor) * 0.05;
      this.#loud = isLoud ? this.#loud + seconds : 0;
      this.#waited += seconds;
      if (this.#loud > 0.08) {
        this.#speaking = true;
      } else if (this.#waited > NOBODY) {
        this.close(false);
      } else {
        while (this.#kept > LEAD) this.#kept -= this.#pieces.shift().length / audio.sampleRate;
      }
      return;
    }
    this.#silent = isLoud ? 0 : this.#silent + seconds;
    if (this.#silent > PAUSE || this.#kept > LONGEST) this.close(true);
  }

  /// Ends what was being said, and hands it over if it is wanted.
  close(wanted) {
    if (this.#closed) return;
    this.#closed = true;
    this.#release();
    this.onfinish(wanted && this.#speaking ? encode(this.#pieces, audio.sampleRate) : null);
  }

  #release() {
    for (const node of this.#nodes) node.disconnect();
    // The browser stops showing that it is listening.
    for (const track of this.#stream?.getTracks() ?? []) track.stop();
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

async function listen() {
  if (microphone) return;
  const current = new Microphone();
  microphone = current;
  current.onfinish = (speech) => {
    if (microphone === current) microphone = null;
    if (speech) {
      ask(speech, "application/octet-stream");
    } else {
      conversing = false;
      mood("idle");
    }
  };
  mood("listening");
  try {
    await current.open();
  } catch (error) {
    if (microphone === current) {
      microphone = null;
      fail(error.message);
    }
  }
}

// ---- Asking ----

async function ask(body, type) {
  const current = {};
  turn = current;
  silence();
  const voice = new Speaker();
  speaker = voice;
  stopCountdown();
  $("heard").textContent = "";
  $("said").textContent = "";
  mood("thinking");
  try {
    const response = await call("/api/ask", { method: "POST", body, headers: { "Content-Type": type } });
    let finished = false;
    for await (const event of lines(response.body)) {
      if (turn !== current) return;
      finished ||= event.type === "done";
      receive(event, voice, current);
    }
    if (!finished && turn === current) throw new Error("A resposta foi interrompida.");
  } catch (error) {
    if (turn !== current) return;
    turn = null;
    voice.stop();
    fail(error instanceof TypeError ? "Perdi a conexão com o computador." : error.message);
  }
}

function receive(event, voice, current) {
  switch (event.type) {
    case "heard":
      $("heard").textContent = event.text;
      break;
    case "say":
      voice.after(() => {
        mood("speaking");
        const said = $("said");
        said.textContent = `${said.textContent} ${event.text}`.trim();
        said.parentElement.scrollTop = said.parentElement.scrollHeight;
      });
      break;
    case "audio":
      voice.play(event.rate, event.samples);
      break;
    case "silence":
      voice.stop();
      break;
    case "done":
      finish(event.confirm_seconds, voice, current);
  }
}

function finish(confirmSeconds, voice, current) {
  const next = () => {
    if (turn !== current) return;
    turn = null;
    mood(confirmSeconds == null ? "idle" : "confirming");
    if (confirmSeconds != null) startCountdown(confirmSeconds);
    if (conversing) listen();
  };
  voice.after(next);
}

async function* lines(stream) {
  const reader = stream.pipeThrough(new TextDecoderStream()).getReader();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    const parts = (rest + value).split("\n");
    rest = parts.pop();
    for (const part of parts) if (part) yield JSON.parse(part);
  }
}

/// Gives up the current answer, here and on the computer.
async function stop() {
  turn = null;
  silence();
  mood("idle");
  await call("/api/stop", { method: "POST" }).catch(() => {});
}

function startCountdown(seconds) {
  $("confirm").hidden = false;
  const show = () => {
    $("yes").textContent = `Confirmar (${seconds})`;
    if (seconds-- <= 0) {
      stopCountdown();
      microphone?.close(false);
      mood("idle");
      $("said").textContent = "O prazo acabou, então cancelei.";
    }
  };
  show();
  countdown = setInterval(show, 1000);
}

function stopCountdown() {
  clearInterval(countdown);
  $("confirm").hidden = true;
}

function write(text) {
  wake();
  if (microphone) {
    microphone.onfinish = () => {};
    microphone.close(false);
    microphone = null;
  }
  ask(text, "text/plain");
}

// ---- What the person does ----

$("face").addEventListener("click", async () => {
  wake();
  if (microphone) {
    microphone.close(true);
  } else if (turn) {
    conversing = false;
    await stop();
  } else {
    conversing = true;
    $("heard").textContent = "";
    listen();
  }
});

$("write").addEventListener("submit", (event) => {
  event.preventDefault();
  const text = $("text").value.trim();
  if (!text) return;
  $("text").value = "";
  conversing = false;
  if (turn) stop().then(() => write(text));
  else write(text);
});

$("yes").addEventListener("click", () => write("confirmo"));
$("no").addEventListener("click", () => write("cancela"));

$("microphone").addEventListener("click", async () => {
  try {
    const { muted } = await (await call("/api/microphone", { method: "POST" })).json();
    showMicrophone(muted);
  } catch (error) {
    fail(error.message);
  }
});

$("leave").addEventListener("click", async () => {
  if (!confirm("Desconectar este aparelho do computador?")) return;
  await call("/api/leave", { method: "POST" }).catch(() => {});
  show("pairing");
});

$("pair").addEventListener("submit", async (event) => {
  event.preventDefault();
  await pair($("code").value);
});

async function pair(code) {
  $("pair-error").textContent = "";
  try {
    await call("/api/pair", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code, name: device() }),
    });
    await refresh();
  } catch (error) {
    show("pairing");
    $("pair-error").textContent = error instanceof TypeError ? "Sem conexão com o computador." : error.message;
  }
}

function device() {
  const known = ["iPhone", "iPad", "Android", "Windows", "Macintosh", "Linux"];
  return known.find((name) => navigator.userAgent.includes(name)) ?? "Outro aparelho";
}

face.level = () => {
  if (microphone) return microphone.level;
  return speaker ? playing() : 0;
};

mood("idle");
const code = location.hash.slice(1);
// The code does not stay in the history.
if (code) history.replaceState(null, "", "/");
if (/^[A-Za-z0-9]{8}$/.test(code)) await pair(code);
else await refresh();
setInterval(refresh, 5000);
document.addEventListener("visibilitychange", refresh);
