// A sphere of thin glass that moves with whoever is talking.
//
// Several transparent shells are added on top of each other. Each one is
// brighter where it is seen from the side, as real glass is, so the outline,
// the folds and the thickness appear by themselves.

// The inner ones are off centre, which makes the glass thicker on one side.
const SHELLS = [
  { size: 1.0, phase: 0.0, brightness: 1.0, haze: 0.42, shift: [0, 0, 0] },
  { size: 0.93, phase: 0.5, brightness: 0.6, haze: 0.3, shift: [-0.035, 0.04, 0] },
  { size: 0.85, phase: 2.6, brightness: 0.5, haze: 0.22, shift: [0.05, 0.045, 0] },
];
/// The light around it, drawn on a larger sphere.
const GLOW = 1.5;

const TINTS = {
  idle: [0.8, 0.84, 0.9],
  listening: [0.86, 0.93, 1.0],
  thinking: [0.92, 0.9, 1.0],
  speaking: [1.0, 1.0, 1.0],
  confirming: [1.0, 0.78, 0.42],
  muted: [0.6, 0.62, 0.67],
  offline: [0.34, 0.35, 0.38],
};

const SURFACE = `
precision highp float;
uniform float time, level, size, phase;

const int FACES = 15;
const float SOFTNESS = 13.0;

// Soft faces, that breathe on their own and swell with the voice.
float surface(vec3 p) {
  float sum = 0.0;
  for (int i = 0; i < FACES; i++) {
    float k = float(i);
    float y = 1.0 - (k + 0.5) * 2.0 / float(FACES);
    float turn = k * 2.399963 + phase + sin(time * 0.21 + k * 1.3 + phase) * 0.3;
    float r = sqrt(1.0 - y * y);
    vec3 face = vec3(cos(turn) * r, y, sin(turn) * r);
    float height = 0.97
      + 0.03 * sin(time * 0.55 + k * 2.1 + phase)
      + level * 0.15 * sin(time * (2.6 + mod(k, 3.0) * 0.8) + k * 1.7 + phase);
    sum += pow(max(dot(p, face), 0.0) / height, SOFTNESS);
  }
  float radius = pow(sum + 0.02, -1.0 / SOFTNESS);
  // Between a cut stone and a bubble.
  return mix(1.0, radius, 0.62 + level * 0.2) * size * (1.0 + level * 0.06);
}
`;

const VERTEX = `
${SURFACE}
attribute vec3 position;
uniform mat3 rotation;
uniform vec3 shift;
uniform float aspect, glow;
varying vec3 normal, point, direction;

void main() {
  vec3 p = position;
  if (glow > 0.0) {
    normal = p;
    point = p * glow;
  } else {
    vec3 side = normalize(abs(p.y) < 0.9 ? cross(p, vec3(0, 1, 0)) : cross(p, vec3(1, 0, 0)));
    vec3 up = cross(side, p);
    vec3 a = normalize(p + side * 0.03), b = normalize(p + up * 0.03);
    vec3 here = p * surface(p);
    vec3 n = cross(a * surface(a) - here, b * surface(b) - here);
    normal = rotation * n * sign(dot(n, p));
    point = rotation * here + shift;
  }
  direction = p;
  float depth = 4.6 - point.z;
  gl_Position = vec4(point.xy * 3.0 * vec2(min(1.0, 1.0 / aspect), min(1.0, aspect)) / depth, 0.0, 1.0);
}
`;

const FRAGMENT = `
${SURFACE}
uniform vec3 tint;
uniform float brightness, haze, glow;
varying vec3 normal, point, direction;

float cloud(vec3 p) {
  return sin(p.x * 1.9 + time * 0.23) * sin(p.y * 2.3 - time * 0.19 + p.z) * sin(p.z * 1.7 + p.x + phase);
}

// Sharp on one side, and fading into the glass on the other.
float fold(float distance) {
  return distance > 0.0 ? exp(-distance * 22.0) * 0.55 : exp(distance * 150.0);
}

void main() {
  vec3 view = normalize(vec3(0.0, 0.0, 4.6) - point);
  vec3 n = normalize(normal);
  float facing = abs(dot(n, view));
  if (glow > 0.0) {
    float distance = glow * sqrt(max(1.0 - facing * facing, 0.0)) - 1.02;
    float light = distance > 0.0 ? exp(-distance * 7.5) : exp(distance * 14.0);
    light *= smoothstep(0.0, 0.6, facing) * (0.11 + level * 0.3);
    gl_FragColor = vec4(tint * light * brightness * step(0.0, n.z), 1.0);
    return;
  }
  float side = 1.0 - facing;
  // A thin bright outline, over the light that the glass spreads.
  float outline = smoothstep(0.86, 1.0, side);
  float body = pow(side, 2.6);
  // Long folds that cross the glass, as threads of light.
  vec3 d = normalize(direction);
  float bend = 0.16 * cloud(d * 1.2);
  float thread = fold(dot(d, vec3(0.62, 0.48, 0.62)) - 0.42 + bend)
    + fold(dot(d, vec3(-0.35, 0.84, 0.41)) - 0.28 - bend)
    + fold(dot(d, vec3(0.1, -0.62, 0.78)) - 0.6 + bend * 0.7) * 0.7;
  vec3 lamp = normalize(vec3(-0.6, 0.6, 0.65));
  float shine = pow(max(dot(reflect(-lamp, n), view), 0.0), 9.0);
  float mist = max(cloud(point * 1.5), 0.0) * facing;
  float light = outline * 0.8 + body * haze
    + thread * (0.13 + level * 0.3)
    + shine * 0.075
    + mist * (0.045 + level * 0.16);
  gl_FragColor = vec4(tint * light * brightness, 1.0);
}
`;

