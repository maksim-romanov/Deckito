/** Column-major 4x4 matrices, the layout WebGL expects. A point transforms as `matrix * point`. */
export type Mat4 = Float32Array;
export type Vec4 = readonly [number, number, number, number];

export const identity = (): Mat4 => Float32Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);

export function multiply(left: Mat4, right: Mat4): Mat4 {
  const product = new Float32Array(16);
  for (let column = 0; column < 4; column += 1) {
    for (let row = 0; row < 4; row += 1) {
      let sum = 0;
      for (let step = 0; step < 4; step += 1) {
        sum += (left[step * 4 + row] ?? 0) * (right[column * 4 + step] ?? 0);
      }
      product[column * 4 + row] = sum;
    }
  }
  return product;
}

export function perspective(fovY: number, aspect: number, near: number, far: number): Mat4 {
  const focal = 1 / Math.tan(fovY / 2);
  const range = near - far;
  return Float32Array.of(
    focal / aspect,
    0,
    0,
    0,
    0,
    focal,
    0,
    0,
    0,
    0,
    (far + near) / range,
    -1,
    0,
    0,
    (2 * far * near) / range,
    0,
  );
}

export function translation(x: number, y: number, z: number): Mat4 {
  const matrix = identity();
  matrix[12] = x;
  matrix[13] = y;
  matrix[14] = z;
  return matrix;
}

export function rotationX(angle: number): Mat4 {
  const matrix = identity();
  const cosine = Math.cos(angle);
  const sine = Math.sin(angle);
  matrix[5] = cosine;
  matrix[6] = sine;
  matrix[9] = -sine;
  matrix[10] = cosine;
  return matrix;
}

export function rotationY(angle: number): Mat4 {
  const matrix = identity();
  const cosine = Math.cos(angle);
  const sine = Math.sin(angle);
  matrix[0] = cosine;
  matrix[2] = -sine;
  matrix[8] = sine;
  matrix[10] = cosine;
  return matrix;
}

export function transform(matrix: Mat4, x: number, y: number, z: number): Vec4 {
  const component = (row: number): number =>
    (matrix[row] ?? 0) * x + (matrix[4 + row] ?? 0) * y + (matrix[8 + row] ?? 0) * z + (matrix[12 + row] ?? 0);
  return [component(0), component(1), component(2), component(3)];
}

export function scaling(x: number, y: number, z: number): Mat4 {
  const matrix = identity();
  matrix[0] = x;
  matrix[5] = y;
  matrix[10] = z;
  return matrix;
}
