const TINTS = {
  idle: [[0.8, 0.88, 1.0], [1.0, 0.97, 0.99]],
  listening: [[0.55, 0.82, 1.0], [0.86, 1.0, 0.98]],
  thinking: [[0.74, 0.7, 1.0], [0.97, 0.9, 1.0]],
  speaking: [[1.0, 0.74, 0.88], [0.86, 0.86, 1.0]],
  confirming: [[1.0, 0.72, 0.36], [1.0, 0.92, 0.7]],
  muted: [[0.66, 0.7, 0.78], [0.86, 0.88, 0.92]],
  offline: [[0.4, 0.42, 0.46], [0.5, 0.51, 0.55]],
};

const LIFE = { idle: 0.85, listening: 1, thinking: 1.05, speaking: 1.15, confirming: 1, muted: 0.6, offline: 0.3 };

const VERTEX = `
attribute vec2 corner;
void main() { gl_Position = vec4(corner, 0.0, 1.0); }
`;

const FRAGMENT = `
precision highp float;
uniform vec2 size;
uniform float time, level, life, spin;
uniform vec3 near, far;

const float EDGE = 1.5;

vec2 outline(float angle, float layer) {
  float phase = layer * 0.72;
  float drift = spin * (0.8 + layer * 0.05);
  float swell = 0.75 + 0.25 * sin(time * 0.7 + phase);
  float a = angle * 2.0 + drift + phase * 0.5;
  float b = angle * 3.0 - drift * 1.3 + time * 0.35 + phase * 0.8;
  float c = angle * 4.0 + drift * 1.7 - time * 0.25 + phase * 0.6;
  float d = angle * 7.0 - time * 3.1 + phase * 1.7;
  float e = angle * 5.0 + time * 2.3 - phase * 1.3;
  vec3 slow = vec3(0.046, 0.04, 0.036) * swell * (1.0 + level * 0.9);
  vec2 quick = vec2(0.022, 0.042) * level;
  float radius = 0.95 + level * 0.07 + 0.012 * sin(time * 1.1 + phase)
    + slow.x * sin(a) + slow.y * sin(b) + slow.z * sin(c) + quick.x * sin(d) + quick.y * sin(e);
  float lean = 2.0 * slow.x * cos(a) + 3.0 * slow.y * cos(b) + 4.0 * slow.z * cos(c)
    + 7.0 * quick.x * cos(d) + 5.0 * quick.y * cos(e);
  return vec2(radius, lean / radius);
}

float line(float away, float width) {
  float core = away / width;
  return exp(-core * core) + 0.16 * exp(-away * 26.0);
}

vec3 axis(float k) {
  float a = k * 2.4 + spin * (0.7 + k * 0.09);
  float b = k * 1.7 + time * (0.23 + k * 0.03);
  return normalize(vec3(cos(a) * cos(b), sin(a) * cos(b), sin(b) * 0.9 + 0.12));
}

float strand(vec3 p, vec3 n, float k, float width) {
  float wave = 0.09 * (1.0 + level * 2.0) * sin(p.x * 3.0 + p.y * 2.0 + time * 0.9 + k * 2.0);
  float value = dot(p, n) + wave + 0.16 * sin(k * 3.1);
  vec2 slope = n.xy - n.z * p.xy / (abs(p.z) + 0.05) * sign(p.z);
  return line(abs(value) / max(length(slope), 0.35), width);
}

void main() {
  vec2 view = (gl_FragCoord.xy * 2.0 - size) / min(size.x, size.y) * EDGE;
  float pixel = 2.0 * EDGE / min(size.x, size.y);
  float distance = length(view);
  float angle = atan(view.y, view.x + 0.00001);

  float rings = 0.0, warm = 0.0, reach = 0.0;
  for (int i = 0; i < 9; i++) {
    float layer = float(i);
    vec2 edge = outline(angle, layer);
    reach += edge.x / 9.0;
    float away = abs(distance - edge.x) / sqrt(1.0 + edge.y * edge.y);
    float sweep = 0.5 + 0.5 * sin(angle * 2.0 - time * (0.9 + layer * 0.06) + layer * 1.9);
    float light = line(away, max(0.0065, pixel * 0.9)) * (0.16 + 0.72 * sweep * sweep);
    rings += light;
    warm += light * mod(layer, 2.0);
  }

  float strands = 0.0;
  vec2 q = view / reach;
  float r = dot(q, q);
  if (r < 1.0) {
    float depth = sqrt(1.0 - r);
    float fade = smoothstep(1.0, 0.9, r);
    for (int i = 0; i < 6; i++) {
      float k = float(i);
      vec3 n = axis(k);
      float width = max(0.011, pixel * 1.1);
      float glint = 0.45 + 0.55 * sin(angle + time * 0.8 + k * 1.3);
      strands += strand(vec3(q, depth), n, k, width) * (0.15 + 0.17 * glint) * fade;
      strands += strand(vec3(q, -depth), n, k, width) * 0.07 * fade;
    }
  }

  float body = smoothstep(1.02, 0.96, sqrt(r));
  float rim = body * pow(min(r, 1.0), 2.6) * (0.2 + level * 0.16);
  float heart = body * exp(-r * 3.2) * (0.02 + level * 0.26);
  float around = max(distance - reach, 0.0);
  float halo = (1.0 - body) * (exp(-around * 9.0) * 0.1 + exp(-around * 3.0) * 0.035) * (1.0 + level * 3.0);

  vec3 tint = mix(near, far, 0.5 + 0.5 * sin(angle + time * 0.4));
  vec3 color = mix(near, far, warm / max(rings, 0.001)) * rings * (0.8 + level * 0.5);
  color += tint * strands * (1.0 + level * 1.4);
  color += near * (rim + halo) + mix(near, far, 0.5) * heart;
  color *= life;

  vec2 border = min(gl_FragCoord.xy, size - gl_FragCoord.xy) / min(size.x, size.y);
  color *= smoothstep(0.0, 0.16, border.y) * smoothstep(0.0, 0.1, border.x + 0.04);
  color = 1.0 - exp(-color * 1.25);
  float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
  gl_FragColor = vec4(color + (grain - 0.5) / 255.0 + vec3(0.016, 0.016, 0.024), 1.0);
}
`;

