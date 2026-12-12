import { GLOW_MARGIN, QUAD_HEIGHT, QUAD_WIDTH } from "../math/layer-geometry";
import type { Mat4 } from "../math/mat4";

const VERTEX_SOURCE = `#version 300 es
uniform mat4 uMvp;
uniform vec2 uSize;
uniform float uMargin;
out vec2 vLocal;
void main() {
  vec2 corner = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
  vLocal = (corner - 0.5) * (uSize + 2.0 * uMargin);
  gl_Position = uMvp * vec4(vLocal, 0.0, 1.0);
}`;

const FRAGMENT_SOURCE = `#version 300 es
precision highp float;
uniform sampler2D uTexture;
uniform vec2 uSize;
uniform float uMargin;
uniform float uAlpha;
uniform vec3 uBorder;
uniform float uBorderMix;
uniform vec3 uGlowColour;
uniform float uGlow;
uniform float uShade;
uniform vec2 uSheen;
in vec2 vLocal;
out vec4 outColour;
void main() {
  const float radius = 0.07;
  vec2 offset = abs(vLocal) - (uSize * 0.5 - radius);
  float distance = length(max(offset, 0.0)) + min(max(offset.x, offset.y), 0.0) - radius;
  float coverage = 1.0 - smoothstep(-0.004, 0.004, distance);
  float band = smoothstep(-0.022, -0.012, distance);
  vec2 uv = clamp(vec2(vLocal.x / uSize.x + 0.5, 0.5 - vLocal.y / uSize.y), 0.0, 1.0);
  float topLight = 0.55 + 0.45 * (0.5 - vLocal.y / uSize.y);
  vec3 rim = mix(uBorder, vec3(1.0), 0.35) * topLight;
  vec3 colour = mix(texture(uTexture, uv).rgb, rim, band * uBorderMix);
  float sweep = (uv.x * 0.8 + uv.y * 0.6 - uSheen.x) * 7.0;
  colour += vec3(0.16) * exp(-sweep * sweep) * uSheen.y * (1.0 - band);
  colour *= uShade;
  float halo = uGlow * pow(1.0 - clamp(distance / uMargin, 0.0, 1.0), 2.2) * (1.0 - coverage);
  vec3 premultiplied = colour * coverage + uGlowColour * halo;
  float alpha = min(1.0, coverage + halo * 0.85);
  outColour = vec4(premultiplied, alpha) * uAlpha;
}`;

const RELIEF_MIN_AMOUNT = 0.02;
const GLOW_VISIBLE = 0.01;
const EDGE_MARGIN = 0.03;
const GRID_WIDTH = 128;
const GRID_HEIGHT = 80;
const GRID_STRIDE = GRID_WIDTH + 1;

const RELIEF_VERTEX_SOURCE = `#version 300 es
uniform mat4 uMvp;
uniform vec2 uSize;
uniform float uRelief;
uniform sampler2D uDepth;
out vec2 vUv;
out vec3 vPosition;
void main() {
  ivec2 corner = ivec2(gl_VertexID % ${GRID_STRIDE}, gl_VertexID / ${GRID_STRIDE});
  vUv = vec2(corner) / vec2(${GRID_WIDTH}.0, ${GRID_HEIGHT}.0);
  float nearness = textureLod(uDepth, vUv, 0.0).r;
  vPosition = vec3((vUv.x - 0.5) * uSize.x, (0.5 - vUv.y) * uSize.y, (nearness - 0.5) * uRelief);
  gl_Position = uMvp * vec4(vPosition, 1.0);
}`;

const RELIEF_FRAGMENT_SOURCE = `#version 300 es
precision highp float;
uniform sampler2D uDepth;
uniform sampler2D uAlbedo;
uniform vec2 uSize;
uniform vec3 uTint;
in vec2 vUv;
in vec3 vPosition;
out vec4 outColour;
void main() {
  const float radius = 0.07;
  vec2 offset = abs(vPosition.xy) - (uSize * 0.5 - radius);
  float distance = length(max(offset, 0.0)) + min(max(offset.x, offset.y), 0.0) - radius;
  float coverage = 1.0 - smoothstep(-0.004, 0.004, distance);
  if (coverage <= 0.0) discard;
  vec3 normal = normalize(cross(dFdx(vPosition), dFdy(vPosition)));
  float light = 0.55 + 0.45 * max(dot(normal, normalize(vec3(-0.35, 0.5, 0.8))), 0.0);
  float nearness = texture(uDepth, vUv).r;
  vec3 albedo = texture(uAlbedo, vUv).rgb;
  vec3 colour = mix(albedo, uTint * (0.35 + 0.65 * nearness), 0.4) * light;
  outColour = vec4(colour * coverage, coverage);
}`;

