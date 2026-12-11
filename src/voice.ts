// STT: natywne rozpoznawanie mowy Windows (Rust), TTS: SpeechSynthesis (głosy Windows).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type VoiceState = "idle" | "listening" | "speaking";
const inTauri = "__TAURI_INTERNALS__" in window;

export class Voice {
  micOn = false;
  ttsOn = true;
  rate = 1;
  voiceName = "";

  onFinal: (text: string) => void = () => {};
  onInterim: (text: string) => void = () => {};
  onState: (s: VoiceState) => void = () => {};
  onError: (msg: string) => void = () => {};
  onMicChange: (on: boolean) => void = () => {};
  onLevel: (l: number) => void = () => {}; // poziom głosu Jarvisa
  onUserLevel: (l: number) => void = () => {}; // poziom Twojego głosu

  private speaking = false;
  private starting = false;
  private pulse = 0;
  private stream: MediaStream | null = null;
  private ctx: AudioContext | null = null;
  private meter = 0;
  private metered = false;

  constructor() {
    if (!inTauri) return;
    listen<{ text: string }>("stt-result", (e) => {
      if (this.micOn && !this.speaking) this.onFinal(e.payload.text);
    });
    listen<{ text: string }>("stt-hypothesis", (e) => {
      if (!this.micOn || this.speaking) return;
      this.onInterim(e.payload.text);
      if (!this.metered) this.onUserLevel(0.35 + Math.random() * 0.55);
    });
    listen("stt-ended", () => {
      if (this.micOn && !this.speaking) setTimeout(() => void this.start(), 300);
    });
  }

  async setMic(on: boolean) {
    this.micOn = on;
    this.onMicChange(on);
    if (on) {
      await this.start();
      void this.startMeter();
    } else {
      await this.stop();
      this.stopMeter();
    }
  }

  private state(): VoiceState {
    return this.speaking ? "speaking" : this.micOn ? "listening" : "idle";
  }

  private async start() {
    if (!inTauri || !this.micOn || this.speaking || this.starting) return;
    this.starting = true;
    try {
      await invoke("stt_start");
      this.onState(this.state());
    } catch (e) {
      this.micOn = false;
      this.onMicChange(false);
      this.stopMeter();
      this.onError(String(e));
    } finally {
      this.starting = false;
    }
  }

  private async stop() {
    if (inTauri) {
      try {
        await invoke("stt_stop");
      } catch {}
    }
    this.onState(this.state());
  }

  // poziom Twojego głosu z mikrofonu (tylko do wizualizacji)
  private async startMeter() {
    if (this.stream || !navigator.mediaDevices?.getUserMedia) return;
    try {
      this.stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      this.ctx = new AudioContext();
      const src = this.ctx.createMediaStreamSource(this.stream);
      const an = this.ctx.createAnalyser();
      an.fftSize = 256;
      src.connect(an);
      const buf = new Uint8Array(an.fftSize);
      this.metered = true;
      this.meter = window.setInterval(() => {
        if (this.speaking) return this.onUserLevel(0);
        an.getByteTimeDomainData(buf);
        let sum = 0;
        for (const b of buf) sum += ((b - 128) / 128) ** 2;
        this.onUserLevel(Math.min(1, Math.sqrt(sum / buf.length) * 7));
      }, 60);
    } catch {
      this.metered = false; // bez zgody w przeglądarce zostaje animacja z rozpoznawania
    }
  }

  private stopMeter() {
    clearInterval(this.meter);
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    void this.ctx?.close();
    this.ctx = null;
    this.metered = false;
    this.onUserLevel(0);
  }

  voices(): SpeechSynthesisVoice[] {
    return window.speechSynthesis?.getVoices?.() ?? [];
  }

  private pickVoice(): SpeechSynthesisVoice | undefined {
    const all = this.voices();
    return (
      all.find((v) => v.name === this.voiceName) ||
      all.find((v) => v.lang?.toLowerCase().startsWith("pl")) ||
      undefined
    );
  }

  speak(text: string) {
    if (!this.ttsOn || !("speechSynthesis" in window)) return;
    const clean = text.replace(/[*_`#>~]/g, "").replace(/\s+/g, " ").trim();
    if (!clean) return;
    this.cancelSpeech();
    const u = new SpeechSynthesisUtterance(clean);
    u.lang = "pl-PL";
    u.rate = this.rate;
    const v = this.pickVoice();
    if (v) {
      u.voice = v;
      u.lang = v.lang;
    }
    u.onstart = () => {
      this.speaking = true;
      void this.stop(); // nie słuchaj własnego głosu
      this.onState("speaking");
      this.pulse = window.setInterval(() => this.onLevel(0.25 + Math.random() * 0.65), 90);
    };
    const done = () => {
      clearInterval(this.pulse);
      this.onLevel(0);
      this.speaking = false;
      this.onState(this.state());
      if (this.micOn) void this.start();
    };
    u.onend = done;
    u.onerror = done;
    window.speechSynthesis.speak(u);
  }

  cancelSpeech() {
    if ("speechSynthesis" in window) window.speechSynthesis.cancel();
  }

  get isSpeaking() {
    return this.speaking;
  }
}