const NAMES = ["size", "time", "level", "life", "spin", "near", "far"];
const SLOW_FRAME = 0.024;
const still = matchMedia("(prefers-reduced-motion: reduce)");

export class Orb {
  mood = "idle";
  level = () => 0;

  #canvas;
  #gl;
  #at = {};
  #loudness = 0;
  #life = 0.3;
  #time = 20;
  #spin = 0;
  #last = 0;
  #frame = 0.016;
  #scale = 2;
  #tints = TINTS.idle.map((tint) => [...tint]);

  constructor(canvas) {
    this.#canvas = canvas;
    canvas.addEventListener("webglcontextlost", (event) => event.preventDefault());
    canvas.addEventListener("webglcontextrestored", () => this.#prepare());
    this.#gl = canvas.getContext("webgl", { antialias: false, alpha: false, powerPreference: "high-performance" });
    if (!this.#gl || !this.#prepare()) {
      canvas.parentElement.classList.add("plain");
      return;
    }
    requestAnimationFrame((now) => this.#draw(now));
  }

  #prepare() {
    const gl = this.#gl;
    const program = gl.createProgram();
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) console.error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return false;
    gl.useProgram(program);
    for (const name of NAMES) this.#at[name] = gl.getUniformLocation(program, name);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const corner = gl.getAttribLocation(program, "corner");
    gl.enableVertexAttribArray(corner);
    gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);
    return true;
  }

  #adapt(elapsed) {
    if (elapsed > 0.2) return;
    this.#frame += (elapsed - this.#frame) * 0.05;
    if (this.#frame > SLOW_FRAME && this.#scale > 0.7) {
      this.#scale *= 0.85;
      this.#frame = 0.016;
    }
  }

  #draw(now) {
    requestAnimationFrame((next) => this.#draw(next));
    const elapsed = (now - this.#last) / 1000;
    this.#last = now;
    this.#adapt(elapsed);
    const step = Math.min(elapsed, 0.05);
    const pace = still.matches ? 0.12 : this.mood === "thinking" ? 2.4 : 1;
    const level = still.matches ? 0 : Math.min(Math.max(this.level(), 0), 1);
    this.#loudness += (level - this.#loudness) * Math.min(step * (level > this.#loudness ? 18 : 6), 1);
    this.#life += (LIFE[this.mood] - this.#life) * Math.min(step * 3.5, 1);
    this.#time += step * pace;
    this.#spin += step * pace * (0.4 + this.#loudness * 1.2);
    this.#tints = this.#tints.map((tint, i) =>
      tint.map((value, j) => value + (TINTS[this.mood][i][j] - value) * Math.min(step * 3.5, 1)));

    const { clientWidth, clientHeight } = this.#canvas;
    const scale = Math.min(devicePixelRatio || 1, this.#scale);
    const width = Math.round(clientWidth * scale), height = Math.round(clientHeight * scale);
    if (!width || !height) return;
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#canvas.width = width;
      this.#canvas.height = height;
    }
    const gl = this.#gl, at = this.#at;
    gl.viewport(0, 0, width, height);
    gl.uniform2f(at.size, width, height);
    gl.uniform1f(at.time, this.#time);
    gl.uniform1f(at.level, this.#loudness);
    gl.uniform1f(at.life, this.#life);
    gl.uniform1f(at.spin, this.#spin);
    gl.uniform3fv(at.near, this.#tints[0]);
    gl.uniform3fv(at.far, this.#tints[1]);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
}
