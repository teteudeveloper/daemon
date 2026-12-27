import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const CANDIDATES = ["google-chrome", "google-chrome-stable", "chromium"];

export async function openBrowser() {
  const profile = await mkdtemp(join(tmpdir(), "daemon-chrome-"));
  const process = await launch(profile);
  const endpoint = await new Promise((resolve, reject) => {
    let output = "";
    const timer = setTimeout(() => reject(new Error(`the browser did not start: ${output}`)), 20_000);
    process.stderr.on("data", (chunk) => {
      output += chunk;
      const found = output.match(/ws:\/\/\S+/);
      if (found) {
        clearTimeout(timer);
        resolve(found[0]);
      }
    });
  });
  const socket = new WebSocket(endpoint);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  let count = 0;
  const waiting = new Map();
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    const handlers = waiting.get(id);
    waiting.delete(id);
    if (error) handlers?.reject(new Error(error.message));
    else handlers?.resolve(result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      waiting.set(++count, { resolve, reject });
      socket.send(JSON.stringify({ id: count, method, params, sessionId }));
    });
  return {
    async open(url) {
      const { targetId } = await send("Target.createTarget", { url: "about:blank" });
      const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
      await send("Page.enable", {}, sessionId);
      await send("Page.navigate", { url }, sessionId);
      return page((method, params) => send(method, params, sessionId));
    },
    async close() {
      const closed = new Promise((resolve) => process.once("exit", resolve));
      socket.close();
      process.kill();
      await closed;
      await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    },
  };
}

async function launch(profile) {
  const options = [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-sandbox",
    "--mute-audio",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--ignore-certificate-errors",
    "--use-fake-device-for-media-stream",
    "--use-fake-ui-for-media-stream",
    "--autoplay-policy=no-user-gesture-required",
    "about:blank",
  ];
  for (const name of CANDIDATES) {
    const child = spawn(name, options, { stdio: ["ignore", "ignore", "pipe"] });
    const started = await new Promise((resolve) => {
      child.once("spawn", () => resolve(true));
      child.once("error", () => resolve(false));
    });
    if (started) return child;
  }
  throw new Error("Chrome or Chromium is required");
}

function page(send) {
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
      userGesture: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  return {
    send,
    evaluate,
    click: (selector) => evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`),
    async until(expression, seconds = 10) {
      const deadline = Date.now() + seconds * 1000;
      while (Date.now() < deadline) {
        if (await evaluate(`Boolean(${expression})`).catch(() => false)) return;
        await sleep(50);
      }
      throw new Error(`timed out: ${expression}\n${await evaluate("document.body.innerText")}`);
    },
  };
}