/** Lifts a layer out of its plane by its own depth map, so turning the card shows the scene's relief. */
export interface ReliefDraw {
  albedoId: string;
  amount: number;
  depth: number;
  tint: readonly [number, number, number];
}

export interface QuadDraw {
  textureId: string;
  mvp: Mat4;
  alpha: number;
  border: readonly [number, number, number];
  borderMix: number;
  glow: number;
  /** Darkens cards that are farther from the camera; 1 leaves the picture as it is. */
  shade: number;
  /** Position of a highlight sweeping across the card, and how strong it is. */
  sheen: readonly [number, number];
  relief?: ReliefDraw;
}

function compile(gl: WebGL2RenderingContext, type: number, source: string): WebGLShader {
  const shader = gl.createShader(type);
  if (!shader) throw new Error("cannot create a shader");
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    throw new Error(gl.getShaderInfoLog(shader) ?? "shader failed to compile");
  }
  return shader;
}

/** Draws textured, rounded, bordered rectangles with alpha. It needs no vertex buffer. */
export class QuadRenderer {
  private program: WebGLProgram | null = null;
  private reliefProgram: WebGLProgram | null = null;
  private vertexArray: WebGLVertexArrayObject | null = null;
  private gridIndices: WebGLBuffer | null = null;
  private readonly anisotropy: { extension: EXT_texture_filter_anisotropic; level: number } | null;
  private uniforms = new Map<WebGLProgram, Map<string, WebGLUniformLocation>>();
  private readonly textures = new Map<string, WebGLTexture>();
  private readonly images = new Map<string, ImageBitmap>();

  constructor(private readonly gl: WebGL2RenderingContext) {
    const extension = gl.getExtension("EXT_texture_filter_anisotropic");
    this.anisotropy = extension
      ? { extension, level: Math.min(8, gl.getParameter(extension.MAX_TEXTURE_MAX_ANISOTROPY_EXT) as number) }
      : null;
    this.build();
  }

  static create(canvas: HTMLCanvasElement): QuadRenderer | null {
    const gl = canvas.getContext("webgl2", { alpha: true, antialias: false, premultipliedAlpha: true });
    return gl ? new QuadRenderer(gl) : null;
  }

  setImage(id: string, image: ImageBitmap): void {
    this.images.get(id)?.close();
    this.images.set(id, image);
    this.upload(id, image);
  }

  clearImages(): void {
    for (const image of this.images.values()) image.close();
    this.images.clear();
    for (const texture of this.textures.values()) this.gl.deleteTexture(texture);
    this.textures.clear();
  }

  hasImage(id: string): boolean {
    return this.images.has(id);
  }

  /** Rebuilds the GPU objects after the context was lost; the decoded images are kept. */
  restore(): void {
    this.textures.clear();
    this.build();
    for (const [id, image] of this.images) this.upload(id, image);
  }

  resize(width: number, height: number): void {
    const canvas = this.gl.canvas as HTMLCanvasElement;
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
  }

  draw(quads: readonly QuadDraw[]): void {
    const { gl, program } = this;
    if (!program || gl.isContextLost()) return;
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.bindVertexArray(this.vertexArray);
    for (const quad of quads) {
      gl.useProgram(program);
      gl.uniform2f(this.uniform(program, "uSize"), QUAD_WIDTH, QUAD_HEIGHT);
      gl.uniform1f(this.uniform(program, "uMargin"), quad.glow > GLOW_VISIBLE ? GLOW_MARGIN : EDGE_MARGIN);
      const texture = this.textures.get(quad.textureId);
      if (!texture) continue;
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.uniformMatrix4fv(this.uniform(program, "uMvp"), false, quad.mvp);
      gl.uniform1f(this.uniform(program, "uAlpha"), quad.alpha);
      gl.uniform3f(this.uniform(program, "uBorder"), ...quad.border);
      gl.uniform1f(this.uniform(program, "uBorderMix"), quad.borderMix);
      gl.uniform3f(this.uniform(program, "uGlowColour"), ...quad.border);
      gl.uniform1f(this.uniform(program, "uGlow"), quad.glow);
      gl.uniform1f(this.uniform(program, "uShade"), quad.shade);
      gl.uniform2f(this.uniform(program, "uSheen"), ...quad.sheen);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      if (quad.relief && quad.relief.amount > RELIEF_MIN_AMOUNT) this.drawRelief(quad, texture, quad.relief);
    }
  }

