import "@fontsource/inter/400.css";
import "@fontsource/inter/500.css";
import "@fontsource/inter/600.css";
import "@fontsource/inter/700.css";
import "./style.css";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Orb, OrbState } from "./orb";
import { Voice } from "./voice";

type Msg = { role: "user" | "assistant"; content: string };
type Item = { id: number; kind: string; content: string; created: number };
type BrainStatus = { cli: string | null; has_key: boolean; workspace: string };

const $ = <T extends HTMLElement>(sel: string) => document.querySelector(sel) as T;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const inTauri = "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) {
    if (cmd === "brain_status") return { cli: null, has_key: false, workspace: "" } as T;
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
const wakeEl = $<HTMLElement>("#wake");
const capUser = $<HTMLElement>("#cap-user");
const capAi = $<HTMLElement>("#cap-ai");

let history: Msg[] = [];
let busy = false;
let ready = false; // jest jakiś działający mózg

// ---------- pomocnicze ----------
const DIRECTIVE = /<<\s*([a-z_]+)\s*(?::\s*([\s\S]*?))?\s*>>/gi;
function clean(raw: string): string {
  return raw
    .replace(/<<[\s\S]*?>>/g, "")
    .replace(/<<[\s\S]*$/, "")
    .replace(/<$/, "")
    .replace(/[ \t]+\n/g, "\n")
    .trim();
}
function tail(s: string, n: number) {
  return s.length <= n ? s : "…" + s.slice(s.length - n).replace(/^\S*\s/, "");
}

let toastTimer = 0;
function toast(text: string) {
  const t = $("#toast");
  t.textContent = text;
  t.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => t.classList.remove("show"), 3200);
}

function beep() {
  try {
    const ctx = new AudioContext();
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.type = "sine";
    o.frequency.value = 880;
    g.gain.setValueAtTime(0.0001, ctx.currentTime);
    g.gain.exponentialRampToValueAtTime(0.12, ctx.currentTime + 0.02);
    g.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 0.22);
    o.connect(g).connect(ctx.destination);
    o.start();
    o.stop(ctx.currentTime + 0.25);
    setTimeout(() => ctx.close(), 400);
  } catch {}
}

// ---------- model 3D + wizualizacje głosu ----------
const orb = new Orb($("#orb"));

const uwave = $<HTMLElement>("#uwave");
uwave.innerHTML = "<i></i>".repeat(9);
const ubars = Array.from(uwave.children) as HTMLElement[];
let userLevel = 0;
let userShown = 0;
setInterval(() => {
  userShown += (userLevel - userShown) * 0.5;
  userLevel *= 0.78;
  const t = Date.now() / 120;
  ubars.forEach((b, i) => {
    const shape = 0.45 + 0.55 * Math.abs(Math.sin(i * 0.9 + t));
    b.style.height = `${5 + userShown * 26 * shape}px`;
  });
}, 60);

type UiState = "idle" | "listening" | "thinking" | "speaking";
const LABELS: Record<UiState, string> = { idle: "Gotowy", listening: "Słucham", thinking: "Myślę…", speaking: "Mówię" };
function setUi(s: UiState) {
  stateLabel.textContent = LABELS[s];
  orb.setState(s as OrbState);
  if (s !== "speaking") orb.setLevel(0);
}

// ---------- wake word ----------
const WAKE = /(?<![\p{L}])(jarvis|jarwis|dżarwis|czarwis|harvis|jarviś|jarwiś|jervis|dżerwis|jarwisie)\p{L}*/iu;
const AWAKE_MS = 45_000;
let awakeUntil = 0;
const isAwake = () => Date.now() < awakeUntil;

function updateWake() {
  if (!voice.micOn) {
    wakeEl.textContent = "Mikrofon wyłączony";
    wakeEl.classList.remove("live");
  } else if (isAwake()) {
    wakeEl.textContent = "Rozmowa aktywna, mów swobodnie";
    wakeEl.classList.add("live");
  } else {
    wakeEl.textContent = "Powiedz „Jarvis”, żeby zacząć";
    wakeEl.classList.remove("live");
  }
}
setInterval(updateWake, 500);

