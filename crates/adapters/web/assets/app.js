import { Audio, Speaker } from "/audio.js";
import { Orb } from "/orb.js";

const $ = (id) => document.getElementById(id);

const orb = new Orb($("orb").querySelector("canvas"));
const audio = new Audio();

let turn = null;
let countdown = 0;
let continues = false;
let online = true;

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
  for (const name of ["pairing", "trust", "talk"]) $(name).hidden = name !== view;
  if (view !== "talk") {
    turn?.voice.stop();
    turn = null;
    audio.close();
  }
}

function rest() {
  if (!online) mood("offline", "Sem conexão com o computador");
  else if (!$("confirm").hidden) mood("confirming", "");
  else if (audio.isOpen) mood("listening", $("said").textContent ? "" : "Pode falar");
  else mood(audio.context ? "muted" : "idle", audio.context ? "Microfone desligado" : "Toque para conversar");
}

function mood(name, hint = "") {
  orb.mood = name;
  $("hint").textContent = hint;
}

function tell(message) {
  $("heard").textContent = "";
  $("said").textContent = message;
  rest();
}

async function refresh() {
  if (document.hidden || !$("trust").hidden) return;
  try {
    const { name } = await (await call("/api/status")).json();
    document.title = name;
    const wasAway = !online || $("talk").hidden;
    online = true;
    if (wasAway) {
      show("talk");
      rest();
    }
  } catch {
    if ($("pairing").hidden && !turn) {
      online = false;
      show("talk");
      rest();
    }
  }
}

orb.level = () => audio.level();
audio.isBusy = () => turn !== null;
audio.onspeech = (speech) => ask(speech, "application/octet-stream");
audio.onblocked = () => {
  $("hint").textContent = "Toque na tela para ouvir";
};
audio.onmicrophone = (on) => {
  $("microphone").setAttribute("aria-pressed", String(on));
  $("microphone").setAttribute("aria-label", on ? "Desligar o microfone" : "Ligar o microfone");
  if (!turn) rest();
};
audio.oninterrupt = () => {
  continues = !turn.spoke;
  stop();
  mood("listening");
};

async function toggle() {
  audio.wake();
  if (audio.isOpen) {
    audio.close();
    return;
  }
  try {
    await audio.open();
  } catch (error) {
    tell(error.message);
  }
}

async function ask(body, type) {
  turn?.voice.stop();
  const current = { voice: new Speaker(audio), spoke: false };
  turn = current;
  stopCountdown();
  $("said").textContent = "";
  if (!continues) $("heard").textContent = "";
  mood("thinking");
  const headers = { "Content-Type": type };
  if (continues) headers["X-Continues"] = "1";
  continues = false;
  try {
    const response = await call("/api/ask", { method: "POST", body, headers });
    let finished = false;
    for await (const event of lines(response.body)) {
      if (turn !== current) return;
      finished ||= event.type === "done";
      receive(event, current);
    }
    if (!finished && turn === current) throw new Error("A resposta foi interrompida.");
  } catch (error) {
    if (turn !== current) return;
    turn = null;
    current.voice.stop();
    tell(error instanceof TypeError ? "Perdi a conexão com o computador." : error.message);
  }
}

