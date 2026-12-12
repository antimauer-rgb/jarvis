// Głos: STT (nagrywanie + Whisper) i TTS (Piper) działają w Rust, tutaj tylko zdarzenia i sterowanie.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type VoiceState = "idle" | "listening" | "speaking";
const inTauri = "__TAURI_INTERNALS__" in window;

export class Voice {
  micOn = false;
  ttsOn = true;
  packReady = false; // Piper + wybrany głos są zainstalowane
  micDevice: string | null = null;

  onFinal: (text: string) => void = () => {};
  onState: (s: VoiceState) => void = () => {};
  onError: (msg: string) => void = () => {};
  onMicChange: (on: boolean) => void = () => {};
  onLevel: (l: number) => void = () => {}; // poziom głosu Jarvisa
  onUserLevel: (l: number) => void = () => {}; // poziom Twojego głosu
  onBusy: (busy: boolean) => void = () => {}; // Whisper rozpoznaje

  private speaking = false;
  private fbTimer = 0;

  constructor() {
    if (!inTauri) return;
    listen<{ text: string }>("stt-result", (e) => {
      if (this.micOn) this.onFinal(e.payload.text);
    });
    listen<{ level: number }>("mic-level", (e) => this.onUserLevel(e.payload.level));
    listen<{ busy: boolean }>("stt-busy", (e) => this.onBusy(e.payload.busy));
    listen<{ message: string }>("stt-error", (e) => this.onError(e.payload.message));
    listen<{ message: string }>("tts-error", (e) => this.onError(e.payload.message));
    listen<{ level: number }>("tts-level", (e) => this.onLevel(e.payload.level));
    listen("tts-start", () => {
      this.speaking = true;
      this.onState("speaking");
    });
    listen("tts-end", () => {
      this.speaking = false;
      this.onState(this.micOn ? "listening" : "idle");
    });
  }

  async setMic(on: boolean) {
    if (!inTauri) return;
    if (on) {
      try {
        await invoke("mic_start", { device: this.micDevice });
        this.micOn = true;
        this.onMicChange(true);
        this.onState(this.speaking ? "speaking" : "listening");
      } catch (e) {
        this.micOn = false;
        this.onMicChange(false);
        this.onError(String(e));
      }
    } else {
      this.micOn = false;
      this.onMicChange(false);
      try {
        await invoke("mic_stop");
      } catch {}
      this.onUserLevel(0);
      this.onState(this.speaking ? "speaking" : "idle");
    }
  }

  /** Po zmianie mikrofonu: uruchom nagrywanie od nowa na nowym urządzeniu. */
  async restartMic() {
    if (!this.micOn) return;
    await this.setMic(true);
  }

  speak(text: string) {
    if (!this.ttsOn || !inTauri) return;
    const clean = text.replace(/[*_`#>~]/g, "").replace(/\s+/g, " ").trim();
    if (!clean) return;
    if (this.packReady) {
      for (const part of splitSentences(clean)) void invoke("tts_speak", { text: part });
    } else {
      this.speakFallback(clean);
    }
  }

  cancelSpeech() {
    if (inTauri) void invoke("tts_stop");
    if ("speechSynthesis" in window) window.speechSynthesis.cancel();
  }

  // awaryjnie, gdy pakiet głosu nie jest pobrany: głos systemowy przeglądarki
  private speakFallback(text: string) {
    if (!("speechSynthesis" in window)) return;
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(text);
    u.lang = "pl-PL";
    const v = window.speechSynthesis.getVoices().find((x) => x.lang?.toLowerCase().startsWith("pl"));
    if (v) u.voice = v;
    u.onstart = () => {
      this.onState("speaking");
      this.fbTimer = window.setInterval(() => this.onLevel(0.25 + Math.random() * 0.6), 90);
    };
    const done = () => {
      clearInterval(this.fbTimer);
      this.onLevel(0);
      this.onState(this.micOn ? "listening" : "idle");
    };
    u.onend = done;
    u.onerror = done;
    window.speechSynthesis.speak(u);
  }
}

/** Dzieli odpowiedź na zdania (pierwsze szybciej gotowe), bardzo krótkie sklejając z następnym. */
function splitSentences(text: string): string[] {
  const raw = text.match(/[^.!?…]+[.!?…]*\s*/g) ?? [text];
  const out: string[] = [];
  let buf = "";
  for (const r of raw) {
    buf += r;
    if (buf.trim().length >= 28) {
      out.push(buf.trim());
      buf = "";
    }
  }
  if (buf.trim()) out.push(buf.trim());
  return out;
}
