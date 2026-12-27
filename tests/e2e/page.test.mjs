import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

import { openBrowser } from "./browser.mjs";

const PREVIEW = fileURLToPath(new URL("../../target/debug/examples/preview", import.meta.url));

let server;
let directory;
let browser;
let page;

const visible = (id) => `!document.getElementById(${JSON.stringify(id)}).hidden`;

async function write(text) {
  await page.evaluate(`(() => {
    const field = document.getElementById("text");
    field.value = ${JSON.stringify(text)};
    field.dispatchEvent(new Event("input"));
    document.getElementById("write").requestSubmit();
  })()`);
}

before(async () => {
  directory = await mkdtemp(join(tmpdir(), "daemon-preview-"));
  server = spawn(PREVIEW, [directory], { stdio: ["ignore", "pipe", "inherit"] });
  const address = await new Promise((resolve, reject) => {
    server.once("exit", () => reject(new Error("the server did not start")));
    server.stdout.once("data", (chunk) => resolve(String(chunk).trim()));
  });
  browser = await openBrowser();
  page = await browser.open(address);
});

after(async () => {
  await browser?.close();
  server?.kill();
  await rm(directory, { recursive: true, force: true });
});

test("the code in the address pairs the device", async () => {
  await page.until(`${visible("talk")} || ${visible("trust")}`);
  if (await page.evaluate(visible("trust"))) await page.click("#trusted");
  await page.until(visible("talk"));
  assert.equal(await page.evaluate("location.hash"), "");
});

test("a written request is answered", async () => {
  await write("abre o Spotify");
  await page.until(`document.getElementById("heard").textContent === "abre o Spotify"`);
  await page.until(`document.getElementById("said").textContent.includes("Abri o Spotify")`);
});

test("a risky request offers to confirm or cancel", async () => {
  await write("desliga o computador");
  await page.until(visible("confirm"), 15);
  await page.click("#no");
  await page.until(`!(${visible("confirm")})`);
  await page.until(`document.getElementById("heard").textContent === "cancela"`);
});

test("the microphone opens and closes without ending the answer", async () => {
  await write("abre o Spotify");
  await page.until(`document.getElementById("said").textContent.includes("Abri o Spotify")`);
  const state = `document.getElementById("microphone").getAttribute("aria-pressed")`;
  const initial = await page.evaluate(state);
  await page.click("#microphone");
  await page.until(`${state} !== ${JSON.stringify(initial)}`);
  await page.click("#microphone");
  await page.until(`${state} === ${JSON.stringify(initial)}`);
  assert.ok(await page.evaluate(`document.getElementById("said").textContent.includes("Abri o Spotify")`));
});

test("an unpaired device only sees the pairing page", async () => {
  const response = await page.evaluate(`fetch("/api/status", { credentials: "omit", headers: { "X-Daemon": "1" } }).then((r) => r.status)`);
  assert.equal(response, 401);
});