let userCapTimer = 0;
function showUserCaption(t: string, hold = 0) {
  capUser.textContent = t;
  clearTimeout(userCapTimer);
  if (hold) userCapTimer = window.setTimeout(() => (capUser.textContent = ""), hold);
}

function onHeard(raw: string) {
  const t = raw.trim();
  if (!t) return;
  const m = WAKE.exec(t);
  if (m) {
    awakeUntil = Date.now() + AWAKE_MS;
    updateWake();
    const rest = (t.slice(0, m.index) + " " + t.slice(m.index + m[0].length))
      .replace(/^[\s,.:;!?-]+|[\s,.:;!?-]+$/g, "")
      .trim();
    if (rest.length < 2) {
      beep();
      showUserCaption("Słucham…", 1800);
      return;
    }
    showUserCaption(rest, 2500);
    void send(rest, { voice: true });
    return;
  }
  if (isAwake()) {
    showUserCaption(t, 2500);
    void send(t, { voice: true });
  } else {
    showUserCaption("", 0); // nie do mnie: ignoruję
  }
}

// ---------- głos ----------
const voice = new Voice();
const micBtn = $<HTMLButtonElement>("#btn-mic");

voice.onMicChange = (on) => {
  micBtn.classList.toggle("off", !on);
  micBtn.title = on ? "Mikrofon włączony (kliknij, by wyciszyć)" : "Mikrofon wyłączony";
  void call("set_setting", { key: "mic", value: on ? "1" : "0" });
  if (!on) awakeUntil = 0;
  updateWake();
};
voice.onState = (s) => {
  if (busy && s !== "speaking") return;
  setUi(s);
};
voice.onLevel = (l) => orb.setLevel(l);
voice.onUserLevel = (l) => {
  userLevel = Math.max(userLevel, l);
};
voice.onError = (m) => {
  addMsg("sys err", m);
  toast(m);
};
voice.onInterim = (t) => {
  if (isAwake() || WAKE.test(t)) showUserCaption(t);
};
voice.onFinal = (t) => onHeard(t);
micBtn.addEventListener("click", () => void voice.setMic(!voice.micOn));
listen("toggle-mic", () => void voice.setMic(!voice.micOn));

// ---------- czat ----------
function addMsg(cls: string, text: string): HTMLDivElement {
  const d = document.createElement("div");
  d.className = `msg ${cls}`;
  d.textContent = text;
  log.appendChild(d);
  log.scrollTop = log.scrollHeight;
  return d;
}

let rawReply = "";
let streamEl: HTMLDivElement | null = null;
let pendingUser: string | null = null;
const cur = (): HTMLDivElement | null => streamEl;
let capFadeTimer = 0;

function showAiCaption(text: string) {
  clearTimeout(capFadeTimer);
  capAi.classList.remove("fade");
  capAi.textContent = tail(text, 160);
}
function fadeAiCaption(afterMs: number) {
  clearTimeout(capFadeTimer);
  capFadeTimer = window.setTimeout(() => capAi.classList.add("fade"), afterMs);
}

listen<{ text: string }>("chat-delta", (e) => {
  rawReply += e.payload.text;
  const c = clean(rawReply);
  if (!c) return; // np. samo <<ignore>>
  if (!streamEl) {
    if (pendingUser !== null) {
      addMsg("me", pendingUser);
      pendingUser = null;
    }
    streamEl = addMsg("ai typing", "");
  }
  streamEl.textContent = c;
  log.scrollTop = log.scrollHeight;
  showAiCaption(c);
});
const TOOL_LABEL: Record<string, string> = {
  remember: "zapisuję w pamięci",
  recall: "przeszukuję pamięć",
  learn: "uczę się",
  Read: "czytam plik",
  Write: "zapisuję plik",
  Edit: "edytuję plik",
  Glob: "szukam plików",
  Grep: "szukam w plikach",
  WebSearch: "szukam w sieci",
  WebFetch: "czytam stronę",
  Bash: "wykonuję polecenie",
};
listen<{ name: string }>("chat-tool", (e) => {
  if (pendingUser !== null) {
    addMsg("me", pendingUser);
    pendingUser = null;
  }
  addMsg("sys", `· ${TOOL_LABEL[e.payload.name] ?? e.payload.name} ·`);
});