function receive(event, current) {
  const { voice } = current;
  switch (event.type) {
    case "heard":
      $("heard").textContent = event.text;
      break;
    case "say":
      voice.after(() => {
        current.spoke = true;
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
      voice.after(() => {
        if (turn !== current) return;
        turn = null;
        if (event.confirm_seconds != null) startCountdown(event.confirm_seconds);
        rest();
      });
  }
}

async function* lines(stream) {
  const reader = stream.getReader();
  const decoder = new TextDecoder();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    const parts = (rest + decoder.decode(value, { stream: true })).split("\n");
    rest = parts.pop();
    for (const part of parts) if (part) yield JSON.parse(part);
  }
}

function stop() {
  turn?.voice.stop();
  turn = null;
  return call("/api/stop", { method: "POST" }).then((response) => response.text()).catch(() => {});
}

function startCountdown(seconds) {
  $("confirm").hidden = false;
  const tick = () => {
    $("yes").textContent = `Confirmar (${seconds})`;
    if (seconds-- <= 0) {
      stopCountdown();
      tell("O prazo acabou, então cancelei.");
    }
  };
  tick();
  countdown = setInterval(tick, 1000);
}

function stopCountdown() {
  clearInterval(countdown);
  $("confirm").hidden = true;
}

async function write(text) {
  audio.wake();
  if (turn) await stop();
  ask(text, "text/plain");
}

$("orb").addEventListener("click", () => {
  audio.wake();
  if (turn) {
    stop();
    rest();
  } else if (!audio.isOpen) {
    toggle();
  }
});

$("microphone").addEventListener("click", toggle);

$("keyboard").addEventListener("click", () => {
  const opens = $("write").hidden;
  $("write").hidden = !opens;
  $("keyboard").setAttribute("aria-expanded", String(opens));
  if (opens) $("text").focus();
});

$("write").addEventListener("submit", (event) => {
  event.preventDefault();
  const text = $("text").value.trim();
  if (!text) return;
  $("text").value = "";
  write(text);
});

$("controls").addEventListener("click", () => $("panel").showModal());
for (const button of document.querySelectorAll("[data-close]")) {
  button.addEventListener("click", () => button.closest("dialog").close());
}
for (const dialog of document.querySelectorAll("dialog")) {
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog && event.offsetY < 0) dialog.close();
  });
}
for (const button of document.querySelectorAll("[data-ask]")) {
  button.addEventListener("click", () => {
    $("panel").close();
    write(button.dataset.ask);
  });
}

const options = () => [...$("options").elements].filter((field) => field.name);

async function openSettings() {
  try {
    const values = await (await call("/api/settings")).json();
    for (const field of options()) {
      const value = values[field.name];
      if (field.type === "checkbox") field.checked = value;
      else {
        const known = field.tagName !== "SELECT" || [...field.options].some((option) => option.value === String(value));
        if (!known) field.add(new Option(String(value), String(value)));
        field.value = value;
      }
    }
    $("settings-error").textContent = "";
    $("settings").showModal();
  } catch (error) {
    tell(error instanceof TypeError ? "Perdi a conexão com o computador." : error.message);
  }
}

function read(field) {
  if (field.type === "checkbox") return field.checked;
  return field.type === "range" || "number" in field.dataset ? Number(field.value) : field.value.trim();
}

$("open-settings").addEventListener("click", openSettings);
$("options").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await call("/api/settings", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(Object.fromEntries(options().map((field) => [field.name, read(field)]))),
    });
    $("settings").close();
    tell("Pronto, já salvei. Volto em alguns segundos.");
  } catch (error) {
    $("settings-error").textContent = error instanceof TypeError ? "Perdi a conexão com o computador." : error.message;
  }
});

$("yes").addEventListener("click", () => write("confirmo"));
$("no").addEventListener("click", () => write("cancela"));

$("pair").addEventListener("submit", (event) => {
  event.preventDefault();
  pair($("code").value);
});

async function pair(code) {
  $("pair-error").textContent = "";
  try {
    await call("/api/pair", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code, name: device() }),
    });
    await enter();
  } catch (error) {
    show("pairing");
    $("pair-error").textContent = error instanceof TypeError ? "Sem conexão com o computador." : error.message;
  }
}

function device() {
  const known = ["iPhone", "iPad", "Android", "Windows", "Macintosh", "Linux"];
  return known.find((name) => navigator.userAgent.includes(name)) ?? "Outro aparelho";
}

async function isTrusted() {
  if (!navigator.serviceWorker) return false;
  return navigator.serviceWorker.register("/sw.js").then(() => true, () => false);
}

async function enter() {
  await refresh();
  const trusted = await isTrusted();
  const isApple = ["iPhone", "iPad", "Macintosh"].includes(device());
  const isSettled = location.hostname === "localhost" || localStorage.getItem("explained") || (trusted && !isApple);
  if ($("talk").hidden || isSettled) return;
  $("apple").hidden = !isApple;
  $("others").hidden = isApple;
  show("trust");
}

$("trusted").addEventListener("click", () => {
  localStorage.setItem("explained", "1");
  show("talk");
  rest();
});

const code = location.hash.slice(1);
const wantsSettings = location.search === "?settings";
if (code || wantsSettings) history.replaceState(null, "", "/");
if (/^[A-Za-z0-9]{8}$/.test(code)) await pair(code);
else await enter();
if (wantsSettings && !$("talk").hidden) openSettings();
setInterval(refresh, 5000);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) audio.close();
  else {
    audio.resume();
    refresh();
  }
});
