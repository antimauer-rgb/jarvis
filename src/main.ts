import "@fontsource/inter/400.css";
import "@fontsource/inter/500.css";
import "@fontsource/inter/600.css";
import "@fontsource/space-mono/400.css";
import "@fontsource/unifrakturcook/700.css";
import "./style.css";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Orb, OrbState } from "./orb";
import { Voice } from "./voice";

type Msg = { role: "user" | "assistant"; content: string };
type Item = { id: number; kind: string; content: string; created: number };

const $ = <T extends HTMLElement>(sel: string) => document.querySelector(sel) as T;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const inTauri = "__TAURI_INTERNALS__" in window;

// poza Tauri (np. podgląd w przeglądarce) wywołania backendu zwracają puste wartości
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) {
    if (cmd === "has_api_key") return false as T;
    if (cmd === "send_message") throw "Uruchom aplikację przez Tauri, żeby rozmawiać z Claude.";
    return ([] as unknown) as T;
  }
  return invoke<T>(cmd, args);
}

const app = $<HTMLElement>("#app");
const win = inTauri ? getCurrentWindow() : null;
const log = $<HTMLDivElement>("#log");
const input = $<HTMLInputElement>("#input");
const form = $<HTMLFormElement>("#form");
const statusEl = $<HTMLElement>("#status");
const stateLabel = $<HTMLElement>("#state-label");
const waveEl = $<HTMLElement>("#wave");

let history: Msg[] = [];
let busy = false;
let hasKey = false;

// ---------- model 3D ----------
const orb = new Orb($("#orb"));

const WAVE_BARS = 34;
waveEl.innerHTML = "<i></i>".repeat(WAVE_BARS);
const bars = Array.from(waveEl.children) as HTMLElement[];
let waveLevel = 0;
setInterval(() => {
  const t = Date.now() / 140;
  bars.forEach((b, i) => {
    const base = 4 + Math.abs(Math.sin(i * 0.55 + t)) * 6;
    const h = base + waveLevel * (8 + Math.abs(Math.sin(i * 0.9 + t * 1.7)) * 22);
    b.style.height = `${h}px`;
  });
}, 90);

type UiState = "idle" | "listening" | "thinking" | "speaking";
let uiState: UiState = "idle";
const LABELS: Record<UiState, string> = {
  idle: "GOTOWY",
  listening: "SŁUCHAM…",
  thinking: "MYŚLĘ…",
  speaking: "MÓWIĘ…",
};
function setUi(s: UiState) {
  uiState = s;
  stateLabel.textContent = LABELS[s];
  orb.setState(s as OrbState);
  waveLevel = s === "idle" ? 0 : s === "thinking" ? 0.3 : 0.5;
  if (s === "idle") orb.setLevel(0);
}

// ---------- głos ----------
const voice = new Voice();
const micBtn = $<HTMLButtonElement>("#btn-mic");

voice.onMicChange = (on) => {
  micBtn.classList.toggle("off", !on);
  micBtn.title = on ? "Mikrofon: włączony (kliknij, by wyciszyć)" : "Mikrofon: wyłączony";
};
voice.onState = (s) => {
  if (busy && s !== "speaking") return;
  setUi(s);
};
voice.onLevel = (l) => {
  orb.setLevel(l);
  waveLevel = l;
};
voice.onError = (m) => addMsg("sys err", m);
voice.onFinal = (t) => {
  // mówisz do Jarvisa: przerwij mu mówienie i wyślij
  voice.cancelSpeech();
  void send(t);
};
micBtn.addEventListener("click", () => voice.setMic(!voice.micOn));
listen("toggle-mic", () => voice.setMic(!voice.micOn));

// ---------- czat ----------
function addMsg(cls: string, text: string): HTMLDivElement {
  const d = document.createElement("div");
  d.className = `msg ${cls}`;
  d.textContent = text;
  log.appendChild(d);
  log.scrollTop = log.scrollHeight;
  return d;
}

let streamEl: HTMLDivElement | null = null;
const cur = (): HTMLDivElement | null => streamEl;
listen<{ text: string }>("chat-delta", (e) => {
  if (!streamEl) {
    streamEl = addMsg("ai typing", "");
  }
  streamEl.textContent += e.payload.text;
  log.scrollTop = log.scrollHeight;
});
const TOOL_LABEL: Record<string, string> = {
  remember: "zapisuję w pamięci",
  recall: "przeszukuję pamięć",
  learn: "uczę się",
};
listen<{ name: string }>("chat-tool", (e) => {
  addMsg("sys", `· ${TOOL_LABEL[e.payload.name] ?? e.payload.name} ·`);
});

