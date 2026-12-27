const TINTS = {
  idle: [[0.62, 0.7, 1.0], [0.95, 0.72, 0.95]],
  listening: [[0.35, 0.72, 1.0], [0.5, 0.98, 0.92]],
  thinking: [[0.55, 0.45, 1.0], [0.95, 0.55, 1.0]],
  speaking: [[1.0, 0.45, 0.78], [0.62, 0.55, 1.0]],
  confirming: [[1.0, 0.62, 0.2], [1.0, 0.86, 0.45]],
  muted: [[0.42, 0.45, 0.52], [0.6, 0.62, 0.68]],
  offline: [[0.2, 0.21, 0.24], [0.28, 0.28, 0.31]],
};

const LIFE = { idle: 0.75, listening: 1, thinking: 1.1, speaking: 1.15, confirming: 1, muted: 0.3, offline: 0.12 };

const VERTEX = `
attribute vec2 corner;
void main() { gl_Position = vec4(corner, 0.0, 1.0); }
`;

const FRAGMENT = `
precision highp float;
uniform vec2 size;
uniform float time, level, life, spin;
uniform vec3 near, far;

const float EYE = 4.2;
const float EDGE = 1.42;

mat2 turn(float angle) {
  float s = sin(angle), c = cos(angle);
  return mat2(c, -s, s, c);
}

float ripple(vec3 p) {
  float slow = sin(p.x * 1.9 + time * 0.6) * sin(p.y * 2.2 - time * 0.5) * sin(p.z * 1.7 + time * 0.4);
  float quick = sin(p.x * 3.6 - time * 2.6) * sin(p.y * 3.1 + time * 2.1) * sin(p.z * 3.8 + time * 2.4);
  return slow * 0.045 + quick * level * 0.16;
}

float shape(vec3 p) {
  return length(p) - 1.0 - level * 0.05 - ripple(p);
}

vec3 slope(vec3 p) {
  vec2 e = vec2(0.012, -0.012);
  return normalize(e.xyy * shape(p + e.xyy) + e.yyx * shape(p + e.yyx)
    + e.yxy * shape(p + e.yxy) + e.xxx * shape(p + e.xxx));
}

float panel(vec3 d, vec3 at, vec2 extent, float blur) {
  vec3 side = normalize(cross(at, vec3(0.0, 1.0, 0.01)));
  vec3 up = cross(side, at);
  float ahead = dot(d, at);
  vec2 q = abs(vec2(dot(d, side), dot(d, up)) / max(ahead, 0.001)) - extent;
  return step(0.0, ahead) * (1.0 - smoothstep(-blur, blur, max(q.x, q.y)));
}

vec3 studio(vec3 d) {
  vec3 room = mix(vec3(0.012, 0.013, 0.02), vec3(0.05, 0.055, 0.08), smoothstep(-0.6, 1.0, d.y));
  room += vec3(1.0, 0.98, 0.95) * panel(d, normalize(vec3(-0.75, 0.75, 0.55)), vec2(0.34, 0.2), 0.05) * 2.6;
  room += vec3(0.8, 0.9, 1.0) * panel(d, normalize(vec3(0.95, 0.25, 0.3)), vec2(0.07, 0.62), 0.05) * 1.3;
  room += near * panel(d, normalize(vec3(-0.9, -0.35, -0.35)), vec2(0.5, 0.4), 0.4) * 0.8 * life;
  room += far * panel(d, normalize(vec3(0.5, -0.85, 0.1)), vec2(0.6, 0.3), 0.4) * 0.8 * life;
  return room;
}

vec3 film(float facing, vec3 p) {
  float thickness = 1.5 + 0.45 * sin(p.y * 2.4 + time * 0.25) + 0.3 * sin(p.x * 3.0 - p.z * 2.0 + time * 0.18);
  return 0.5 + 0.5 * cos(6.2831 * (thickness * facing * vec3(1.0, 1.19, 1.42) + vec3(0.0, 0.33, 0.62)));
}

vec4 silk(vec3 p) {
  p.xz *= turn(spin);
  p.xy *= turn(spin * 0.6 + p.z * 0.9);
  float bend = 0.28 * sin(p.x * 2.6 + time * 0.8) + 0.2 * sin(p.z * 3.4 - time * 0.6);
  float first = abs(p.y + bend * (1.0 + level * 1.6));
  float second = abs(p.y * 0.75 - p.x * 0.55 - bend * 0.8 + 0.12 * sin(p.z * 5.0 + time));
  float inside = smoothstep(0.98, 0.35, length(p));
  float a = exp(-first * first * 160.0), b = exp(-second * second * 210.0);
  float core = exp(-dot(p, p) * 5.5) * (0.12 + level * 0.9);
  vec3 light = near * a + far * b + mix(near, vec3(1.0), 0.45) * core;
  return vec4(light, a + b + core) * inside;
}

void main() {
  vec2 view = (gl_FragCoord.xy * 2.0 - size) / min(size.x, size.y);
  vec3 from = vec3(0.0, 0.0, EYE);
  vec3 ray = normalize(vec3(view * EDGE, -EYE));

  float distance = length(view * EDGE);
  vec3 halo = mix(near, far, 0.5 + 0.5 * sin(time * 0.3 + atan(view.y, view.x + 0.0001)));
  float around = max(distance - 1.0, 0.0);
  vec3 color = halo * (exp(-around * 5.0) * 0.12 + exp(-around * 1.9) * 0.05) * life * (1.0 + level * 2.6);
  color += halo * exp(-pow((view.y * EDGE + 1.32) * 9.0, 2.0) - pow(view.x * 1.6, 2.0)) * 0.16 * life * (1.0 + level);

  vec2 border = min(gl_FragCoord.xy, size - gl_FragCoord.xy) / min(size.x, size.y);
  color *= smoothstep(0.0, 0.16, border.y) * smoothstep(0.0, 0.1, border.x + 0.04);

  float b = dot(from, ray), c = dot(from, from) - 1.7;
  float inside = b * b - c;
  float cover = 0.0;
  if (inside > 0.0) {
    float t = -b - sqrt(inside), end = -b + sqrt(inside);
    float closest = 1.0;
    vec3 p = from;
    bool hit = false;
    for (int i = 0; i < 40; i++) {
      p = from + ray * t;
      float gap = shape(p);
      closest = min(closest, gap);
      if (gap < 0.0015) { hit = true; break; }
      t += gap * 0.8;
      if (t > end) break;
    }
    cover = hit ? 1.0 : smoothstep(0.012, 0.0, closest);
    if (cover > 0.0) {
      vec3 n = slope(p);
      float facing = clamp(dot(n, -ray), 0.0, 1.0);
      float fresnel = 0.035 + 0.965 * pow(1.0 - facing, 4.2);
      vec3 rainbow = film(facing, p);
      vec3 mirror = studio(reflect(ray, n));
      vec3 bent = refract(ray, n, 0.76);

      vec3 glow = vec3(0.0);
      float clear = 1.0;
      for (int i = 0; i < 16; i++) {
        vec3 q = p + bent * (0.06 + float(i) * 0.115);
        if (dot(q, q) > 1.0 && i > 2) break;
        vec4 here = silk(q);
        glow += here.rgb * clear * 0.21;
        clear *= 1.0 - min(here.a * 0.1, 0.4);
      }
      vec3 back = p + bent * 1.5 * facing;
      vec3 through = studio(refract(bent, -normalize(back + 0.0001), 1.2) + bent * 0.4) * 0.3;

      vec3 glass = through + glow * life * (0.75 + level * 1.5);
      glass += mirror * (fresnel + 0.06) * mix(vec3(1.0), rainbow * 1.5, 0.55);
      vec3 rim = mix(rainbow, mix(near, far, 0.5 + 0.5 * n.y), 0.5) + 0.12;
      glass += rim * pow(1.0 - facing, 2.2) * 0.62 * (0.35 + life * 0.65);
      glass += vec3(1.0) * pow(max(dot(reflect(ray, n), normalize(vec3(-0.6, 0.72, 0.62))), 0.0), 220.0) * 1.6;
      color = mix(color, glass, cover);
    }
  }
  color = color * (1.0 + color * 0.12) / (1.0 + color * 0.72);
  color = pow(color, vec3(0.86));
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
  #scale = 1.5;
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
    const pace = still.matches ? 0.12 : this.mood === "thinking" ? 2.6 : 1;
    const level = still.matches ? 0 : Math.min(Math.max(this.level(), 0), 1);
    this.#loudness += (level - this.#loudness) * Math.min(step * (level > this.#loudness ? 18 : 6), 1);
    this.#life += (LIFE[this.mood] - this.#life) * Math.min(step * 3.5, 1);
    this.#time += step * pace;
    this.#spin += step * pace * (0.22 + this.#loudness * 0.9);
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
