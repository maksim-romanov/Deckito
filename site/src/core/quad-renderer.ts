import { GLOW_MARGIN, QUAD_HEIGHT, QUAD_WIDTH } from "./layer-geometry";
import type { Mat4 } from "./mat4";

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
in vec2 vLocal;
out vec4 outColour;
void main() {
  const float radius = 0.07;
  vec2 offset = abs(vLocal) - (uSize * 0.5 - radius);
  float distance = length(max(offset, 0.0)) + min(max(offset.x, offset.y), 0.0) - radius;
  float coverage = 1.0 - smoothstep(-0.004, 0.004, distance);
  float band = smoothstep(-0.035, -0.02, distance);
  vec2 uv = clamp(vec2(vLocal.x / uSize.x + 0.5, 0.5 - vLocal.y / uSize.y), 0.0, 1.0);
  vec3 colour = mix(texture(uTexture, uv).rgb, uBorder, band * uBorderMix);
  float halo = uGlow * pow(1.0 - clamp(distance / uMargin, 0.0, 1.0), 2.2) * (1.0 - coverage);
  vec3 premultiplied = colour * coverage + uGlowColour * halo;
  float alpha = min(1.0, coverage + halo * 0.85);
  outColour = vec4(premultiplied, alpha) * uAlpha;
}`;

export interface QuadDraw {
  textureId: string;
  mvp: Mat4;
  alpha: number;
  border: readonly [number, number, number];
  borderMix: number;
  glow: number;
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
  private vertexArray: WebGLVertexArrayObject | null = null;
  private uniforms = new Map<string, WebGLUniformLocation>();
  private readonly textures = new Map<string, WebGLTexture>();
  private readonly images = new Map<string, ImageBitmap>();

  constructor(private readonly gl: WebGL2RenderingContext) {
    this.build();
  }

  static create(canvas: HTMLCanvasElement): QuadRenderer | null {
    const gl = canvas.getContext("webgl2", { alpha: true, antialias: true, premultipliedAlpha: true });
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
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.useProgram(program);
    gl.bindVertexArray(this.vertexArray);
    gl.uniform2f(this.uniform("uSize"), QUAD_WIDTH, QUAD_HEIGHT);
    gl.uniform1f(this.uniform("uMargin"), GLOW_MARGIN);
    for (const quad of quads) {
      const texture = this.textures.get(quad.textureId);
      if (!texture) continue;
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.uniformMatrix4fv(this.uniform("uMvp"), false, quad.mvp);
      gl.uniform1f(this.uniform("uAlpha"), quad.alpha);
      gl.uniform3f(this.uniform("uBorder"), ...quad.border);
      gl.uniform1f(this.uniform("uBorderMix"), quad.borderMix);
      gl.uniform3f(this.uniform("uGlowColour"), ...quad.border);
      gl.uniform1f(this.uniform("uGlow"), quad.glow);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
  }

  dispose(): void {
    this.clearImages();
    if (this.program) this.gl.deleteProgram(this.program);
    this.program = null;
  }

  private build(): void {
    const { gl } = this;
    const program = gl.createProgram();
    if (!program) throw new Error("cannot create a program");
    gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, VERTEX_SOURCE));
    gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, FRAGMENT_SOURCE));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(program) ?? "program failed to link");
    }
    this.program = program;
    this.vertexArray = gl.createVertexArray();
    this.uniforms = new Map();
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  }

  private uniform(name: string): WebGLUniformLocation | null {
    const known = this.uniforms.get(name);
    if (known) return known;
    const location = this.program ? this.gl.getUniformLocation(this.program, name) : null;
    if (location) this.uniforms.set(name, location);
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
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.textures.set(id, texture);
  }
}
