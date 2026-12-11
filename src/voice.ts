// STT: Web Speech API (rozpoznawanie mowy w WebView2), TTS: SpeechSynthesis (głosy Windows).

type VoiceState = "idle" | "listening" | "speaking";

const SRClass: any = (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;

export class Voice {
  micOn = false;
  ttsOn = true;
  rate = 1;
  voiceName = "";
  readonly sttSupported = !!SRClass;

  onFinal: (text: string) => void = () => {};
  onState: (s: VoiceState) => void = () => {};
  onError: (msg: string) => void = () => {};
  onMicChange: (on: boolean) => void = () => {};
  onLevel: (l: number) => void = () => {};

  private rec: any = null;
  private speaking = false;
  private pulse = 0;

  setMic(on: boolean) {
    if (on && !this.sttSupported) {
      this.onError("Rozpoznawanie mowy nie jest dostępne w tym oknie. Pisz na czacie.");
      this.micOn = false;
      this.onMicChange(false);
      return;
    }
    this.micOn = on;
    this.onMicChange(on);
    if (on) this.start();
    else this.stop();
  }

  private state(): VoiceState {
    return this.speaking ? "speaking" : this.micOn ? "listening" : "idle";
  }

  private start() {
    if (this.rec || this.speaking || !this.micOn) return;
    const r = new SRClass();
    r.lang = "pl-PL";
    r.interimResults = false;
    r.continuous = false;
    r.onresult = (e: any) => {
      const res = e.results[e.results.length - 1];
      const t = (res?.[0]?.transcript ?? "").trim();
      if (t) this.onFinal(t);
    };
    r.onerror = (e: any) => {
      const err = e?.error;
      if (err === "not-allowed" || err === "service-not-allowed") {
        this.micOn = false;
        this.onMicChange(false);
        this.onError("Brak zgody na mikrofon albo rozpoznawanie mowy jest zablokowane. Sprawdź uprawnienia mikrofonu w Windows.");
      } else if (err === "network") {
        this.micOn = false;
        this.onMicChange(false);
        this.onError("Rozpoznawanie mowy potrzebuje internetu i nie mogło się połączyć.");
      }
    };
    r.onend = () => {
      this.rec = null;
      if (this.micOn && !this.speaking) setTimeout(() => this.start(), 250);
      else this.onState(this.state());
    };
    this.rec = r;
    try {
      r.start();
      this.onState("listening");
    } catch {
      this.rec = null;
    }
  }

  private stop() {
    const r = this.rec;
    this.rec = null;
    try {
      r?.abort();
    } catch {}
    this.onState(this.state());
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
    const clean = text
      .replace(/[*_`#>~]/g, "")
      .replace(/\s+/g, " ")
      .trim();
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
      this.stop(); // nie słuchaj własnego głosu
      this.onState("speaking");
      this.pulse = window.setInterval(() => this.onLevel(0.25 + Math.random() * 0.6), 90);
    };
    const done = () => {
      clearInterval(this.pulse);
      this.onLevel(0);
      this.speaking = false;
      this.onState(this.state());
      if (this.micOn) this.start();
    };
    u.onend = done;
    u.onerror = done;
    window.speechSynthesis.speak(u);
  }

  /** Przerwij mówienie (np. gdy user zaczyna pisać albo mówić). */
  cancelSpeech() {
    if ("speechSynthesis" in window) window.speechSynthesis.cancel();
  }
}