async function runDirectives(raw: string) {
  const re = new RegExp(DIRECTIVE.source, "gi");
  let m: RegExpExecArray | null;
  while ((m = re.exec(raw))) {
    const name = m[1].toLowerCase();
    const arg = (m[2] ?? "").trim();
    try {
      switch (name) {
        case "open":
          if (arg) toast(await call<string>("open_target", { target: arg }));
          break;
        case "map":
          if (arg) await showMap(arg);
          break;
        case "ui":
          await uiCommand(arg.toLowerCase());
          break;
        case "remember":
          if (arg) await call("remember_cmd", { kind: "fakt", content: arg });
          break;
        case "learn": {
          const [topic, ...rest] = arg.split("|");
          if (topic && rest.length) await call("learn_cmd", { topic: topic.trim(), content: rest.join("|").trim() });
          break;
        }
      }
    } catch (e) {
      toast(String(e));
    }
  }
}

async function uiCommand(cmd: string) {
  switch (cmd) {
    case "fullscreen":
      await setFullscreen(true);
      break;
    case "windowed":
      await setFullscreen(false);
      break;
    case "hide":
      await sleep(1200);
      await hideToTray();
      break;
    case "mic_off":
      await voice.setMic(false);
      break;
    case "clear":
      await clearChat();
      break;
    case "chat":
    case "core":
      showView("core");
      break;
    case "map":
    case "memory":
    case "knowledge":
    case "settings":
      showView(cmd);
      break;
  }
}