async function send(text: string) {
  text = text.trim();
  if (!text || busy) return;
  if (!hasKey) {
    addMsg("sys err", "Najpierw dodaj klucz API w Ustawieniach.");
    return;
  }
  busy = true;
  voice.cancelSpeech();
  addMsg("me", text);
  history.push({ role: "user", content: text });
  void call("save_message", { role: "user", content: text });
  setUi("thinking");
  streamEl = null;
  try {
    const reply = await call<string>("send_message", {
      history: history.slice(-24),
      now: new Date().toLocaleString("pl-PL", { dateStyle: "full", timeStyle: "short" }),
    });
    cur()?.classList.remove("typing");
    if (!cur() && reply) addMsg("ai", reply);
    if (reply) {
      history.push({ role: "assistant", content: reply });
      void call("save_message", { role: "assistant", content: reply });
    }
    busy = false;
    setUi(voice.micOn ? "listening" : "idle");
    if (reply) voice.speak(reply);
  } catch (e) {
    cur()?.classList.remove("typing");
    busy = false;
    setUi(voice.micOn ? "listening" : "idle");
    addMsg("sys err", String(e));
  } finally {
    streamEl = null;
  }
}

form.addEventListener("submit", (e) => {
  e.preventDefault();
  const t = input.value;
  input.value = "";
  void send(t);
});
input.addEventListener("input", () => voice.cancelSpeech());

$("#chip-course").addEventListener("click", () =>
  send(
    "Poprowadź mnie przez krótki kurs: jak rozpoznać, że tekst pisał model AI, i jak pisać naturalnie. " +
      "Daj kilka najważniejszych wzorców z przykładami przed i po, po jednym na wiadomość, i pytaj, czy iść dalej."
  )
);
$("#chip-clear").addEventListener("click", async () => {
  history = [];
  log.innerHTML = "";
  await call("clear_history");
  addMsg("sys", "Rozmowa wyczyszczona. Pamięć długoterminowa zostaje.");
});

// ---------- widoki ----------
const icons = document.querySelectorAll<HTMLButtonElement>(".ico");
function showView(name: string) {
  icons.forEach((b) => b.classList.toggle("on", b.dataset.view === name));
  document.querySelectorAll<HTMLElement>(".view").forEach((v) => {
    const on = v.id === `view-${name}`;
    if (on && !v.classList.contains("active")) {
      v.classList.add("active"); // animacja startuje od nowa przy display:flex
    } else if (!on) {
      v.classList.remove("active");
    }
  });
  if (name === "memory") void loadMemory();
  if (name === "knowledge") void loadKnowledge();
  if (name === "settings") void loadSettings();
}
icons.forEach((b) => b.addEventListener("click", () => showView(b.dataset.view!)));

function renderList(el: HTMLElement, items: Item[], del: (id: number) => Promise<void>, empty: string) {
  el.innerHTML = "";
  if (!items.length) {
    el.innerHTML = `<div class="empty">${empty}</div>`;
    return;
  }
  for (const it of items) {
    const row = document.createElement("div");
    row.className = "item";
    const k = document.createElement("div");
    k.className = "k";
    k.textContent = it.kind;
    const c = document.createElement("div");
    c.className = "c";
    c.textContent = it.content;
    const d = document.createElement("button");
    d.className = "d";
    d.textContent = "×";
    d.title = "Usuń";
    d.addEventListener("click", async () => {
      row.style.opacity = "0.3";
      await del(it.id);
      row.remove();
    });
    row.append(k, c, d);
    el.appendChild(row);
  }
}

async function loadMemory() {
  const items = await call<Item[]>("list_memories");
  $("#mem-count").textContent = `${items.length} wpisów`;
  renderList($("#mem-list"), items, (id) => call("delete_memory", { id }), "Pusto. Powiedz Jarvisowi coś o sobie, a zapamięta.");
}
async function loadKnowledge() {
  const items = await call<Item[]>("list_knowledge");
  $("#kn-count").textContent = `${items.length} wpisów`;
  renderList($("#kn-list"), items, (id) => call("delete_knowledge", { id }), "Jeszcze niczego się nie nauczył.");
}
$("#btn-reflect").addEventListener("click", async () => {
  const btn = $<HTMLButtonElement>("#btn-reflect");
  const out = $("#reflect-out");
  if (!hasKey) {
    out.textContent = "Najpierw dodaj klucz API.";
    return;
  }
  btn.disabled = true;
  out.textContent = "Porządkuję…";
  try {
    out.textContent = await call<string>("reflect");
    await loadMemory();
  } catch (e) {
    out.textContent = String(e);
  } finally {
    btn.disabled = false;
  }
});

// ---------- ustawienia ----------
const setTts = $<HTMLInputElement>("#set-tts");
const setVoice = $<HTMLSelectElement>("#set-voice");
const setRate = $<HTMLInputElement>("#set-rate");