const still = matchMedia("(prefers-reduced-motion: reduce)");

export class Orb {
  mood = "idle";
  /// Tells how loud the voice is now, from 0 to 1.
  level = () => 0;

  #canvas;
  #gl;
  #at = {};
  #count = 0;
  #loudness = 0;
  #time = 20;
  #spin = 0;
  #last = 0;
  #tint = [...TINTS.idle];

  constructor(canvas) {
    this.#canvas = canvas;
    canvas.addEventListener("webglcontextlost", (event) => event.preventDefault());
    canvas.addEventListener("webglcontextrestored", () => this.#prepare());
    this.#gl = canvas.getContext("webgl", { antialias: true, alpha: false, powerPreference: "low-power" });
    if (!this.#gl) {
      canvas.parentElement.classList.add("plain");
      return;
    }
    this.#prepare();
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
    gl.useProgram(program);
    for (const name of ["time", "level", "size", "phase", "rotation", "aspect", "tint", "brightness", "haze", "shift", "glow"]) {
      this.#at[name] = gl.getUniformLocation(program, name);
    }
    const { points, faces } = sphere(110, 72);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, faces, gl.STATIC_DRAW);
    const position = gl.getAttribLocation(program, "position");
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 3, gl.FLOAT, false, 0, 0);
    this.#count = faces.length;
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE);
    gl.clearColor(0.016, 0.016, 0.02, 1);
  }

  #draw(now) {
    requestAnimationFrame((next) => this.#draw(next));
    const step = Math.min((now - this.#last) / 1000, 0.05);
    this.#last = now;
    const pace = still.matches ? 0.15 : this.mood === "thinking" ? 2.4 : 1;
    const level = Math.min(Math.max(this.level(), 0), 1);
    // Rises with the syllable, and falls more slowly.
    this.#loudness += (level - this.#loudness) * Math.min(step * (level > this.#loudness ? 20 : 6), 1);
    this.#time += step * pace;
    this.#spin += step * pace * (0.16 + this.#loudness * 0.5);
    this.#tint = this.#tint.map((value, i) => value + (TINTS[this.mood][i] - value) * Math.min(step * 4, 1));

    const { clientWidth, clientHeight } = this.#canvas;
    const scale = Math.min(devicePixelRatio || 1, 2);
    const width = Math.round(clientWidth * scale), height = Math.round(clientHeight * scale);
    if (!width || !height) return;
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#canvas.width = width;
      this.#canvas.height = height;
    }
    const gl = this.#gl, at = this.#at;
    gl.viewport(0, 0, width, height);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.uniform1f(at.time, this.#time);
    gl.uniform1f(at.level, this.#loudness);
    gl.uniform1f(at.aspect, width / height);
    gl.uniform3fv(at.tint, this.#tint);
    gl.uniform1f(at.glow, GLOW);
    gl.uniform1f(at.brightness, 1);
    gl.drawElements(gl.TRIANGLES, this.#count, gl.UNSIGNED_SHORT, 0);
    gl.uniform1f(at.glow, 0);
    SHELLS.forEach((shell, i) => {
      gl.uniform1f(at.size, shell.size);
      gl.uniform1f(at.phase, shell.phase);
      gl.uniform1f(at.brightness, shell.brightness);
      gl.uniform1f(at.haze, shell.haze);
      gl.uniform3fv(at.shift, shell.shift);
      gl.uniformMatrix3fv(at.rotation, false, rotation(this.#spin * (i % 2 ? -0.7 : 1), 0.35 + Math.sin(this.#time * 0.2) * 0.2));
      gl.drawElements(gl.TRIANGLES, this.#count, gl.UNSIGNED_SHORT, 0);
    });
  }
}

function rotation(yaw, tilt) {
  const [a, b, c, d] = [Math.cos(yaw), Math.sin(yaw), Math.cos(tilt), Math.sin(tilt)];
  return new Float32Array([a, b * d, -b * c, 0, c, d, b, -a * d, a * c]);
}

function sphere(across, down) {
  const points = [], faces = [];
  for (let j = 0; j <= down; j++) {
    const tilt = (j / down) * Math.PI;
    for (let i = 0; i <= across; i++) {
      const turn = (i / across) * Math.PI * 2;
      points.push(Math.sin(tilt) * Math.cos(turn), Math.cos(tilt), Math.sin(tilt) * Math.sin(turn));
      if (i < across && j < down) {
        const corner = j * (across + 1) + i;
        faces.push(corner, corner + across + 1, corner + 1, corner + 1, corner + across + 1, corner + across + 2);
      }
    }
  }
  return { points: new Float32Array(points), faces: new Uint16Array(faces) };
}
