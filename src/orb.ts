import * as THREE from "three";

export type OrbState = "idle" | "listening" | "thinking" | "speaking";

/**
 * Model 3D Jarvisa: wirujące wstęgi z punktów (styl "czarna dziura").
 * Obracany myszą o 360°, reaguje na stan (słucha / myśli / mówi).
 */
export class Orb {
  private renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
  private group = new THREE.Group();
  private rings: { pts: THREE.Points; line: THREE.LineLoop; pos: Float32Array; r: number; seed: number; tilt: number }[] = [];
  private state: OrbState = "idle";
  private level = 0; // 0..1, poziom "głośności" (mowa/nasłuch)
  private energy = 0; // wygładzona amplituda
  private spin = 0.12;
  private vx = 0;
  private vy = 0;
  private dragging = false;
  private lastX = 0;
  private lastY = 0;
  private t = 0;
  private raf = 0;
  private readonly N = 26;
  private readonly P = 320;

  constructor(private host: HTMLElement) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.setClearColor(0x000000, 0);
    host.appendChild(this.renderer.domElement);

    this.camera.position.set(0, 0, 5.2);
    this.scene.add(this.group);

    for (let i = 0; i < this.N; i++) this.addRing(i);
    this.addCore();
    this.addStars();

    this.resize();
    new ResizeObserver(() => this.resize()).observe(host);

    host.addEventListener("pointerdown", (e) => {
      this.dragging = true;
      this.lastX = e.clientX;
      this.lastY = e.clientY;
      host.setPointerCapture(e.pointerId);
    });
    host.addEventListener("pointermove", (e) => {
      if (!this.dragging) return;
      this.vy += (e.clientX - this.lastX) * 0.0016;
      this.vx += (e.clientY - this.lastY) * 0.0016;
      this.lastX = e.clientX;
      this.lastY = e.clientY;
    });
    const end = () => (this.dragging = false);
    host.addEventListener("pointerup", end);
    host.addEventListener("pointercancel", end);

    this.loop();
  }

  setState(s: OrbState) {
    this.state = s;
  }
  setLevel(l: number) {
    this.level = Math.max(0, Math.min(1, l));
  }

  private addRing(i: number) {
    const pos = new Float32Array(this.P * 3);
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
    const pink = i % 4 === 0;
    const color = new THREE.Color(pink ? 0xff3fe0 : 0xffffff);
    const op = 0.95 - (i / this.N) * 0.6;
    const pts = new THREE.Points(
      geo,
      new THREE.PointsMaterial({ color, size: 0.017, transparent: true, opacity: op, blending: THREE.AdditiveBlending, depthWrite: false })
    );
    const line = new THREE.LineLoop(
      geo,
      new THREE.LineBasicMaterial({ color, transparent: true, opacity: op * 0.3, blending: THREE.AdditiveBlending, depthWrite: false })
    );
    const holder = new THREE.Group();
    holder.add(pts, line);
    holder.rotation.z = i * 0.27;
    holder.rotation.x = 0.35 + (i % 5) * 0.06;
    this.group.add(holder);
    this.rings.push({ pts, line, pos, r: 0.55 + i * 0.075, seed: i * 1.7, tilt: i });
  }

  private addCore() {
    const hole = new THREE.Mesh(new THREE.CircleGeometry(0.46, 48), new THREE.MeshBasicMaterial({ color: 0x000000 }));
    hole.position.z = 0.02;
    const rim = new THREE.Mesh(
      new THREE.RingGeometry(0.46, 0.5, 64),
      new THREE.MeshBasicMaterial({ color: 0xff2bd6, transparent: true, opacity: 0.85, blending: THREE.AdditiveBlending })
    );
    rim.position.z = 0.03;
    this.scene.add(hole, rim);
  }

  private addStars() {
    const n = 260;
    const p = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) {
      const r = 2.5 + Math.random() * 4;
      const a = Math.random() * Math.PI * 2;
      p[i * 3] = Math.cos(a) * r;
      p[i * 3 + 1] = (Math.random() - 0.5) * 5;
      p[i * 3 + 2] = Math.sin(a) * r * 0.4 - 1;
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(p, 3));
    this.scene.add(new THREE.Points(g, new THREE.PointsMaterial({ color: 0xffffff, size: 0.012, transparent: true, opacity: 0.7 })));
  }

  private resize() {
    const w = Math.max(this.host.clientWidth, 10);
    const h = Math.max(this.host.clientHeight, 10);
    this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h;
    // dopasuj odległość kamery, żeby model mieścił się w wąskich oknach
    this.camera.position.z = this.camera.aspect < 1.1 ? 5.2 / Math.max(this.camera.aspect, 0.6) : 5.2;
    this.camera.updateProjectionMatrix();
  }

  private loop = () => {
    this.raf = requestAnimationFrame(this.loop);
    const dt = 0.016;
    this.t += dt;
    const t = this.t;

    // docelowa amplituda i prędkość obrotu zależnie od stanu
    let amp = 0.04;
    let spin = 0.12;
    if (this.state === "listening") {
      amp = 0.07 + this.level * 0.12 + Math.sin(t * 6) * 0.015;
      spin = 0.2;
    } else if (this.state === "thinking") {
      amp = 0.09 + Math.sin(t * 3) * 0.03;
      spin = 0.9;
    } else if (this.state === "speaking") {
      amp = 0.08 + this.level * 0.22 + Math.abs(Math.sin(t * 9)) * 0.05;
      spin = 0.3;
    }
    this.energy += (amp - this.energy) * 0.08;
    this.spin += (spin - this.spin) * 0.04;

    for (const ring of this.rings) {
      const { pos, r, seed } = ring;
      for (let k = 0; k < this.P; k++) {
        const th = (k / this.P) * Math.PI * 2;
        const wob =
          1 +
          this.energy * Math.sin(3 * th + t * 1.3 + seed) +
          this.energy * 0.6 * Math.sin(5 * th - t * 1.9 + seed * 0.7) +
          0.04 * Math.sin(2 * th + t * 0.6 + seed);
        const rr = r * wob;
        pos[k * 3] = Math.cos(th) * rr;
        pos[k * 3 + 1] = Math.sin(th) * rr * 0.72;
        pos[k * 3 + 2] = Math.sin(2 * th + t * 0.9 + seed) * (0.12 + this.energy * 1.4) * (r / 2);
      }
      (ring.pts.geometry.attributes.position as THREE.BufferAttribute).needsUpdate = true;
    }

    // obrót: stały + bezwładność po przeciągnięciu myszą
    this.group.rotation.z += this.spin * dt;
    this.group.rotation.y += this.vy;
    this.group.rotation.x += this.vx;
    this.vx *= 0.92;
    this.vy *= 0.92;
    if (!this.dragging) {
      // delikatny powrót do pozycji bazowej
      this.group.rotation.x *= 0.995;
      this.group.rotation.y *= 0.995;
    }

    this.renderer.render(this.scene, this.camera);
  };

  dispose() {
    cancelAnimationFrame(this.raf);
    this.renderer.dispose();
  }
}