async function send(text: string, opts: { voice?: boolean } = {}) {
  text = text.trim();
  if (!text || busy) return;
  if (!ready) {
    addMsg("sys err", "Jarvis nie ma jeszcze mózgu. Otwórz Ustawienia i sprawdź sekcję „Mózg”.");
    return;
  }
  busy = true;
  voice.cancelSpeech();
  const isVoice = !!opts.voice;
  history.push({ role: "user", content: isVoice ? `[głos] ${text}` : text });
  if (isVoice) pendingUser = text;
  else addMsg("me", text);
  setUi("thinking");
  rawReply = "";
  streamEl = null;
  let reply = "";
  try {
    reply = await call<string>("send_message", {
      history: history.slice(-24),
      now: new Date().toLocaleString("pl-PL", { dateStyle: "full", timeStyle: "short" }),
    });
  } catch (e) {
    cur()?.classList.remove("typing");
    history.pop();
    busy = false;
    pendingUser = null;
    setUi(voice.micOn ? "listening" : "idle");
    addMsg("sys err", String(e));
    return;
  }

  cur()?.classList.remove("typing");
  const spoken = clean(reply);
  const ignored = /<<\s*ignore\s*>>/i.test(reply) && !spoken;

  if (ignored) {
    // to nie było do Jarvisa: wycofaj wiadomość i nic nie mów
    history.pop();
    pendingUser = null;
    busy = false;
    capAi.textContent = "";
    setUi(voice.micOn ? "listening" : "idle");
    return;
  }

  if (pendingUser !== null) {
    addMsg("me", pendingUser);
    pendingUser = null;
  }
  if (!streamEl && spoken) addMsg("ai", spoken);
  void call("save_message", { role: "user", content: text });
  if (spoken) {
    history.push({ role: "assistant", content: spoken });
    void call("save_message", { role: "assistant", content: spoken });
    showAiCaption(spoken);
  }
  if (isVoice) awakeUntil = Date.now() + AWAKE_MS;
  busy = false;
  setUi(voice.micOn ? "listening" : "idle");
  if (spoken) {
    voice.speak(spoken);
    fadeAiCaption(Math.max(6000, spoken.length * 90));
  }
  void runDirectives(reply);
  streamEl = null;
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
async function clearChat() {
  history = [];
  log.innerHTML = "";
  capAi.textContent = "";
  await call("clear_history");
  addMsg("sys", "Rozmowa wyczyszczona. Pamięć długoterminowa zostaje.");
}
$("#chip-clear").addEventListener("click", () => void clearChat());

// ---------- widoki ----------
const icons = document.querySelectorAll<HTMLButtonElement>(".ico");
function showView(name: string) {
  icons.forEach((b) => b.classList.toggle("on", b.dataset.view === name));
  document.querySelectorAll<HTMLElement>(".view").forEach((v) => {
    const on = v.id === `view-${name}`;
    if (on && !v.classList.contains("active")) v.classList.add("active");
    else if (!on) v.classList.remove("active");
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
  if (!ready) {
    out.textContent = "Najpierw skonfiguruj mózg w Ustawieniach.";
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

// ---------- mapa (OpenStreetMap, bez klucza) ----------
const mapFrame = $<HTMLIFrameElement>("#map-frame");
async function showMap(query: string) {
  showView("map");
  ($("#map-q") as HTMLInputElement).value = query;
  $("#map-note").textContent = "Szukam…";
  try {
    const r = await fetch(`https://nominatim.openstreetmap.org/search?format=json&limit=1&q=${encodeURIComponent(query)}`);
    const j = (await r.json()) as { lat: string; lon: string; display_name: string; boundingbox: string[] }[];
    if (!j.length) {
      $("#map-note").textContent = `Nie znalazłem: ${query}`;
      return;
    }
    const [s, n, w, e] = j[0].boundingbox;
    mapFrame.src = `https://www.openstreetmap.org/export/embed.html?bbox=${w},${s},${e},${n}&layer=mapnik&marker=${j[0].lat},${j[0].lon}`;
    $("#map-note").textContent = j[0].display_name;
  } catch {
    $("#map-note").textContent = "Mapa wymaga internetu.";
  }
}
$("#map-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const q = ($("#map-q") as HTMLInputElement).value.trim();
  if (q) void showMap(q);
});

// ---------- ustawienia ----------
const setTts = $<HTMLInputElement>("#set-tts");
const setVoice = $<HTMLSelectElement>("#set-voice");
const setRate = $<HTMLInputElement>("#set-rate");

function fillVoices() {
  const vs = voice.voices();
  const current = voice.voiceName;
  setVoice.innerHTML = '<option value="">Automatycznie (polski)</option>';
  for (const v of vs) {
    const o = document.createElement("option");
    o.value = v.name;
    o.textContent = `${v.name} (${v.lang})`;
    if (v.name === current) o.selected = true;
    setVoice.appendChild(o);
  }
  const hasPl = vs.some((v) => v.lang?.toLowerCase().startsWith("pl"));
  $("#set-note").textContent =
    (hasPl ? "" : "Nie widzę polskiego głosu Windows. Doinstaluj go: Ustawienia > Czas i język > Mowa. ") +
    "Rozpoznawanie mowy używa Windows: włącz „Rozpoznawanie mowy online” (Prywatność > Mowa) i dostęp aplikacji klasycznych do mikrofonu.";
}
if ("speechSynthesis" in window) window.speechSynthesis.onvoiceschanged = fillVoices;

async function refreshBrain() {
  const b = await call<BrainStatus>("brain_status");
  const brain = (await call<string | null>("get_setting", { key: "brain" })) ?? "auto";
  ready = brain === "api" ? b.has_key : brain === "cli" ? !!b.cli : b.has_key || !!b.cli;
  statusEl.textContent = ready ? (b.has_key && brain !== "cli" ? "Claude · API" : "Claude Code") : "Brak mózgu";
  statusEl.className = "status " + (ready ? "ok" : "bad");
  return b;
}

async function loadSettings() {
  fillVoices();
  const b = await refreshBrain();
  $("#brain-status").textContent =
    `Claude Code: ${b.cli ? "znaleziony" : "nie znaleziony"} · klucz API: ${b.has_key ? "jest" : "brak"} · folder roboczy Jarvisa: ${b.workspace}`;
  ($("#set-brain") as HTMLSelectElement).value = (await call<string | null>("get_setting", { key: "brain" })) ?? "auto";
  ($("#set-climodel") as HTMLInputElement).value = (await call<string | null>("get_setting", { key: "cli_model" })) ?? "";
  ($("#set-model") as HTMLInputElement).value = (await call<string | null>("get_setting", { key: "model" })) ?? "";
  ($("#set-full") as HTMLInputElement).checked = (await call<string | null>("get_setting", { key: "full_access" })) === "1";
  $("#key-note").textContent = b.has_key
    ? "Klucz zapisany. Wklej nowy, żeby go zmienić."
    : "Klucz trafia do Menedżera poświadczeń Windows i zostaje po aktualizacjach.";
}

$("#set-brain").addEventListener("change", async (e) => {
  await call("set_setting", { key: "brain", value: (e.target as HTMLSelectElement).value });
  await refreshBrain();
});
$("#btn-savecli").addEventListener("click", async () => {
  await call("set_setting", { key: "cli_model", value: ($("#set-climodel") as HTMLInputElement).value.trim() });
  toast("Zapisano");
});
$("#set-full").addEventListener("change", async (e) => {
  await call("set_setting", { key: "full_access", value: (e.target as HTMLInputElement).checked ? "1" : "0" });
});
$("#btn-savekey").addEventListener("click", async () => {
  const el = $<HTMLInputElement>("#set-key");
  const v = el.value.trim();
  if (!v) return;
  try {
    await call("set_api_key", { key: v });
    el.value = "";
    await loadSettings();
    $("#key-note").textContent = "Zapisane.";
  } catch (e) {
    $("#key-note").textContent = String(e);
  }
});
$("#btn-savemodel").addEventListener("click", async () => {
  await call("set_setting", { key: "model", value: ($("#set-model") as HTMLInputElement).value.trim() });
  toast("Zapisano");
});
$("#btn-test").addEventListener("click", () => {
  showView("core");
  void send("Sprawdzam, czy działasz. Odpowiedz jednym krótkim zdaniem.");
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
async function setFullscreen(on: boolean) {
  if (!win) return;
  await win.setFullscreen(on); // pełny ekran przykrywa też pasek zadań
  document.documentElement.classList.toggle("fs", on);
}
$("#btn-close").addEventListener("click", hideToTray);
$("#btn-min").addEventListener("click", () => win?.minimize());
$("#btn-max").addEventListener("click", async () => {
  if (!win) return;
  await setFullscreen(!(await win.isFullscreen()));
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
  if (e.key === "Escape" && document.documentElement.classList.contains("fs")) void setFullscreen(false);
});
window.addEventListener("contextmenu", (e) => {
  if (!(e.target as HTMLElement).closest(".selectable, input, textarea")) e.preventDefault();
});
window.addEventListener("dragstart", (e) => e.preventDefault());

// ---------- start ----------
(async function init() {
  await refreshBrain();

  const [tts, vname, rate, mic] = await Promise.all([
    call<string | null>("get_setting", { key: "tts" }),
    call<string | null>("get_setting", { key: "voice" }),
    call<string | null>("get_setting", { key: "rate" }),
    call<string | null>("get_setting", { key: "mic" }),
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
  if (!ready) {
    addMsg(
      "ai",
      "Cześć, jestem Jarvis. Nie mam jeszcze mózgu: zaloguj Claude Code (w terminalu: claude, potem /login) albo wklej klucz API w Ustawieniach."
    );
  } else if (!past.length) {
    addMsg("ai", "Cześć, tu Jarvis. Napisz do mnie albo włącz mikrofon i powiedz „Jarvis”.");
  }
  setUi("idle");
  updateWake();
  if (mic === "1") void voice.setMic(true);
})();