  private drawRelief(quad: QuadDraw, depthTexture: WebGLTexture, relief: ReliefDraw): void {
    const { gl, reliefProgram: program } = this;
    const albedo = this.textures.get(relief.albedoId);
    if (!program || !albedo) return;
    gl.useProgram(program);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, depthTexture);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, albedo);
    gl.activeTexture(gl.TEXTURE0);
    gl.uniform1i(this.uniform(program, "uDepth"), 0);
    gl.uniform1i(this.uniform(program, "uAlbedo"), 1);
    gl.uniformMatrix4fv(this.uniform(program, "uMvp"), false, quad.mvp);
    gl.uniform2f(this.uniform(program, "uSize"), QUAD_WIDTH, QUAD_HEIGHT);
    gl.uniform1f(this.uniform(program, "uRelief"), relief.depth * relief.amount);
    gl.uniform3f(this.uniform(program, "uTint"), ...relief.tint);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.gridIndices);
    gl.drawElements(gl.TRIANGLES, GRID_WIDTH * GRID_HEIGHT * 6, gl.UNSIGNED_SHORT, 0);
    gl.disable(gl.DEPTH_TEST);
  }

  dispose(): void {
    this.clearImages();
    for (const program of [this.program, this.reliefProgram]) if (program) this.gl.deleteProgram(program);
    this.program = null;
    this.reliefProgram = null;
  }

  private build(): void {
    const { gl } = this;
    this.program = this.link(VERTEX_SOURCE, FRAGMENT_SOURCE);
    this.reliefProgram = this.link(RELIEF_VERTEX_SOURCE, RELIEF_FRAGMENT_SOURCE);
    this.vertexArray = gl.createVertexArray();
    this.gridIndices = this.createGridIndices();
    this.uniforms = new Map();
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  }

  private createGridIndices(): WebGLBuffer | null {
    const { gl } = this;
    const indices = new Uint16Array(GRID_WIDTH * GRID_HEIGHT * 6);
    let offset = 0;
    for (let row = 0; row < GRID_HEIGHT; row += 1) {
      for (let column = 0; column < GRID_WIDTH; column += 1) {
        const topLeft = row * GRID_STRIDE + column;
        const bottomLeft = topLeft + GRID_STRIDE;
        indices.set([topLeft, topLeft + 1, bottomLeft, topLeft + 1, bottomLeft + 1, bottomLeft], offset);
        offset += 6;
      }
    }
    const buffer = gl.createBuffer();
    gl.bindVertexArray(this.vertexArray);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
    return buffer;
  }

  private link(vertexSource: string, fragmentSource: string): WebGLProgram {
    const { gl } = this;
    const program = gl.createProgram();
    if (!program) throw new Error("cannot create a program");
    gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, vertexSource));
    gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, fragmentSource));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(program) ?? "program failed to link");
    }
    return program;
  }

  private uniform(program: WebGLProgram, name: string): WebGLUniformLocation | null {
    let locations = this.uniforms.get(program);
    if (!locations) {
      locations = new Map();
      this.uniforms.set(program, locations);
    }
    const known = locations.get(name);
    if (known) return known;
    const location = this.gl.getUniformLocation(program, name);
    if (location) locations.set(name, location);
    return location;
  }

  private upload(id: string, image: ImageBitmap): void {
    const { gl } = this;
    if (gl.isContextLost()) return;
    const old = this.textures.get(id);
    if (old) gl.deleteTexture(old);
    const texture = gl.createTexture();
    if (!texture) return;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    if (this.anisotropy) {
      gl.texParameterf(gl.TEXTURE_2D, this.anisotropy.extension.TEXTURE_MAX_ANISOTROPY_EXT, this.anisotropy.level);
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.textures.set(id, texture);
  }
}
