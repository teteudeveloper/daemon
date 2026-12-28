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

async function ask(text) {
  await page.evaluate(`(() => {
    const button = document.querySelector("[data-ask]");
    const usual = button.dataset.ask;
    button.dataset.ask = ${JSON.stringify(text)};
    button.click();
    button.dataset.ask = usual;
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

test("a request is answered", async () => {
  await ask("abre o Spotify");
  await page.until(`document.getElementById("heard").textContent === "abre o Spotify"`);
  await page.until(`document.getElementById("said").textContent.includes("Abri o Spotify")`);
});

test("a risky request offers to confirm or cancel", async () => {
  await ask("desliga o computador");
  await page.until(visible("confirm"), 15);
  await page.click("#no");
  await page.until(`!(${visible("confirm")})`);
  await page.until(`document.getElementById("heard").textContent === "cancela"`);
});

test("the microphone opens and closes without ending the answer", async () => {
  await ask("abre o Spotify");
  await page.until(`document.getElementById("said").textContent.includes("Abri o Spotify")`);
  const state = `document.getElementById("microphone").getAttribute("aria-pressed")`;
  const initial = await page.evaluate(state);
  await page.click("#microphone");
  await page.until(`${state} !== ${JSON.stringify(initial)}`);
  await page.click("#microphone");
  await page.until(`${state} === ${JSON.stringify(initial)}`);
  assert.ok(await page.evaluate(`document.getElementById("said").textContent.includes("Abri o Spotify")`));
});

test("the orb is drawn", async () => {
  assert.equal(await page.evaluate(`document.getElementById("orb").classList.contains("plain")`), false);
});

test("a shortcut controls the computer", async () => {
  await page.click("#controls");
  await page.click(`[data-ask="pausa a música"]`);
  await page.until(`document.getElementById("heard").textContent === "pausa a música"`);
  assert.equal(await page.evaluate(`document.getElementById("panel").open`), false);
});

test("the settings are not offered with the controls", async () => {
  assert.equal(await page.evaluate(`document.querySelectorAll("nav button").length`), 2);
  const offset = await page.evaluate(`(() => {
    const { left, right } = document.getElementById("microphone").getBoundingClientRect();
    return Math.abs(left - (innerWidth - right));
  })()`);
  assert.ok(offset <= 2, `off by ${offset}px`);
});

test("settings are shown and saved on the computer", async () => {
  const name = `document.querySelector('[name="assistant.name"]')`;
  await page.evaluate(`location.assign("/?settings")`);
  await page.until(`location.search === "" && document.getElementById("settings")?.open`);
  await page.until(`document.getElementById("settings").open && ${name}.value === "Daemon"`);
  await page.evaluate(`${name}.value = "Luna"`);
  await page.evaluate(`document.querySelector('[name="wake.name_required"]').checked = true`);
  await page.click("#options .primary");
  await page.until(`!document.getElementById("settings").open`);
  const saved = await page.evaluate(`fetch("/api/settings").then((r) => r.json())`);
  assert.equal(saved["assistant.name"], "Luna");
  assert.equal(saved["wake.name_required"], true);
  assert.equal(saved["assistant.answer_after_seconds"], 3);
});

test("requests are only spoken", async () => {
  assert.equal(await page.evaluate(`document.querySelectorAll("#talk input, #talk textarea").length`), 0);
});

test("the pairing page is centered", async () => {
  const offset = await page.evaluate(`(() => {
    const [talk, pairing] = ["talk", "pairing"].map((id) => document.getElementById(id));
    talk.hidden = true;
    pairing.hidden = false;
    const top = pairing.firstElementChild.getBoundingClientRect().top;
    const bottom = innerHeight - document.getElementById("pair").getBoundingClientRect().bottom;
    pairing.hidden = true;
    talk.hidden = false;
    return Math.abs(top - bottom);
  })()`);
  assert.ok(offset <= 4, `off by ${offset}px`);
});

test("an unpaired device only sees the pairing page", async () => {
  const response = await page.evaluate(`fetch("/api/status", { credentials: "omit", headers: { "X-Daemon": "1" } }).then((r) => r.status)`);
  assert.equal(response, 401);
});
