// The two eyes, and a ring that moves with whoever is talking.

const COLORS = {
  idle: [104, 136, 180],
  listening: [64, 156, 255],
  thinking: [235, 240, 248],
  speaking: [72, 226, 232],
  confirming: [255, 176, 32],
  offline: [134, 142, 155],
};

const still = matchMedia("(prefers-reduced-motion: reduce)");

export class Face {
  mood = "idle";
  /// Tells how loud the voice is now, from 0 to 1.
  level = () => 0;

  #canvas;
  #pen;
  #color = [...COLORS.idle];
  #loudness = 0;
  #blink = 3;
  #time = 0;
  #last = 0;

  constructor(canvas) {
    this.#canvas = canvas;
    this.#pen = canvas.getContext("2d");
    requestAnimationFrame((time) => this.#draw(time));
  }

  #draw(milliseconds) {
    requestAnimationFrame((time) => this.#draw(time));
    const step = Math.min((milliseconds - this.#last) / 1000, 0.05);
    this.#last = milliseconds;
    this.#time += step;

    const target = COLORS[this.mood];
    this.#color = this.#color.map((value, i) => value + (target[i] - value) * Math.min(step * 6, 1));
    const level = Math.min(Math.max(this.level(), 0), 1);
    // Rises with the syllable, and falls more slowly.
    this.#loudness += (level - this.#loudness) * Math.min(step * (level > this.#loudness ? 22 : 7), 1);

    const { clientWidth: width, clientHeight: height } = this.#canvas;
    const scale = Math.min(devicePixelRatio || 1, 2);
    if (this.#canvas.width !== Math.round(width * scale) || this.#canvas.height !== Math.round(height * scale)) {
      this.#canvas.width = Math.round(width * scale);
      this.#canvas.height = Math.round(height * scale);
    }
    const pen = this.#pen;
    pen.setTransform(scale, 0, 0, scale, 0, 0);
    pen.clearRect(0, 0, width, height);
    pen.translate(width / 2, height / 2);
    const radius = Math.min(width, height) * 0.33;
    if (radius > 0) {
      this.#rings(pen, radius);
      this.#eyes(pen, radius, step);
    }
  }

  #paint(alpha) {
    const [r, g, b] = this.#color.map(Math.round);
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }

  #rings(pen, radius) {
    const motion = still.matches ? 0 : 1;
    const breath = Math.sin(this.#time * 1.4) * 0.008 * motion;
    for (let layer = 2; layer >= 0; layer--) {
      const reach = this.#loudness * (0.1 + layer * 0.07);
      const base = radius * (1 + breath + layer * 0.035 * (0.4 + this.#loudness * 2));
      pen.beginPath();
      for (let i = 0; i <= 120; i++) {
        const angle = (i / 120) * Math.PI * 2;
        const speed = this.#time * motion * (1.6 + layer * 0.5);
        const wave =
          Math.sin(angle * 3 + speed) * 0.5 +
          Math.sin(angle * 5 - speed * 1.3 + layer) * 0.3 +
          Math.sin(angle * 2 + speed * 0.7 + layer * 2) * 0.2;
        const distance = base * (1 + wave * reach + this.#loudness * 0.06);
        pen.lineTo(Math.cos(angle) * distance, Math.sin(angle) * distance);
      }
      pen.closePath();
      if (layer === 0) {
        pen.fillStyle = this.#paint(0.05 + this.#loudness * 0.07);
        pen.fill();
      }
      pen.lineWidth = layer === 0 ? 3 : 1.5;
      pen.strokeStyle = this.#paint([0.95, 0.4, 0.18][layer]);
      pen.stroke();
    }
    if (this.mood === "thinking") {
      const start = this.#time * 3.2 * (motion || 0.3);
      pen.beginPath();
      pen.arc(0, 0, radius * 1.13, start, start + 1.1);
      pen.lineWidth = 4;
      pen.lineCap = "round";
      pen.strokeStyle = this.#paint(1);
      pen.stroke();
    }
  }

  #eyes(pen, radius, step) {
    this.#blink -= step;
    if (this.#blink < -0.16) this.#blink = 2.5 + Math.random() * 3.5;
    let open = this.#blink < 0 ? Math.abs(this.#blink + 0.08) / 0.08 : 1;
    let look = 0;
    if (this.mood === "thinking" && !still.matches) look = Math.sin(this.#time * 1.8) * radius * 0.07;
    if (this.mood === "listening") open *= 1.1;
    if (this.mood === "speaking") open *= 1 - this.#loudness * 0.22;
    if (this.mood === "offline") open = 0.12;
    const width = radius * 0.24;
    const height = Math.max(radius * 0.5 * open, radius * 0.05);
    pen.fillStyle = this.#paint(1);
    for (const side of [-1, 1]) {
      pen.beginPath();
      pen.roundRect(side * radius * 0.32 - width / 2 + look, -height / 2, width, height, Math.min(width, height) / 2);
      pen.fill();
    }
  }
}