function fillVoices() {
  const vs = voice.voices();
  const cur = voice.voiceName;
  setVoice.innerHTML = '<option value="">Automatycznie (polski)</option>';
  for (const v of vs) {
    const o = document.createElement("option");
    o.value = v.name;
    o.textContent = `${v.name} (${v.lang})`;
    if (v.name === cur) o.selected = true;
    setVoice.appendChild(o);
  }
  const hasPl = vs.some((v) => v.lang?.toLowerCase().startsWith("pl"));
  $("#set-note").textContent =
    (hasPl ? "" : "Nie widzę polskiego głosu Windows. Doinstaluj go w Ustawienia > Czas i język > Mowa. ") +
    (voice.sttSupported ? "" : "Rozpoznawanie mowy niedostępne w tym środowisku, czat tekstowy działa.");
}
if ("speechSynthesis" in window) window.speechSynthesis.onvoiceschanged = fillVoices;

async function loadSettings() {
  fillVoices();
  const model = await call<string | null>("get_setting", { key: "model" });
  ($("#set-model") as HTMLInputElement).value = model ?? "";
  $("#key-note").textContent = hasKey
    ? "Klucz zapisany. Wklej nowy, żeby go zmienić."
    : "Klucz trafia do Menedżera poświadczeń Windows, nie do plików aplikacji.";
}

$("#btn-savekey").addEventListener("click", async () => {
  const el = $<HTMLInputElement>("#set-key");
  const v = el.value.trim();
  if (!v) return;
  try {
    await call("set_api_key", { key: v });
    el.value = "";
    await refreshKey();
    $("#key-note").textContent = "Zapisane.";
  } catch (e) {
    $("#key-note").textContent = String(e);
  }
});
$("#btn-savemodel").addEventListener("click", async () => {
  const v = ($("#set-model") as HTMLInputElement).value.trim();
  await call("set_setting", { key: "model", value: v });
});
setTts.addEventListener("change", () => {
  voice.ttsOn = setTts.checked;
  if (!voice.ttsOn) voice.cancelSpeech();
  void call("set_setting", { key: "tts", value: setTts.checked ? "1" : "0" });
});
setVoice.addEventListener("change", () => {
  voice.voiceName = setVoice.value;
  void call("set_setting", { key: "voice", value: setVoice.value });
});
setRate.addEventListener("change", () => {
  voice.rate = parseFloat(setRate.value);
  void call("set_setting", { key: "rate", value: setRate.value });
});

async function refreshKey() {
  hasKey = await call<boolean>("has_api_key");
  statusEl.textContent = hasKey ? "● ONLINE · CLAUDE" : "● BRAK KLUCZA API";
  statusEl.className = "status " + (hasKey ? "ok" : "bad");
}

// ---------- okno ----------
let closing = false;
async function hideToTray() {
  if (closing || !win) return;
  closing = true;
  app.classList.remove("pop");
  app.classList.add("out");
  await sleep(180);
  await win.hide();
  app.classList.remove("out");
  closing = false;
}
$("#btn-close").addEventListener("click", hideToTray);
$("#btn-min").addEventListener("click", () => win?.minimize());
$("#btn-max").addEventListener("click", async () => {
  if (!win) return;
  const fs = await win.isFullscreen();
  await win.setFullscreen(!fs); // pełny ekran przykrywa też pasek zadań
  document.documentElement.classList.toggle("fs", !fs);
});
win?.onFocusChanged(({ payload }) => {
  if (payload && !app.classList.contains("out")) {
    app.classList.remove("pop");
    void app.offsetWidth;
    app.classList.add("pop");
  }
});
window.addEventListener("keydown", (e) => {
  if (e.key === "F11") {
    e.preventDefault();
    $("#btn-max").click();
  }
  if (e.key === "Escape" && document.documentElement.classList.contains("fs")) $("#btn-max").click();
});

// brak menu kontekstowego i przeciągania poza czatem
window.addEventListener("contextmenu", (e) => {
  if (!(e.target as HTMLElement).closest(".selectable, input, textarea")) e.preventDefault();
});
window.addEventListener("dragstart", (e) => e.preventDefault());

// ---------- start ----------
(async function init() {
  await refreshKey();

  const [tts, vname, rate] = await Promise.all([
    call<string | null>("get_setting", { key: "tts" }),
    call<string | null>("get_setting", { key: "voice" }),
    call<string | null>("get_setting", { key: "rate" }),
  ]);
  voice.ttsOn = tts !== "0";
  setTts.checked = voice.ttsOn;
  voice.voiceName = vname ?? "";
  if (rate) {
    voice.rate = parseFloat(rate) || 1;
    setRate.value = String(voice.rate);
  }
  fillVoices();

  const past = await call<Msg[]>("load_history", { limit: 30 });
  for (const m of past) {
    addMsg(m.role === "user" ? "me" : "ai", m.content);
    history.push(m);
  }
  if (!hasKey) {
    addMsg("ai", "Cześć, jestem Jarvis. Żebym mógł myśleć, wejdź w Ustawienia (ikona po prawej na górze) i wklej klucz API Claude.");
  } else if (!past.length) {
    addMsg("ai", "Cześć, tu Jarvis. Napisz do mnie albo włącz mikrofon i po prostu mów.");
  }
  setUi("idle");
})();
