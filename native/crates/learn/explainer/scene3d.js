/* Notolibra explainer: 3D scenes (format version 4).
 *
 * f.three takes Three.js's scene graph (`THREE.Mesh`, `THREE.BoxGeometry`,
 * `THREE.PerspectiveCamera`, …) and f.plot takes Plotly.js's 3D traces
 * (`scatter3d`, `surface`, `mesh3d`, `cone`); both end as one `scene3d` shape
 * in the frame (docs/learn-visuals.md → 3D → The frame), which the hosts
 * rasterize. Plain JavaScript with nothing of a browser: no DOM, no timers,
 * no clock.
 *
 * The classes here are written from Three.js's documented behaviour (the same
 * constructor arguments, defaults and conventions: right-handed, y up, a
 * camera looks down −z, matrices column-major), not from its source. What the
 * format's 3D doesn't have (textures, shadows, shaders, loaders) throws an
 * error that names what it does have.
 *
 * It registers with ExplainerCore.extend and adds f.three, f.render, f.orbit,
 * f.fit, f.project, f.unproject, f.label3d and f.faceText; it wraps f.plot to take the 3D traces
 * (ExplainerCore.plot3d).
 */
(function (global) {
  'use strict';

  const DEG = Math.PI / 180;
  const FrontSide = 0, BackSide = 1, DoubleSide = 2;
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const isNum = v => typeof v === 'number' && isFinite(v);

  // ================= vectors, matrices, rotations =================

  class Vector2 {
    constructor(x = 0, y = 0) { this.x = x; this.y = y; }
    get width() { return this.x; } set width(v) { this.x = v; }
    get height() { return this.y; } set height(v) { this.y = v; }
    set(x, y) { this.x = x; this.y = y; return this; }
    setScalar(s) { this.x = s; this.y = s; return this; }
    clone() { return new Vector2(this.x, this.y); }
    copy(v) { this.x = v.x; this.y = v.y; return this; }
    add(v) { this.x += v.x; this.y += v.y; return this; }
    addVectors(a, b) { this.x = a.x + b.x; this.y = a.y + b.y; return this; }
    addScaledVector(v, s) { this.x += v.x * s; this.y += v.y * s; return this; }
    sub(v) { this.x -= v.x; this.y -= v.y; return this; }
    subVectors(a, b) { this.x = a.x - b.x; this.y = a.y - b.y; return this; }
    multiply(v) { this.x *= v.x; this.y *= v.y; return this; }
    multiplyScalar(s) { this.x *= s; this.y *= s; return this; }
    divideScalar(s) { return this.multiplyScalar(1 / s); }
    negate() { this.x = -this.x; this.y = -this.y; return this; }
    dot(v) { return this.x * v.x + this.y * v.y; }
    cross(v) { return this.x * v.y - this.y * v.x; }
    lengthSq() { return this.x * this.x + this.y * this.y; }
    length() { return Math.sqrt(this.lengthSq()); }
    normalize() { return this.divideScalar(this.length() || 1); }
    setLength(l) { return this.normalize().multiplyScalar(l); }
    angle() { return Math.atan2(-this.y, -this.x) + Math.PI; }
    distanceTo(v) { return Math.sqrt(this.distanceToSquared(v)); }
    distanceToSquared(v) { const dx = this.x - v.x, dy = this.y - v.y; return dx * dx + dy * dy; }
    lerp(v, t) { this.x += (v.x - this.x) * t; this.y += (v.y - this.y) * t; return this; }
    lerpVectors(a, b, t) { this.x = a.x + (b.x - a.x) * t; this.y = a.y + (b.y - a.y) * t; return this; }
    rotateAround(center, angle) {
      const c = Math.cos(angle), s = Math.sin(angle), x = this.x - center.x, y = this.y - center.y;
      this.x = x * c - y * s + center.x; this.y = x * s + y * c + center.y;
      return this;
    }
    equals(v) { return v.x === this.x && v.y === this.y; }
    fromArray(a, o = 0) { this.x = a[o]; this.y = a[o + 1]; return this; }
    toArray(a = [], o = 0) { a[o] = this.x; a[o + 1] = this.y; return a; }
    *[Symbol.iterator]() { yield this.x; yield this.y; }
  }
  Vector2.prototype.isVector2 = true;

  class Vector3 {
    constructor(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z; }
    set(x, y, z) { if (z === undefined) z = this.z; this.x = x; this.y = y; this.z = z; return this; }
    setScalar(s) { this.x = s; this.y = s; this.z = s; return this; }
    setX(x) { this.x = x; return this; }
    setY(y) { this.y = y; return this; }
    setZ(z) { this.z = z; return this; }
    setComponent(i, v) { this['xyz'[i]] = v; return this; }
    getComponent(i) { return this['xyz'[i]]; }
    clone() { return new Vector3(this.x, this.y, this.z); }
    copy(v) { this.x = v.x; this.y = v.y; this.z = v.z; return this; }
    add(v) { this.x += v.x; this.y += v.y; this.z += v.z; return this; }
    addScalar(s) { this.x += s; this.y += s; this.z += s; return this; }
    addVectors(a, b) { this.x = a.x + b.x; this.y = a.y + b.y; this.z = a.z + b.z; return this; }
    addScaledVector(v, s) { this.x += v.x * s; this.y += v.y * s; this.z += v.z * s; return this; }
    sub(v) { this.x -= v.x; this.y -= v.y; this.z -= v.z; return this; }
    subScalar(s) { this.x -= s; this.y -= s; this.z -= s; return this; }
    subVectors(a, b) { this.x = a.x - b.x; this.y = a.y - b.y; this.z = a.z - b.z; return this; }
    multiply(v) { this.x *= v.x; this.y *= v.y; this.z *= v.z; return this; }
    multiplyScalar(s) { this.x *= s; this.y *= s; this.z *= s; return this; }
    multiplyVectors(a, b) { this.x = a.x * b.x; this.y = a.y * b.y; this.z = a.z * b.z; return this; }
    divide(v) { this.x /= v.x; this.y /= v.y; this.z /= v.z; return this; }
    divideScalar(s) { return this.multiplyScalar(1 / s); }
    negate() { this.x = -this.x; this.y = -this.y; this.z = -this.z; return this; }
    min(v) { this.x = Math.min(this.x, v.x); this.y = Math.min(this.y, v.y); this.z = Math.min(this.z, v.z); return this; }
    max(v) { this.x = Math.max(this.x, v.x); this.y = Math.max(this.y, v.y); this.z = Math.max(this.z, v.z); return this; }
    clamp(lo, hi) { this.x = clamp(this.x, lo.x, hi.x); this.y = clamp(this.y, lo.y, hi.y); this.z = clamp(this.z, lo.z, hi.z); return this; }
    clampLength(lo, hi) { const l = this.length(); return this.divideScalar(l || 1).multiplyScalar(clamp(l, lo, hi)); }
    floor() { this.x = Math.floor(this.x); this.y = Math.floor(this.y); this.z = Math.floor(this.z); return this; }
    round() { this.x = Math.round(this.x); this.y = Math.round(this.y); this.z = Math.round(this.z); return this; }
    dot(v) { return this.x * v.x + this.y * v.y + this.z * v.z; }
    cross(v) { return this.crossVectors(this, v); }
    crossVectors(a, b) {
      const ax = a.x, ay = a.y, az = a.z, bx = b.x, by = b.y, bz = b.z;
      this.x = ay * bz - az * by; this.y = az * bx - ax * bz; this.z = ax * by - ay * bx;
      return this;
    }
    lengthSq() { return this.x * this.x + this.y * this.y + this.z * this.z; }
    length() { return Math.sqrt(this.lengthSq()); }
    manhattanLength() { return Math.abs(this.x) + Math.abs(this.y) + Math.abs(this.z); }
    normalize() { return this.divideScalar(this.length() || 1); }
    setLength(l) { return this.normalize().multiplyScalar(l); }
    lerp(v, t) { this.x += (v.x - this.x) * t; this.y += (v.y - this.y) * t; this.z += (v.z - this.z) * t; return this; }
    lerpVectors(a, b, t) { this.x = a.x + (b.x - a.x) * t; this.y = a.y + (b.y - a.y) * t; this.z = a.z + (b.z - a.z) * t; return this; }
    distanceTo(v) { return Math.sqrt(this.distanceToSquared(v)); }
    distanceToSquared(v) { const dx = this.x - v.x, dy = this.y - v.y, dz = this.z - v.z; return dx * dx + dy * dy + dz * dz; }
    angleTo(v) {
      const d = Math.sqrt(this.lengthSq() * v.lengthSq());
      return d === 0 ? Math.PI / 2 : Math.acos(clamp(this.dot(v) / d, -1, 1));
    }
    // A point by a matrix, with the perspective divide (as Three.js's).
    applyMatrix4(m) {
      const x = this.x, y = this.y, z = this.z, e = m.elements;
      const w = 1 / (e[3] * x + e[7] * y + e[11] * z + e[15]);
      this.x = (e[0] * x + e[4] * y + e[8] * z + e[12]) * w;
      this.y = (e[1] * x + e[5] * y + e[9] * z + e[13]) * w;
      this.z = (e[2] * x + e[6] * y + e[10] * z + e[14]) * w;
      return this;
    }
    // A direction by a matrix's rotation and scale, then normalized.
    transformDirection(m) {
      const x = this.x, y = this.y, z = this.z, e = m.elements;
      this.x = e[0] * x + e[4] * y + e[8] * z; this.y = e[1] * x + e[5] * y + e[9] * z; this.z = e[2] * x + e[6] * y + e[10] * z;
      return this.normalize();
    }
    applyQuaternion(q) {
      const vx = this.x, vy = this.y, vz = this.z, qx = q.x, qy = q.y, qz = q.z, qw = q.w;
      const tx = 2 * (qy * vz - qz * vy), ty = 2 * (qz * vx - qx * vz), tz = 2 * (qx * vy - qy * vx);
      this.x = vx + qw * tx + qy * tz - qz * ty; this.y = vy + qw * ty + qz * tx - qx * tz; this.z = vz + qw * tz + qx * ty - qy * tx;
      return this;
    }
    applyEuler(e) { return this.applyQuaternion(new Quaternion().setFromEuler(e)); }
    applyAxisAngle(axis, angle) { return this.applyQuaternion(new Quaternion().setFromAxisAngle(axis, angle)); }
    project(camera) { return this.applyMatrix4(camera.matrixWorldInverse).applyMatrix4(camera.projectionMatrix); }
    unproject(camera) { return this.applyMatrix4(camera.projectionMatrixInverse).applyMatrix4(camera.matrixWorld); }
    projectOnVector(v) { const d = v.lengthSq(); if (d === 0) return this.set(0, 0, 0); const k = this.dot(v) / d; return this.copy(v).multiplyScalar(k); }
    projectOnPlane(normal) { const p = this.clone().projectOnVector(normal); return this.sub(p); }
    reflect(normal) { return this.sub(normal.clone().multiplyScalar(2 * this.dot(normal))); }
    setFromMatrixPosition(m) { const e = m.elements; this.x = e[12]; this.y = e[13]; this.z = e[14]; return this; }
    setFromMatrixColumn(m, i) { return this.fromArray(m.elements, i * 4); }
    setFromMatrixScale(m) {
      const e = m.elements;
      return this.set(Math.hypot(e[0], e[1], e[2]), Math.hypot(e[4], e[5], e[6]), Math.hypot(e[8], e[9], e[10]));
    }
    // Three.js's spherical coordinates: phi from +y, theta around y from +z.
    setFromSphericalCoords(radius, phi, theta) {
      const s = Math.sin(phi) * radius;
      this.x = s * Math.sin(theta); this.y = Math.cos(phi) * radius; this.z = s * Math.cos(theta);
      return this;
    }
    setFromCylindricalCoords(radius, theta, y) { this.x = radius * Math.sin(theta); this.y = y; this.z = radius * Math.cos(theta); return this; }
    equals(v) { return v.x === this.x && v.y === this.y && v.z === this.z; }
    fromArray(a, o = 0) { this.x = a[o]; this.y = a[o + 1]; this.z = a[o + 2]; return this; }
    toArray(a = [], o = 0) { a[o] = this.x; a[o + 1] = this.y; a[o + 2] = this.z; return a; }
    fromBufferAttribute(attribute, i) { this.x = attribute.getX(i); this.y = attribute.getY(i); this.z = attribute.getZ(i); return this; }
    *[Symbol.iterator]() { yield this.x; yield this.y; yield this.z; }
  }
  Vector3.prototype.isVector3 = true;

  // A point as the API takes one: a Vector3, [x, y, z] or { x, y, z }.
  function vec3(v, what) {
    if (v && v.isVector3) return v;
    if (Array.isArray(v) && v.length >= 3) return new Vector3(+v[0], +v[1], +v[2]);
    if (v && typeof v === 'object' && 'x' in v && 'y' in v) return new Vector3(+v.x, +v.y, +(v.z || 0));
    throw new Error(`${what || 'A point'} is a THREE.Vector3 or [x, y, z]`);
  }

  class Matrix4 {
    constructor() {
      this.elements = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
      if (arguments.length === 16) this.set(...arguments);
    }
    // Row by row, as it is written on paper (Three.js's `set`); `elements` is column by column.
    set(n11, n12, n13, n14, n21, n22, n23, n24, n31, n32, n33, n34, n41, n42, n43, n44) {
      const e = this.elements;
      e[0] = n11; e[4] = n12; e[8] = n13; e[12] = n14;
      e[1] = n21; e[5] = n22; e[9] = n23; e[13] = n24;
      e[2] = n31; e[6] = n32; e[10] = n33; e[14] = n34;
      e[3] = n41; e[7] = n42; e[11] = n43; e[15] = n44;
      return this;
    }
    identity() { return this.set(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1); }
    clone() { return new Matrix4().fromArray(this.elements); }
    copy(m) { for (let i = 0; i < 16; i++) this.elements[i] = m.elements[i]; return this; }
    fromArray(a, o = 0) { for (let i = 0; i < 16; i++) this.elements[i] = a[o + i]; return this; }
    toArray(a = [], o = 0) { for (let i = 0; i < 16; i++) a[o + i] = this.elements[i]; return a; }
    equals(m) { return this.elements.every((v, i) => v === m.elements[i]); }
    multiply(m) { return this.multiplyMatrices(this, m); }
    premultiply(m) { return this.multiplyMatrices(m, this); }
    multiplyMatrices(a, b) {
      const x = a.elements, y = b.elements, o = new Array(16);
      for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = x[r] * y[c * 4] + x[4 + r] * y[c * 4 + 1] + x[8 + r] * y[c * 4 + 2] + x[12 + r] * y[c * 4 + 3];
      for (let i = 0; i < 16; i++) this.elements[i] = o[i];
      return this;
    }
    multiplyScalar(s) { for (let i = 0; i < 16; i++) this.elements[i] *= s; return this; }
    determinant() {
      const e = this.elements;
      const a = e[0], b = e[4], c = e[8], d = e[12], f = e[1], g = e[5], h = e[9], i = e[13], j = e[2], k = e[6], l = e[10], m = e[14], n = e[3], o = e[7], p = e[11], q = e[15];
      return a * (g * (l * q - m * p) - h * (k * q - m * o) + i * (k * p - l * o))
        - b * (f * (l * q - m * p) - h * (j * q - m * n) + i * (j * p - l * n))
        + c * (f * (k * q - m * o) - g * (j * q - m * n) + i * (j * o - k * n))
        - d * (f * (k * p - l * o) - g * (j * p - l * n) + h * (j * o - k * n));
    }
    transpose() {
      const e = this.elements;
      for (const [i, j] of [[1, 4], [2, 8], [3, 12], [6, 9], [7, 13], [11, 14]]) { const t = e[i]; e[i] = e[j]; e[j] = t; }
      return this;
    }
    // The inverse by cofactors; a matrix with no inverse becomes all zeros (as Three.js's).
    invert() {
      const m = this.elements, inv = new Array(16);
      inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15] + m[9] * m[7] * m[14] + m[13] * m[6] * m[11] - m[13] * m[7] * m[10];
      inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15] - m[8] * m[7] * m[14] - m[12] * m[6] * m[11] + m[12] * m[7] * m[10];
      inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15] + m[8] * m[7] * m[13] + m[12] * m[5] * m[11] - m[12] * m[7] * m[9];
      inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14] - m[8] * m[6] * m[13] - m[12] * m[5] * m[10] + m[12] * m[6] * m[9];
      inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15] - m[9] * m[3] * m[14] - m[13] * m[2] * m[11] + m[13] * m[3] * m[10];
      inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15] + m[8] * m[3] * m[14] + m[12] * m[2] * m[11] - m[12] * m[3] * m[10];
      inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15] - m[8] * m[3] * m[13] - m[12] * m[1] * m[11] + m[12] * m[3] * m[9];
      inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14] + m[8] * m[2] * m[13] + m[12] * m[1] * m[10] - m[12] * m[2] * m[9];
      inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15] + m[5] * m[3] * m[14] + m[13] * m[2] * m[7] - m[13] * m[3] * m[6];
      inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15] - m[4] * m[3] * m[14] - m[12] * m[2] * m[7] + m[12] * m[3] * m[6];
      inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15] + m[4] * m[3] * m[13] + m[12] * m[1] * m[7] - m[12] * m[3] * m[5];
      inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14] - m[4] * m[2] * m[13] - m[12] * m[1] * m[6] + m[12] * m[2] * m[5];
      inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11] - m[5] * m[3] * m[10] - m[9] * m[2] * m[7] + m[9] * m[3] * m[6];
      inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11] + m[4] * m[3] * m[10] + m[8] * m[2] * m[7] - m[8] * m[3] * m[6];
      inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11] - m[4] * m[3] * m[9] - m[8] * m[1] * m[7] + m[8] * m[3] * m[5];
      inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10] + m[4] * m[2] * m[9] + m[8] * m[1] * m[6] - m[8] * m[2] * m[5];
      const det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
      if (det === 0 || !isFinite(det)) { for (let i = 0; i < 16; i++) m[i] = 0; return this; }
      for (let i = 0; i < 16; i++) m[i] = inv[i] / det;
      return this;
    }
    makeTranslation(x, y, z) { if (x && x.isVector3) { z = x.z; y = x.y; x = x.x; } return this.set(1, 0, 0, x, 0, 1, 0, y, 0, 0, 1, z, 0, 0, 0, 1); }
    makeScale(x, y, z) { return this.set(x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1); }
    makeRotationX(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(1, 0, 0, 0, 0, c, -s, 0, 0, s, c, 0, 0, 0, 0, 1); }
    makeRotationY(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(c, 0, s, 0, 0, 1, 0, 0, -s, 0, c, 0, 0, 0, 0, 1); }
    makeRotationZ(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(c, -s, 0, 0, s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1); }
    makeRotationAxis(axis, angle) {
      const c = Math.cos(angle), s = Math.sin(angle), t = 1 - c, x = axis.x, y = axis.y, z = axis.z;
      return this.set(t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0, t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0, t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0, 0, 0, 0, 1);
    }
    makeRotationFromQuaternion(q) { return this.compose(new Vector3(), q, new Vector3(1, 1, 1)); }
    makeRotationFromEuler(euler) { return this.makeRotationFromQuaternion(new Quaternion().setFromEuler(euler)); }
    // Position, rotation and scale as one matrix.
    compose(position, q, scale) {
      const x = q.x, y = q.y, z = q.z, w = q.w, sx = scale.x, sy = scale.y, sz = scale.z;
      const xx = x * (x + x), xy = x * (y + y), xz = x * (z + z), yy = y * (y + y), yz = y * (z + z), zz = z * (z + z), wx = w * (x + x), wy = w * (y + y), wz = w * (z + z);
      return this.set(
        (1 - (yy + zz)) * sx, (xy - wz) * sy, (xz + wy) * sz, position.x,
        (xy + wz) * sx, (1 - (xx + zz)) * sy, (yz - wx) * sz, position.y,
        (xz - wy) * sx, (yz + wx) * sy, (1 - (xx + yy)) * sz, position.z,
        0, 0, 0, 1);
    }
    decompose(position, quaternion, scale) {
      const e = this.elements;
      let sx = Math.hypot(e[0], e[1], e[2]);
      const sy = Math.hypot(e[4], e[5], e[6]), sz = Math.hypot(e[8], e[9], e[10]);
      if (this.determinant() < 0) sx = -sx;
      position.x = e[12]; position.y = e[13]; position.z = e[14];
      const r = new Matrix4().copy(this), m = r.elements;
      for (let i = 0; i < 3; i++) { m[i] /= sx || 1; m[4 + i] /= sy || 1; m[8 + i] /= sz || 1; }
      quaternion.setFromRotationMatrix(r);
      scale.x = sx; scale.y = sy; scale.z = sz;
      return this;
    }
    // The rotation that turns −z from `eye` towards `target` (a camera's); the position is left alone.
    lookAt(eye, target, up) {
      const z = new Vector3().subVectors(eye, target);
      if (z.lengthSq() === 0) z.z = 1;
      z.normalize();
      const x = new Vector3().crossVectors(up, z);
      if (x.lengthSq() === 0) {
        // Looking straight along `up`: nudge it.
        if (Math.abs(up.z) === 1) z.x += 0.0001; else z.z += 0.0001;
        z.normalize();
        x.crossVectors(up, z);
      }
      x.normalize();
      const y = new Vector3().crossVectors(z, x), e = this.elements;
      e[0] = x.x; e[4] = y.x; e[8] = z.x;
      e[1] = x.y; e[5] = y.y; e[9] = z.y;
      e[2] = x.z; e[6] = y.z; e[10] = z.z;
      return this;
    }
    extractRotation(m) {
      const e = this.elements, s = m.elements;
      const sx = 1 / (Math.hypot(s[0], s[1], s[2]) || 1), sy = 1 / (Math.hypot(s[4], s[5], s[6]) || 1), sz = 1 / (Math.hypot(s[8], s[9], s[10]) || 1);
      e[0] = s[0] * sx; e[1] = s[1] * sx; e[2] = s[2] * sx; e[3] = 0;
      e[4] = s[4] * sy; e[5] = s[5] * sy; e[6] = s[6] * sy; e[7] = 0;
      e[8] = s[8] * sz; e[9] = s[9] * sz; e[10] = s[10] * sz; e[11] = 0;
      e[12] = 0; e[13] = 0; e[14] = 0; e[15] = 1;
      return this;
    }
    setPosition(x, y, z) { if (x && x.isVector3) { z = x.z; y = x.y; x = x.x; } const e = this.elements; e[12] = x; e[13] = y; e[14] = z; return this; }
    scale(v) { const e = this.elements; for (let i = 0; i < 4; i++) { e[i] *= v.x; e[4 + i] *= v.y; e[8 + i] *= v.z; } return this; }
    getMaxScaleOnAxis() { const e = this.elements; return Math.max(Math.hypot(e[0], e[1], e[2]), Math.hypot(e[4], e[5], e[6]), Math.hypot(e[8], e[9], e[10])); }
    // Three.js's projections: the camera looks down −z; depth runs −1 (near) to 1 (far).
    makePerspective(left, right, top, bottom, near, far) {
      return this.set(2 * near / (right - left), 0, (right + left) / (right - left), 0, 0, 2 * near / (top - bottom), (top + bottom) / (top - bottom), 0, 0, 0, -(far + near) / (far - near), -2 * far * near / (far - near), 0, 0, -1, 0);
    }
    makeOrthographic(left, right, top, bottom, near, far) {
      const w = 1 / (right - left), h = 1 / (top - bottom), p = 1 / (far - near);
      return this.set(2 * w, 0, 0, -(right + left) * w, 0, 2 * h, 0, -(top + bottom) * h, 0, 0, -2 * p, -(far + near) * p, 0, 0, 0, 1);
    }
  }
  Matrix4.prototype.isMatrix4 = true;

  class Quaternion {
    constructor(x = 0, y = 0, z = 0, w = 1) { this._x = x; this._y = y; this._z = z; this._w = w; this._onChange = null; }
    get x() { return this._x; } set x(v) { this._x = v; this._changed(); }
    get y() { return this._y; } set y(v) { this._y = v; this._changed(); }
    get z() { return this._z; } set z(v) { this._z = v; this._changed(); }
    get w() { return this._w; } set w(v) { this._w = v; this._changed(); }
    _changed() { if (this._onChange) this._onChange(); }
    set(x, y, z, w) { this._x = x; this._y = y; this._z = z; this._w = w; this._changed(); return this; }
    identity() { return this.set(0, 0, 0, 1); }
    clone() { return new Quaternion(this._x, this._y, this._z, this._w); }
    copy(q) { return this.set(q.x, q.y, q.z, q.w); }
    setFromEuler(euler, update = true) {
      const c1 = Math.cos(euler._x / 2), c2 = Math.cos(euler._y / 2), c3 = Math.cos(euler._z / 2), s1 = Math.sin(euler._x / 2), s2 = Math.sin(euler._y / 2), s3 = Math.sin(euler._z / 2);
      // The sign of each cross term depends on the order the three turns are applied in.
      const sign = { XYZ: [1, -1, 1, -1], YXZ: [1, -1, -1, 1], ZXY: [-1, 1, 1, -1], ZYX: [-1, 1, -1, 1], YZX: [1, 1, -1, -1], XZY: [-1, -1, 1, 1] }[euler._order] || [1, -1, 1, -1];
      this._x = s1 * c2 * c3 + sign[0] * c1 * s2 * s3;
      this._y = c1 * s2 * c3 + sign[1] * s1 * c2 * s3;
      this._z = c1 * c2 * s3 + sign[2] * s1 * s2 * c3;
      this._w = c1 * c2 * c3 + sign[3] * s1 * s2 * s3;
      if (update) this._changed();
      return this;
    }
    setFromAxisAngle(axis, angle) {
      const s = Math.sin(angle / 2);
      return this.set(axis.x * s, axis.y * s, axis.z * s, Math.cos(angle / 2));
    }
    setFromRotationMatrix(m) {
      const e = m.elements, m11 = e[0], m12 = e[4], m13 = e[8], m21 = e[1], m22 = e[5], m23 = e[9], m31 = e[2], m32 = e[6], m33 = e[10], trace = m11 + m22 + m33;
      if (trace > 0) { const s = 0.5 / Math.sqrt(trace + 1); return this.set((m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s); }
      if (m11 > m22 && m11 > m33) { const s = 2 * Math.sqrt(1 + m11 - m22 - m33); return this.set(0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s); }
      if (m22 > m33) { const s = 2 * Math.sqrt(1 + m22 - m11 - m33); return this.set((m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s); }
      const s = 2 * Math.sqrt(1 + m33 - m11 - m22);
      return this.set((m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s);
    }
    // The shortest turn from one unit vector to another.
    setFromUnitVectors(from, to) {
      let r = from.dot(to) + 1;
      if (r < 1e-8) {
        r = 0;
        if (Math.abs(from.x) > Math.abs(from.z)) this.set(-from.y, from.x, 0, r); else this.set(0, -from.z, from.y, r);
      } else this.set(from.y * to.z - from.z * to.y, from.z * to.x - from.x * to.z, from.x * to.y - from.y * to.x, r);
      return this.normalize();
    }
    multiply(q) { return this.multiplyQuaternions(this, q); }
    premultiply(q) { return this.multiplyQuaternions(q, this); }
    multiplyQuaternions(a, b) {
      const ax = a._x, ay = a._y, az = a._z, aw = a._w, bx = b._x, by = b._y, bz = b._z, bw = b._w;
      return this.set(ax * bw + aw * bx + ay * bz - az * by, ay * bw + aw * by + az * bx - ax * bz, az * bw + aw * bz + ax * by - ay * bx, aw * bw - ax * bx - ay * by - az * bz);
    }
    conjugate() { return this.set(-this._x, -this._y, -this._z, this._w); }
    invert() { return this.conjugate(); }
    dot(q) { return this._x * q._x + this._y * q._y + this._z * q._z + this._w * q._w; }
    lengthSq() { return this.dot(this); }
    length() { return Math.sqrt(this.lengthSq()); }
    normalize() { const l = this.length(); return l === 0 ? this.set(0, 0, 0, 1) : this.set(this._x / l, this._y / l, this._z / l, this._w / l); }
    angleTo(q) { return 2 * Math.acos(Math.abs(clamp(this.dot(q), -1, 1))); }
    slerp(q, t) {
      if (t === 0) return this;
      if (t === 1) return this.copy(q);
      let cos = this.dot(q), bx = q._x, by = q._y, bz = q._z, bw = q._w;
      if (cos < 0) { cos = -cos; bx = -bx; by = -by; bz = -bz; bw = -bw; }
      if (cos >= 1) return this;
      const sinSq = 1 - cos * cos;
      let ka, kb;
      if (sinSq <= Number.EPSILON) { ka = 1 - t; kb = t; }
      else { const sin = Math.sqrt(sinSq), half = Math.atan2(sin, cos); ka = Math.sin((1 - t) * half) / sin; kb = Math.sin(t * half) / sin; }
      this.set(this._x * ka + bx * kb, this._y * ka + by * kb, this._z * ka + bz * kb, this._w * ka + bw * kb);
      return sinSq <= Number.EPSILON ? this.normalize() : this;
    }
    slerpQuaternions(a, b, t) { return this.copy(a).slerp(b, t); }
    equals(q) { return q._x === this._x && q._y === this._y && q._z === this._z && q._w === this._w; }
    fromArray(a, o = 0) { return this.set(a[o], a[o + 1], a[o + 2], a[o + 3]); }
    toArray(a = [], o = 0) { a[o] = this._x; a[o + 1] = this._y; a[o + 2] = this._z; a[o + 3] = this._w; return a; }
    *[Symbol.iterator]() { yield this._x; yield this._y; yield this._z; yield this._w; }
  }
  Quaternion.prototype.isQuaternion = true;

  const EULER_ORDERS = ['XYZ', 'YXZ', 'ZXY', 'ZYX', 'YZX', 'XZY'];
  class Euler {
    constructor(x = 0, y = 0, z = 0, order = 'XYZ') { this._x = x; this._y = y; this._z = z; this._order = order; this._onChange = null; }
    get x() { return this._x; } set x(v) { this._x = v; this._changed(); }
    get y() { return this._y; } set y(v) { this._y = v; this._changed(); }
    get z() { return this._z; } set z(v) { this._z = v; this._changed(); }
    get order() { return this._order; }
    set order(v) {
      if (!EULER_ORDERS.includes(v)) throw new Error(`Euler order "${v}" isn't one of ${EULER_ORDERS.join(', ')}`);
      this._order = v; this._changed();
    }
    _changed() { if (this._onChange) this._onChange(); }
    set(x, y, z, order = this._order) { this._x = x; this._y = y; this._z = z; this._order = order; this._changed(); return this; }
    clone() { return new Euler(this._x, this._y, this._z, this._order); }
    copy(e) { return this.set(e._x, e._y, e._z, e._order); }
    setFromRotationMatrix(m, order = this._order, update = true) {
      const e = m.elements, m11 = e[0], m12 = e[4], m13 = e[8], m21 = e[1], m22 = e[5], m23 = e[9], m31 = e[2], m32 = e[6], m33 = e[10];
      const lim = 0.9999999;
      let x, y, z;
      switch (order) {
        case 'YXZ':
          x = Math.asin(-clamp(m23, -1, 1));
          if (Math.abs(m23) < lim) { y = Math.atan2(m13, m33); z = Math.atan2(m21, m22); } else { y = Math.atan2(-m31, m11); z = 0; }
          break;
        case 'ZXY':
          x = Math.asin(clamp(m32, -1, 1));
          if (Math.abs(m32) < lim) { y = Math.atan2(-m31, m33); z = Math.atan2(-m12, m22); } else { y = 0; z = Math.atan2(m21, m11); }
          break;
        case 'ZYX':
          y = Math.asin(-clamp(m31, -1, 1));
          if (Math.abs(m31) < lim) { x = Math.atan2(m32, m33); z = Math.atan2(m21, m11); } else { x = 0; z = Math.atan2(-m12, m22); }
          break;
        case 'YZX':
          z = Math.asin(clamp(m21, -1, 1));
          if (Math.abs(m21) < lim) { x = Math.atan2(-m23, m22); y = Math.atan2(-m31, m11); } else { x = 0; y = Math.atan2(m13, m33); }
          break;
        case 'XZY':
          z = Math.asin(-clamp(m12, -1, 1));
          if (Math.abs(m12) < lim) { x = Math.atan2(m32, m22); y = Math.atan2(m13, m11); } else { x = Math.atan2(-m23, m33); y = 0; }
          break;
        default:
          y = Math.asin(clamp(m13, -1, 1));
          if (Math.abs(m13) < lim) { x = Math.atan2(-m23, m33); z = Math.atan2(-m12, m11); } else { x = Math.atan2(m32, m22); z = 0; }
      }
      this._x = x; this._y = y; this._z = z; this._order = order;
      if (update) this._changed();
      return this;
    }
    setFromQuaternion(q, order = this._order, update = true) { return this.setFromRotationMatrix(new Matrix4().makeRotationFromQuaternion(q), order, update); }
    setFromVector3(v, order = this._order) { return this.set(v.x, v.y, v.z, order); }
    reorder(order) { return this.setFromQuaternion(new Quaternion().setFromEuler(this), order); }
    equals(e) { return e._x === this._x && e._y === this._y && e._z === this._z && e._order === this._order; }
    fromArray(a) { return this.set(a[0], a[1], a[2], a[3] || this._order); }
    toArray(a = [], o = 0) { a[o] = this._x; a[o + 1] = this._y; a[o + 2] = this._z; a[o + 3] = this._order; return a; }
    *[Symbol.iterator]() { yield this._x; yield this._y; yield this._z; yield this._order; }
  }
  Euler.prototype.isEuler = true;

  class Box3 {
    constructor(min = new Vector3(Infinity, Infinity, Infinity), max = new Vector3(-Infinity, -Infinity, -Infinity)) { this.min = min; this.max = max; }
    set(min, max) { this.min.copy(min); this.max.copy(max); return this; }
    makeEmpty() { this.min.setScalar(Infinity); this.max.setScalar(-Infinity); return this; }
    isEmpty() { return this.max.x < this.min.x || this.max.y < this.min.y || this.max.z < this.min.z; }
    clone() { return new Box3(this.min.clone(), this.max.clone()); }
    copy(b) { return this.set(b.min, b.max); }
    expandByPoint(p) { this.min.min(p); this.max.max(p); return this; }
    expandByScalar(s) { this.min.addScalar(-s); this.max.addScalar(s); return this; }
    setFromPoints(points) { this.makeEmpty(); for (const p of points) this.expandByPoint(vec3(p)); return this; }
    setFromCenterAndSize(center, size) { const h = size.clone().multiplyScalar(0.5); this.min.copy(center).sub(h); this.max.copy(center).add(h); return this; }
    // The box around an object and its children, in the world.
    setFromObject(object) { this.makeEmpty(); return this.expandByObject(object); }
    expandByObject(object) {
      object.updateWorldMatrix(true, true);
      object.traverse(o => {
        const a = o.geometry && o.geometry.attributes && o.geometry.attributes.position;
        if (!a) return;
        const p = new Vector3();
        for (let i = 0; i < a.count; i++) this.expandByPoint(p.fromBufferAttribute(a, i).applyMatrix4(o.matrixWorld));
      });
      return this;
    }
    getCenter(target = new Vector3()) { return this.isEmpty() ? target.set(0, 0, 0) : target.addVectors(this.min, this.max).multiplyScalar(0.5); }
    getSize(target = new Vector3()) { return this.isEmpty() ? target.set(0, 0, 0) : target.subVectors(this.max, this.min); }
    containsPoint(p) { return !(p.x < this.min.x || p.x > this.max.x || p.y < this.min.y || p.y > this.max.y || p.z < this.min.z || p.z > this.max.z); }
    union(b) { this.min.min(b.min); this.max.max(b.max); return this; }
    getBoundingSphere(target = new Sphere()) { this.getCenter(target.center); target.radius = this.isEmpty() ? 0 : this.getSize(new Vector3()).length() / 2; return target; }
  }
  class Sphere {
    constructor(center = new Vector3(), radius = -1) { this.center = center; this.radius = radius; }
  }
  Box3.prototype.isBox3 = true;

  // A plane as Three.js writes one: the points p with normal · p + constant = 0.
  class Plane {
    constructor(normal = new Vector3(1, 0, 0), constant = 0) { this.normal = normal; this.constant = constant; }
    set(normal, constant) { this.normal.copy(normal); this.constant = constant; return this; }
    setFromNormalAndCoplanarPoint(normal, point) { this.normal.copy(normal); this.constant = -point.dot(this.normal); return this; }
    setFromCoplanarPoints(a, b, c) {
      const n = new Vector3().subVectors(c, b).cross(new Vector3().subVectors(a, b)).normalize();
      return this.setFromNormalAndCoplanarPoint(n, a);
    }
    distanceToPoint(p) { return this.normal.dot(p) + this.constant; }
    projectPoint(p, target = new Vector3()) { return target.copy(p).addScaledVector(this.normal, -this.distanceToPoint(p)); }
    clone() { return new Plane(this.normal.clone(), this.constant); }
  }
  Plane.prototype.isPlane = true;

  const MathUtils = {
    DEG2RAD: DEG, RAD2DEG: 1 / DEG,
    degToRad: d => d * DEG,
    radToDeg: r => r / DEG,
    clamp,
    lerp: (a, b, t) => (1 - t) * a + t * b,
    inverseLerp: (a, b, v) => (a !== b ? (v - a) / (b - a) : 0),
    mapLinear: (x, a1, a2, b1, b2) => b1 + (x - a1) * (b2 - b1) / (a2 - a1),
    damp: (a, b, lambda, dt) => a + (b - a) * (1 - Math.exp(-lambda * dt)),
    pingpong: (x, length = 1) => length - Math.abs(((x % (length * 2)) + length * 2) % (length * 2) - length),
    smoothstep: (x, lo, hi) => { if (x <= lo) return 0; if (x >= hi) return 1; x = (x - lo) / (hi - lo); return x * x * (3 - 2 * x); },
    smootherstep: (x, lo, hi) => { if (x <= lo) return 0; if (x >= hi) return 1; x = (x - lo) / (hi - lo); return x * x * x * (x * (x * 6 - 15) + 10); },
    euclideanModulo: (n, m) => ((n % m) + m) % m,
    randFloat: (lo, hi) => lo + Math.random() * (hi - lo),
    randFloatSpread: range => range * (0.5 - Math.random()),
    randInt: (lo, hi) => lo + Math.floor(Math.random() * (hi - lo + 1)),
    // Random numbers that are the same on every draw: seededRandom(seed) starts a sequence, seededRandom() continues it.
    seededRandom: (() => { let seed = 1234567; return s => { if (s !== undefined) seed = s; let t = seed += 0x6D2B79F5; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; })(),
    isPowerOfTwo: v => (v & (v - 1)) === 0 && v !== 0,
  };

  // ================= curves =================

  class Curve {
    constructor() { this.arcLengthDivisions = 200; this._lengths = null; }
    getPoint() { throw new Error('A Curve needs getPoint(t, target): use CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3 or CubicBezierCurve3, or extend Curve with one'); }
    // By distance along the curve (u from 0 to 1), where getPoint goes by the curve's own parameter.
    getPointAt(u, target) { return this.getPoint(this.getUtoTmapping(u), target); }
    getPoints(divisions = 5) { const out = []; for (let i = 0; i <= divisions; i++) out.push(this.getPoint(i / divisions)); return out; }
    getSpacedPoints(divisions = 5) { const out = []; for (let i = 0; i <= divisions; i++) out.push(this.getPointAt(i / divisions)); return out; }
    getLength() { const l = this.getLengths(); return l[l.length - 1]; }
    getLengths(divisions = this.arcLengthDivisions) {
      if (this._lengths && this._lengths.length === divisions + 1) return this._lengths;
      const out = [0];
      let last = this.getPoint(0), sum = 0;
      for (let i = 1; i <= divisions; i++) { const p = this.getPoint(i / divisions); sum += p.distanceTo(last); out.push(sum); last = p; }
      return (this._lengths = out);
    }
    updateArcLengths() { this._lengths = null; this.getLengths(); }
    getUtoTmapping(u, distance) {
      const lengths = this.getLengths(), n = lengths.length, want = distance != null ? distance : u * lengths[n - 1];
      let lo = 0, hi = n - 1;
      while (lo <= hi) {
        const mid = Math.floor(lo + (hi - lo) / 2), d = lengths[mid] - want;
        if (d < 0) lo = mid + 1; else if (d > 0) hi = mid - 1; else { hi = mid; break; }
      }
      const i = Math.max(0, hi);
      if (lengths[i] === want) return i / (n - 1);
      const span = lengths[i + 1] - lengths[i];
      return (i + (span > 0 ? (want - lengths[i]) / span : 0)) / (n - 1);
    }
    getTangent(t, target = new Vector3()) {
      const d = 0.0001, a = this.getPoint(Math.max(0, t - d)), b = this.getPoint(Math.min(1, t + d));
      return target.copy(b).sub(a).normalize();
    }
    getTangentAt(u, target) { return this.getTangent(this.getUtoTmapping(u), target); }
    // Frames along the curve that turn as little as they can from one to the next (for tubes).
    computeFrenetFrames(segments, closed) {
      const tangents = [], normals = [], binormals = [];
      for (let i = 0; i <= segments; i++) tangents.push(this.getTangentAt(i / segments, new Vector3()));
      // Start with the normal across the axis the first tangent leans on least.
      const t0 = tangents[0], ax = Math.abs(t0.x), ay = Math.abs(t0.y), az = Math.abs(t0.z);
      const least = ax <= ay && ax <= az ? new Vector3(1, 0, 0) : ay <= az ? new Vector3(0, 1, 0) : new Vector3(0, 0, 1);
      const side = new Vector3().crossVectors(t0, least).normalize();
      normals.push(new Vector3().crossVectors(t0, side));
      binormals.push(new Vector3().crossVectors(t0, normals[0]));
      for (let i = 1; i <= segments; i++) {
        const n = normals[i - 1].clone(), axis = new Vector3().crossVectors(tangents[i - 1], tangents[i]);
        if (axis.length() > Number.EPSILON) {
          axis.normalize();
          n.applyAxisAngle(axis, Math.acos(clamp(tangents[i - 1].dot(tangents[i]), -1, 1)));
        }
        normals.push(n);
        binormals.push(new Vector3().crossVectors(tangents[i], n));
      }
      if (closed) {
        // Spread the twist left at the seam along the whole loop.
        let theta = Math.acos(clamp(normals[0].dot(normals[segments]), -1, 1)) / segments;
        if (tangents[0].dot(new Vector3().crossVectors(normals[0], normals[segments])) > 0) theta = -theta;
        for (let i = 1; i <= segments; i++) {
          normals[i].applyAxisAngle(tangents[i], theta * i);
          binormals[i].crossVectors(tangents[i], normals[i]);
        }
      }
      return { tangents, normals, binormals };
    }
  }
  Curve.prototype.isCurve = true;

  class LineCurve3 extends Curve {
    constructor(v1 = new Vector3(), v2 = new Vector3()) { super(); this.v1 = vec3(v1); this.v2 = vec3(v2); }
    getPoint(t, target = new Vector3()) { return target.lerpVectors(this.v1, this.v2, t); }
    getPointAt(u, target) { return this.getPoint(u, target); }
    getTangent(t, target = new Vector3()) { return target.subVectors(this.v2, this.v1).normalize(); }
  }
  class QuadraticBezierCurve3 extends Curve {
    constructor(v0 = new Vector3(), v1 = new Vector3(), v2 = new Vector3()) { super(); this.v0 = vec3(v0); this.v1 = vec3(v1); this.v2 = vec3(v2); }
    getPoint(t, target = new Vector3()) {
      const k = 1 - t, a = k * k, b = 2 * k * t, c = t * t;
      return target.set(a * this.v0.x + b * this.v1.x + c * this.v2.x, a * this.v0.y + b * this.v1.y + c * this.v2.y, a * this.v0.z + b * this.v1.z + c * this.v2.z);
    }
  }
  class CubicBezierCurve3 extends Curve {
    constructor(v0 = new Vector3(), v1 = new Vector3(), v2 = new Vector3(), v3 = new Vector3()) { super(); this.v0 = vec3(v0); this.v1 = vec3(v1); this.v2 = vec3(v2); this.v3 = vec3(v3); }
    getPoint(t, target = new Vector3()) {
      const k = 1 - t, a = k * k * k, b = 3 * k * k * t, c = 3 * k * t * t, d = t * t * t;
      return target.set(a * this.v0.x + b * this.v1.x + c * this.v2.x + d * this.v3.x, a * this.v0.y + b * this.v1.y + c * this.v2.y + d * this.v3.y, a * this.v0.z + b * this.v1.z + c * this.v2.z + d * this.v3.z);
    }
  }
  // A smooth curve through its points. `curveType`: 'centripetal' (the default), 'chordal', or 'catmullrom' with a `tension`.
  class CatmullRomCurve3 extends Curve {
    constructor(points = [], closed = false, curveType = 'centripetal', tension = 0.5) {
      super();
      this.points = points.map(p => vec3(p, 'A point of a CatmullRomCurve3'));
      this.closed = closed; this.curveType = curveType; this.tension = tension;
    }
    getPoint(t, target = new Vector3()) {
      const pts = this.points, l = pts.length;
      if (l === 0) return target.set(0, 0, 0);
      if (l === 1) return target.copy(pts[0]);
      const p = (l - (this.closed ? 0 : 1)) * t;
      let i = Math.floor(p), w = p - i;
      if (this.closed) i += i > 0 ? 0 : (Math.floor(Math.abs(i) / l) + 1) * l;
      else if (w === 0 && i === l - 1) { i = l - 2; w = 1; }
      // The four points around the span; past an open curve's ends, one mirrored through the end.
      const p1 = pts[i % l], p2 = pts[(i + 1) % l];
      const p0 = this.closed || i > 0 ? pts[(i - 1 + l) % l] : new Vector3().subVectors(pts[0], pts[1]).add(pts[0]);
      const p3 = this.closed || i + 2 < l ? pts[(i + 2) % l] : new Vector3().subVectors(pts[l - 1], pts[l - 2]).add(pts[l - 1]);
      const out = [0, 0, 0];
      if (this.curveType === 'catmullrom') {
        for (let k = 0; k < 3; k++) {
          const c = 'xyz'[k], x0 = p0[c], x1 = p1[c], x2 = p2[c], x3 = p3[c];
          out[k] = hermite(x1, x2, this.tension * (x2 - x0), this.tension * (x3 - x1), w);
        }
      } else {
        const pow = this.curveType === 'chordal' ? 0.5 : 0.25;
        let dt0 = Math.pow(p0.distanceToSquared(p1), pow), dt1 = Math.pow(p1.distanceToSquared(p2), pow), dt2 = Math.pow(p2.distanceToSquared(p3), pow);
        if (dt1 < 1e-4) dt1 = 1;
        if (dt0 < 1e-4) dt0 = dt1;
        if (dt2 < 1e-4) dt2 = dt1;
        for (let k = 0; k < 3; k++) {
          const c = 'xyz'[k], x0 = p0[c], x1 = p1[c], x2 = p2[c], x3 = p3[c];
          const t1 = ((x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1) * dt1;
          const t2 = ((x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2) * dt1;
          out[k] = hermite(x1, x2, t1, t2, w);
        }
      }
      return target.set(out[0], out[1], out[2]);
    }
  }
  // The cubic from x0 to x1 with slopes t0 and t1, at w.
  function hermite(x0, x1, t0, t1, w) {
    return x0 + t0 * w + (-3 * x0 + 3 * x1 - 2 * t0 - t1) * w * w + (2 * x0 - 2 * x1 + t0 + t1) * w * w * w;
  }

  // ================= the scene graph =================

  let objectSerial = 0;
  class Object3D {
    constructor() {
      this.id = ++objectSerial;
      this.name = ''; this.type = 'Object3D';
      this.parent = null; this.children = [];
      this.up = new Vector3(0, 1, 0);
      this._position = new Vector3(); this._rotation = new Euler(); this._quaternion = new Quaternion(); this._scale = new Vector3(1, 1, 1);
      // A turn written either way is the same turn: each follows the other, as in Three.js.
      this._rotation._onChange = () => this._quaternion.setFromEuler(this._rotation, false);
      this._quaternion._onChange = () => this._rotation.setFromQuaternion(this._quaternion, undefined, false);
      this.matrix = new Matrix4(); this.matrixWorld = new Matrix4(); this.matrixAutoUpdate = true;
      this.visible = true; this.renderOrder = 0; this.userData = {};
      this._shadow = false;
    }
    // Three.js keeps these four objects for an object's life; assigning one copies it in.
    get position() { return this._position; } set position(v) { this._position.copy(vec3(v, 'position')); }
    get scale() { return this._scale; } set scale(v) { if (typeof v === 'number') this._scale.setScalar(v); else this._scale.copy(vec3(v, 'scale')); }
    get rotation() { return this._rotation; } set rotation(v) { if (v && v.isEuler) this._rotation.copy(v); else { const p = vec3(v, 'rotation'); this._rotation.set(p.x, p.y, p.z); } }
    get quaternion() { return this._quaternion; } set quaternion(q) { this._quaternion.copy(q); }
    // Shadows aren't drawn; f.render says so once it sees these asked for.
    get castShadow() { return false; } set castShadow(v) { if (v) this._shadow = true; }
    get receiveShadow() { return false; } set receiveShadow(v) { if (v) this._shadow = true; }
    add(...objects) {
      for (const o of objects) {
        if (!(o instanceof Object3D)) throw new Error(`${this.type}.add takes objects of the scene (a Mesh, Line, Points, Group, light or helper), not ${describe(o)}`);
        if (o === this) throw new Error(`${this.type}.add: an object can't be its own child`);
        if (o.parent) o.parent.remove(o);
        o.parent = this;
        this.children.push(o);
      }
      return this;
    }
    remove(...objects) {
      for (const o of objects) {
        const i = this.children.indexOf(o);
        if (i >= 0) { this.children.splice(i, 1); o.parent = null; }
      }
      return this;
    }
    removeFromParent() { if (this.parent) this.parent.remove(this); return this; }
    clear() { for (const c of this.children) c.parent = null; this.children.length = 0; return this; }
    attach(object) {
      this.updateWorldMatrix(true, false);
      const m = new Matrix4().copy(this.matrixWorld).invert();
      if (object.parent) { object.parent.updateWorldMatrix(true, false); m.multiply(object.parent.matrixWorld); }
      object.applyMatrix4(m);
      return this.add(object);
    }
    traverse(fn) { fn(this); for (const c of this.children.slice()) c.traverse(fn); }
    traverseVisible(fn) { if (!this.visible) return; fn(this); for (const c of this.children.slice()) c.traverseVisible(fn); }
    getObjectByName(name) { let found; this.traverse(o => { if (!found && o.name === name) found = o; }); return found; }
    getObjectById(id) { let found; this.traverse(o => { if (!found && o.id === id) found = o; }); return found; }
    updateMatrix() { this.matrix.compose(this._position, this._quaternion, this._scale); return this; }
    updateMatrixWorld() {
      if (this.matrixAutoUpdate) this.updateMatrix();
      if (this.parent) this.matrixWorld.multiplyMatrices(this.parent.matrixWorld, this.matrix); else this.matrixWorld.copy(this.matrix);
      for (const c of this.children) c.updateMatrixWorld();
    }
    updateWorldMatrix(parents, children) {
      if (parents && this.parent) this.parent.updateWorldMatrix(true, false);
      if (this.matrixAutoUpdate) this.updateMatrix();
      if (this.parent) this.matrixWorld.multiplyMatrices(this.parent.matrixWorld, this.matrix); else this.matrixWorld.copy(this.matrix);
      if (children) for (const c of this.children) c.updateWorldMatrix(false, true);
    }
    applyMatrix4(m) {
      if (this.matrixAutoUpdate) this.updateMatrix();
      this.matrix.premultiply(m);
      this.matrix.decompose(this._position, this._quaternion, this._scale);
      return this;
    }
    applyQuaternion(q) { this._quaternion.premultiply(q); return this; }
    setRotationFromEuler(e) { this._quaternion.setFromEuler(e); return this; }
    setRotationFromAxisAngle(axis, angle) { this._quaternion.setFromAxisAngle(axis, angle); return this; }
    setRotationFromQuaternion(q) { this._quaternion.copy(q); return this; }
    setRotationFromMatrix(m) { this._quaternion.setFromRotationMatrix(m); return this; }
    rotateOnAxis(axis, angle) { this._quaternion.multiply(new Quaternion().setFromAxisAngle(axis, angle)); return this; }
    rotateOnWorldAxis(axis, angle) { this._quaternion.premultiply(new Quaternion().setFromAxisAngle(axis, angle)); return this; }
    rotateX(a) { return this.rotateOnAxis(new Vector3(1, 0, 0), a); }
    rotateY(a) { return this.rotateOnAxis(new Vector3(0, 1, 0), a); }
    rotateZ(a) { return this.rotateOnAxis(new Vector3(0, 0, 1), a); }
    translateOnAxis(axis, distance) { this._position.add(axis.clone().applyQuaternion(this._quaternion).multiplyScalar(distance)); return this; }
    translateX(d) { return this.translateOnAxis(new Vector3(1, 0, 0), d); }
    translateY(d) { return this.translateOnAxis(new Vector3(0, 1, 0), d); }
    translateZ(d) { return this.translateOnAxis(new Vector3(0, 0, 1), d); }
    localToWorld(v) { this.updateWorldMatrix(true, false); return v.applyMatrix4(this.matrixWorld); }
    worldToLocal(v) { this.updateWorldMatrix(true, false); return v.applyMatrix4(new Matrix4().copy(this.matrixWorld).invert()); }
    getWorldPosition(target = new Vector3()) { this.updateWorldMatrix(true, false); return target.setFromMatrixPosition(this.matrixWorld); }
    getWorldQuaternion(target = new Quaternion()) { this.updateWorldMatrix(true, false); this.matrixWorld.decompose(new Vector3(), target, new Vector3()); return target; }
    getWorldScale(target = new Vector3()) { this.updateWorldMatrix(true, false); this.matrixWorld.decompose(new Vector3(), new Quaternion(), target); return target; }
    getWorldDirection(target = new Vector3()) {
      this.updateWorldMatrix(true, false);
      const e = this.matrixWorld.elements;
      target.set(e[8], e[9], e[10]).normalize();
      return this.isCamera ? target.negate() : target;
    }
    // Turns the object's +z (a camera's or a light's −z) towards a point of the world.
    lookAt(x, y, z) {
      const target = x && typeof x === 'object' ? vec3(x, 'lookAt') : new Vector3(x, y, z);
      this.updateWorldMatrix(true, false);
      const here = new Vector3().setFromMatrixPosition(this.matrixWorld), m = new Matrix4();
      if (this.isCamera || this.isLight) m.lookAt(here, target, this.up); else m.lookAt(target, here, this.up);
      this._quaternion.setFromRotationMatrix(m);
      if (this.parent) {
        const q = new Quaternion().setFromRotationMatrix(new Matrix4().extractRotation(this.parent.matrixWorld));
        this._quaternion.premultiply(q.invert());
      }
      return this;
    }
    clone(recursive = true) { return new this.constructor().copy(this, recursive); }
    copy(source, recursive = true) {
      this.name = source.name;
      this.up.copy(source.up);
      this._position.copy(source._position); this._quaternion.copy(source._quaternion); this._scale.copy(source._scale);
      this.matrix.copy(source.matrix); this.matrixWorld.copy(source.matrixWorld); this.matrixAutoUpdate = source.matrixAutoUpdate;
      this.visible = source.visible; this.renderOrder = source.renderOrder; this.userData = Object.assign({}, source.userData);
      if (source.geometry !== undefined) this.geometry = source.geometry;
      if (source.material !== undefined) this.material = source.material;
      if (recursive) for (const c of source.children) this.add(c.clone());
      return this;
    }
  }
  Object3D.prototype.isObject3D = true;
  const describe = v => (v === null ? 'null' : v === undefined ? 'undefined' : typeof v === 'object' ? (v.constructor && v.constructor.name !== 'Object' ? `a ${v.constructor.name}` : 'a plain object') : `${typeof v} ${JSON.stringify(v)}`);

  class Group extends Object3D { constructor() { super(); this.type = 'Group'; } }
  Group.prototype.isGroup = true;
  class Scene extends Object3D {
    constructor() { super(); this.type = 'Scene'; this.background = null; this.fog = null; this.environment = null; }
    copy(source, recursive) { super.copy(source, recursive); this.background = source.background; return this; }
  }
  Scene.prototype.isScene = true;

  class Camera extends Object3D {
    constructor() {
      super(); this.type = 'Camera';
      this.matrixWorldInverse = new Matrix4(); this.projectionMatrix = new Matrix4(); this.projectionMatrixInverse = new Matrix4();
      this.zoom = 1;
      // Where f.render last drew with this camera (f.project and f.unproject measure in it), and its f.orbit.
      this._rect = null; this._orbit = null; this._auto = false;
    }
    updateMatrixWorld() { super.updateMatrixWorld(); this.matrixWorldInverse.copy(this.matrixWorld).invert(); }
    updateWorldMatrix(parents, children) { super.updateWorldMatrix(parents, children); this.matrixWorldInverse.copy(this.matrixWorld).invert(); }
    copy(source, recursive) {
      super.copy(source, recursive);
      this.matrixWorldInverse.copy(source.matrixWorldInverse); this.projectionMatrix.copy(source.projectionMatrix); this.projectionMatrixInverse.copy(source.projectionMatrixInverse);
      for (const k of ['zoom', 'fov', 'aspect', 'near', 'far', 'left', 'right', 'top', 'bottom']) if (source[k] !== undefined) this[k] = source[k];
      return this;
    }
  }
  Camera.prototype.isCamera = true;
  // `fov` is the vertical angle in degrees.
  class PerspectiveCamera extends Camera {
    constructor(fov = 50, aspect = 1, near = 0.1, far = 2000) {
      super(); this.type = 'PerspectiveCamera';
      this.fov = fov; this.aspect = aspect; this.near = near; this.far = far;
      this.updateProjectionMatrix();
    }
    updateProjectionMatrix() {
      const top = this.near * Math.tan(this.fov * DEG / 2) / this.zoom, height = 2 * top, width = this.aspect * height, left = -width / 2;
      this.projectionMatrix.makePerspective(left, left + width, top, top - height, this.near, this.far);
      this.projectionMatrixInverse.copy(this.projectionMatrix).invert();
    }
  }
  PerspectiveCamera.prototype.isPerspectiveCamera = true;
  class OrthographicCamera extends Camera {
    constructor(left = -1, right = 1, top = 1, bottom = -1, near = 0.1, far = 2000) {
      super(); this.type = 'OrthographicCamera';
      this.left = left; this.right = right; this.top = top; this.bottom = bottom; this.near = near; this.far = far;
      this.updateProjectionMatrix();
    }
    updateProjectionMatrix() {
      const dx = (this.right - this.left) / (2 * this.zoom), dy = (this.top - this.bottom) / (2 * this.zoom), cx = (this.right + this.left) / 2, cy = (this.top + this.bottom) / 2;
      this.projectionMatrix.makeOrthographic(cx - dx, cx + dx, cy + dy, cy - dy, this.near, this.far);
      this.projectionMatrixInverse.copy(this.projectionMatrix).invert();
    }
  }
  OrthographicCamera.prototype.isOrthographicCamera = true;

  // ================= geometry =================

  class BufferAttribute {
    constructor(array, itemSize, normalized = false) {
      if (array == null || typeof array.length !== 'number') throw new Error('new THREE.BufferAttribute(array, itemSize): array is a Float32Array (or an array of numbers)');
      if (!(itemSize >= 1)) throw new Error('new THREE.BufferAttribute(array, itemSize): itemSize is how many numbers a vertex has (3 for position, normal and color)');
      this.array = array; this.itemSize = itemSize; this.normalized = normalized; this.version = 0; this.name = '';
    }
    get count() { return Math.floor(this.array.length / this.itemSize); }
    // Three.js's signal that the array was edited: the scene's next frame carries the new data.
    set needsUpdate(v) { if (v) this.version++; }
    getX(i) { return this.array[i * this.itemSize]; }
    getY(i) { return this.array[i * this.itemSize + 1]; }
    getZ(i) { return this.array[i * this.itemSize + 2]; }
    setX(i, v) { this.array[i * this.itemSize] = v; this.version++; return this; }
    setY(i, v) { this.array[i * this.itemSize + 1] = v; this.version++; return this; }
    setZ(i, v) { this.array[i * this.itemSize + 2] = v; this.version++; return this; }
    setXY(i, x, y) { const o = i * this.itemSize; this.array[o] = x; this.array[o + 1] = y; this.version++; return this; }
    setXYZ(i, x, y, z) { const o = i * this.itemSize; this.array[o] = x; this.array[o + 1] = y; this.array[o + 2] = z; this.version++; return this; }
    set(values, offset = 0) { for (let i = 0; i < values.length; i++) this.array[offset + i] = values[i]; this.version++; return this; }
    copyArray(values) { return this.set(values); }
    clone() { return new BufferAttribute(this.array.slice(), this.itemSize, this.normalized); }
    setUsage() { return this; }
  }
  BufferAttribute.prototype.isBufferAttribute = true;
  const typedAttribute = Type => class extends BufferAttribute {
    constructor(array, itemSize, normalized) { super(typeof array === 'number' ? new Type(array) : array instanceof Type ? array : new Type(array), itemSize, normalized); }
  };
  const Float32BufferAttribute = typedAttribute(Float32Array), Uint16BufferAttribute = typedAttribute(Uint16Array), Uint32BufferAttribute = typedAttribute(Uint32Array);

  class BufferGeometry {
    constructor() {
      this.type = 'BufferGeometry'; this.name = '';
      this.attributes = {}; this.index = null;
      this.boundingBox = null; this.boundingSphere = null; this.userData = {};
      this.version = 0;
    }
    setAttribute(name, attribute) {
      if (!(attribute instanceof BufferAttribute)) throw new Error(`setAttribute('${name}', attribute): attribute is a THREE.BufferAttribute, as new THREE.BufferAttribute(new Float32Array([…]), 3)`);
      this.attributes[name] = attribute; this.version++;
      return this;
    }
    getAttribute(name) { return this.attributes[name]; }
    hasAttribute(name) { return this.attributes[name] !== undefined; }
    deleteAttribute(name) { delete this.attributes[name]; this.version++; return this; }
    setIndex(index) {
      if (index == null) this.index = null;
      else if (index instanceof BufferAttribute) this.index = index;
      else this.index = new BufferAttribute(Array.from(index), 1);
      this.version++;
      return this;
    }
    getIndex() { return this.index; }
    // One position per point (Vector3, Vector2 or [x, y, z]): a line's or a point cloud's vertices.
    setFromPoints(points) {
      const out = [];
      for (const p of points) { if (p && p.isVector2) out.push(p.x, p.y, 0); else { const v = vec3(p, 'A point of setFromPoints'); out.push(v.x, v.y, v.z); } }
      return this.setAttribute('position', new BufferAttribute(new Float32Array(out), 3));
    }
    // A normal per vertex from the triangles around it, weighted by their areas.
    computeVertexNormals() {
      const pos = this.attributes.position;
      if (!pos) return this;
      const p = pos.array, n = pos.count, out = new Float32Array(n * 3), ix = this.index ? this.index.array : null, count = ix ? ix.length : n;
      for (let t = 0; t + 2 < count; t += 3) {
        const a = (ix ? ix[t] : t) * 3, b = (ix ? ix[t + 1] : t + 1) * 3, c = (ix ? ix[t + 2] : t + 2) * 3;
        const ux = p[b] - p[a], uy = p[b + 1] - p[a + 1], uz = p[b + 2] - p[a + 2], vx = p[c] - p[a], vy = p[c + 1] - p[a + 1], vz = p[c + 2] - p[a + 2];
        const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
        for (const k of [a, b, c]) { out[k] += nx; out[k + 1] += ny; out[k + 2] += nz; }
      }
      for (let i = 0; i < n * 3; i += 3) {
        const l = Math.hypot(out[i], out[i + 1], out[i + 2]) || 1;
        out[i] /= l; out[i + 1] /= l; out[i + 2] /= l;
      }
      return this.setAttribute('normal', new BufferAttribute(out, 3));
    }
    computeBoundingBox() {
      const box = new Box3(), pos = this.attributes.position, p = new Vector3();
      if (pos) for (let i = 0; i < pos.count; i++) box.expandByPoint(p.fromBufferAttribute(pos, i));
      this.boundingBox = box;
      return this;
    }
    computeBoundingSphere() {
      this.computeBoundingBox();
      const center = this.boundingBox.getCenter(), pos = this.attributes.position, p = new Vector3();
      let r = 0;
      if (pos) for (let i = 0; i < pos.count; i++) r = Math.max(r, center.distanceToSquared(p.fromBufferAttribute(pos, i)));
      this.boundingSphere = { center, radius: Math.sqrt(r) };
      return this;
    }
    applyMatrix4(m) {
      const pos = this.attributes.position, nor = this.attributes.normal, v = new Vector3();
      if (pos) { for (let i = 0; i < pos.count; i++) { v.fromBufferAttribute(pos, i).applyMatrix4(m); pos.setXYZ(i, v.x, v.y, v.z); } }
      if (nor) {
        // Normals turn by the inverse transpose.
        const k = new Matrix4().copy(m).invert().transpose();
        for (let i = 0; i < nor.count; i++) { v.fromBufferAttribute(nor, i).transformDirection(k); nor.setXYZ(i, v.x, v.y, v.z); }
      }
      this.boundingBox = null; this.boundingSphere = null; this.version++;
      return this;
    }
    translate(x, y, z) { return this.applyMatrix4(new Matrix4().makeTranslation(x, y, z)); }
    scale(x, y, z) { return this.applyMatrix4(new Matrix4().makeScale(x, y, z)); }
    rotateX(a) { return this.applyMatrix4(new Matrix4().makeRotationX(a)); }
    rotateY(a) { return this.applyMatrix4(new Matrix4().makeRotationY(a)); }
    rotateZ(a) { return this.applyMatrix4(new Matrix4().makeRotationZ(a)); }
    center() { this.computeBoundingBox(); const c = this.boundingBox.getCenter().negate(); return this.translate(c.x, c.y, c.z); }
    // Each triangle its own three vertices (so each can have its own normal and colour).
    toNonIndexed() {
      if (!this.index) return this.clone();
      const g = new BufferGeometry(), ix = this.index.array;
      for (const [name, a] of Object.entries(this.attributes)) {
        const out = new Float32Array(ix.length * a.itemSize);
        for (let i = 0; i < ix.length; i++) for (let k = 0; k < a.itemSize; k++) out[i * a.itemSize + k] = a.array[ix[i] * a.itemSize + k];
        g.setAttribute(name, new BufferAttribute(out, a.itemSize));
      }
      return g;
    }
    clone() {
      const g = new BufferGeometry();
      for (const [name, a] of Object.entries(this.attributes)) g.setAttribute(name, a.clone());
      if (this.index) g.setIndex(this.index.clone());
      if (this.parameters) g.parameters = Object.assign({}, this.parameters);
      return g;
    }
    copy(source) { const g = source.clone(); this.attributes = g.attributes; this.index = g.index; this.version++; return this; }
    setDrawRange() { return this; }
    computeTangents() { return this; }
    dispose() {}
    // Positions, normals and triangles as plain arrays (uvs are dropped: the format has no textures).
    _build(positions, normals, indices) {
      this.setAttribute('position', new BufferAttribute(new Float32Array(positions), 3));
      if (normals) this.setAttribute('normal', new BufferAttribute(new Float32Array(normals), 3));
      if (indices) this.setIndex(indices);
      return this;
    }
  }
  BufferGeometry.prototype.isBufferGeometry = true;

  const whole = (v, d, min) => Math.max(min, Math.floor(isNum(v) ? v : d));

  class BoxGeometry extends BufferGeometry {
    constructor(width = 1, height = 1, depth = 1, widthSegments = 1, heightSegments = 1, depthSegments = 1) {
      super(); this.type = 'BoxGeometry';
      this.parameters = { width, height, depth, widthSegments, heightSegments, depthSegments };
      const ws = whole(widthSegments, 1, 1), hs = whole(heightSegments, 1, 1), ds = whole(depthSegments, 1, 1);
      const positions = [], normals = [], indices = [];
      // A face: its grid runs along axes u and v (with their directions), at ±w.
      const face = (u, v, w, udir, vdir, width, height, depth, gridX, gridY) => {
        const base = positions.length / 3, p = [0, 0, 0], n = [0, 0, 0];
        for (let iy = 0; iy <= gridY; iy++) {
          for (let ix = 0; ix <= gridX; ix++) {
            p[u] = (ix / gridX - 0.5) * width * udir; p[v] = (iy / gridY - 0.5) * height * vdir; p[w] = depth / 2;
            n[u] = 0; n[v] = 0; n[w] = depth > 0 ? 1 : -1;
            positions.push(p[0], p[1], p[2]); normals.push(n[0], n[1], n[2]);
          }
        }
        for (let iy = 0; iy < gridY; iy++) {
          for (let ix = 0; ix < gridX; ix++) {
            const a = base + ix + (gridX + 1) * iy, b = base + ix + (gridX + 1) * (iy + 1), c = b + 1, d = a + 1;
            indices.push(a, b, d, b, c, d);
          }
        }
      };
      face(2, 1, 0, -1, -1, depth, height, width, ds, hs);   // +x
      face(2, 1, 0, 1, -1, depth, height, -width, ds, hs);   // −x
      face(0, 2, 1, 1, 1, width, depth, height, ws, ds);     // +y
      face(0, 2, 1, 1, -1, width, depth, -height, ws, ds);   // −y
      face(0, 1, 2, 1, -1, width, height, depth, ws, hs);    // +z
      face(0, 1, 2, -1, -1, width, height, -depth, ws, hs);  // −z
      this._build(positions, normals, indices);
    }
  }

  class SphereGeometry extends BufferGeometry {
    constructor(radius = 1, widthSegments = 32, heightSegments = 16, phiStart = 0, phiLength = Math.PI * 2, thetaStart = 0, thetaLength = Math.PI) {
      super(); this.type = 'SphereGeometry';
      this.parameters = { radius, widthSegments, heightSegments, phiStart, phiLength, thetaStart, thetaLength };
      const ws = whole(widthSegments, 32, 3), hs = whole(heightSegments, 16, 2), thetaEnd = Math.min(thetaStart + thetaLength, Math.PI);
      const positions = [], normals = [], indices = [];
      for (let iy = 0; iy <= hs; iy++) {
        const theta = thetaStart + iy / hs * thetaLength;
        for (let ix = 0; ix <= ws; ix++) {
          const phi = phiStart + ix / ws * phiLength;
          const x = -Math.cos(phi) * Math.sin(theta), y = Math.cos(theta), z = Math.sin(phi) * Math.sin(theta);
          positions.push(radius * x, radius * y, radius * z); normals.push(x, y, z);
        }
      }
      for (let iy = 0; iy < hs; iy++) {
        for (let ix = 0; ix < ws; ix++) {
          const a = iy * (ws + 1) + ix + 1, b = iy * (ws + 1) + ix, c = (iy + 1) * (ws + 1) + ix, d = (iy + 1) * (ws + 1) + ix + 1;
          // At a pole a band's quad is one triangle.
          if (iy !== 0 || thetaStart > 0) indices.push(a, b, d);
          if (iy !== hs - 1 || thetaEnd < Math.PI) indices.push(b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  class CylinderGeometry extends BufferGeometry {
    constructor(radiusTop = 1, radiusBottom = 1, height = 1, radialSegments = 32, heightSegments = 1, openEnded = false, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'CylinderGeometry';
      this.parameters = { radiusTop, radiusBottom, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength };
      const rs = whole(radialSegments, 32, 3), hs = whole(heightSegments, 1, 1), half = height / 2, slope = (radiusBottom - radiusTop) / height;
      const positions = [], normals = [], indices = [];
      for (let y = 0; y <= hs; y++) {
        const v = y / hs, radius = v * (radiusBottom - radiusTop) + radiusTop;
        for (let x = 0; x <= rs; x++) {
          const theta = x / rs * thetaLength + thetaStart, sin = Math.sin(theta), cos = Math.cos(theta), l = Math.hypot(sin, slope, cos) || 1;
          positions.push(radius * sin, -v * height + half, radius * cos); normals.push(sin / l, slope / l, cos / l);
        }
      }
      for (let x = 0; x < rs; x++) {
        for (let y = 0; y < hs; y++) {
          const a = y * (rs + 1) + x, b = (y + 1) * (rs + 1) + x, c = b + 1, d = a + 1;
          // Where a radius is zero the side comes to a point: one triangle, not two.
          if (radiusTop > 0 || y !== 0) indices.push(a, b, d);
          if (radiusBottom > 0 || y !== hs - 1) indices.push(b, c, d);
        }
      }
      const cap = top => {
        const radius = top ? radiusTop : radiusBottom, sign = top ? 1 : -1, centre = positions.length / 3;
        for (let x = 1; x <= rs; x++) { positions.push(0, half * sign, 0); normals.push(0, sign, 0); }
        const rim = positions.length / 3;
        for (let x = 0; x <= rs; x++) {
          const theta = x / rs * thetaLength + thetaStart;
          positions.push(radius * Math.sin(theta), half * sign, radius * Math.cos(theta)); normals.push(0, sign, 0);
        }
        for (let x = 0; x < rs; x++) { if (top) indices.push(rim + x, rim + x + 1, centre + x); else indices.push(rim + x + 1, rim + x, centre + x); }
      };
      if (!openEnded) { if (radiusTop > 0) cap(true); if (radiusBottom > 0) cap(false); }
      this._build(positions, normals, indices);
    }
  }
  class ConeGeometry extends CylinderGeometry {
    constructor(radius = 1, height = 1, radialSegments = 32, heightSegments = 1, openEnded = false, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(0, radius, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength);
      this.type = 'ConeGeometry';
      this.parameters = { radius, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength };
    }
  }

  // In the plane z = 0, facing +z.
  class PlaneGeometry extends BufferGeometry {
    constructor(width = 1, height = 1, widthSegments = 1, heightSegments = 1) {
      super(); this.type = 'PlaneGeometry';
      this.parameters = { width, height, widthSegments, heightSegments };
      const gx = whole(widthSegments, 1, 1), gy = whole(heightSegments, 1, 1), positions = [], normals = [], indices = [];
      for (let iy = 0; iy <= gy; iy++) for (let ix = 0; ix <= gx; ix++) { positions.push((ix / gx - 0.5) * width, (0.5 - iy / gy) * height, 0); normals.push(0, 0, 1); }
      for (let iy = 0; iy < gy; iy++) {
        for (let ix = 0; ix < gx; ix++) {
          const a = ix + (gx + 1) * iy, b = ix + (gx + 1) * (iy + 1), c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  class CircleGeometry extends BufferGeometry {
    constructor(radius = 1, segments = 32, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'CircleGeometry';
      this.parameters = { radius, segments, thetaStart, thetaLength };
      const n = whole(segments, 32, 3), positions = [0, 0, 0], normals = [0, 0, 1], indices = [];
      for (let s = 0; s <= n; s++) { const a = thetaStart + s / n * thetaLength; positions.push(radius * Math.cos(a), radius * Math.sin(a), 0); normals.push(0, 0, 1); }
      for (let i = 1; i <= n; i++) indices.push(i, i + 1, 0);
      this._build(positions, normals, indices);
    }
  }

  class RingGeometry extends BufferGeometry {
    constructor(innerRadius = 0.5, outerRadius = 1, thetaSegments = 32, phiSegments = 1, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'RingGeometry';
      this.parameters = { innerRadius, outerRadius, thetaSegments, phiSegments, thetaStart, thetaLength };
      const ts = whole(thetaSegments, 32, 3), ps = whole(phiSegments, 1, 1), positions = [], normals = [], indices = [];
      for (let j = 0; j <= ps; j++) {
        const r = innerRadius + (outerRadius - innerRadius) * j / ps;
        for (let i = 0; i <= ts; i++) { const a = thetaStart + i / ts * thetaLength; positions.push(r * Math.cos(a), r * Math.sin(a), 0); normals.push(0, 0, 1); }
      }
      for (let j = 0; j < ps; j++) {
        for (let i = 0; i < ts; i++) {
          const a = i + (ts + 1) * j, b = a + ts + 1, c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // Around the z axis: `radius` to the tube's middle, `tube` the tube's own radius.
  class TorusGeometry extends BufferGeometry {
    constructor(radius = 1, tube = 0.4, radialSegments = 12, tubularSegments = 48, arc = Math.PI * 2) {
      super(); this.type = 'TorusGeometry';
      this.parameters = { radius, tube, radialSegments, tubularSegments, arc };
      const rs = whole(radialSegments, 12, 2), ts = whole(tubularSegments, 48, 3), positions = [], normals = [], indices = [];
      for (let j = 0; j <= rs; j++) {
        for (let i = 0; i <= ts; i++) {
          const u = i / ts * arc, v = j / rs * Math.PI * 2;
          positions.push((radius + tube * Math.cos(v)) * Math.cos(u), (radius + tube * Math.cos(v)) * Math.sin(u), tube * Math.sin(v));
          normals.push(Math.cos(v) * Math.cos(u), Math.cos(v) * Math.sin(u), Math.sin(v));
        }
      }
      for (let j = 1; j <= rs; j++) {
        for (let i = 1; i <= ts; i++) {
          const a = (ts + 1) * j + i - 1, b = (ts + 1) * (j - 1) + i - 1, c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // The faces of the convex solid with these corners: each as its corners in order, counter-clockwise from outside.
  function hullFaces(corners) {
    const faces = [], seen = new Set(), n = corners.length;
    for (let a = 0; a < n; a++) for (let b = a + 1; b < n; b++) for (let c = b + 1; c < n; c++) {
      const normal = new Vector3().subVectors(corners[b], corners[a]).cross(new Vector3().subVectors(corners[c], corners[a]));
      if (normal.lengthSq() < 1e-12) continue;
      normal.normalize();
      const at = normal.dot(corners[a]);
      let above = 0, below = 0;
      const on = [];
      corners.forEach((p, i) => { const d = normal.dot(p) - at; if (Math.abs(d) < 1e-9) on.push(i); else if (d > 0) above++; else below++; });
      if (above && below) continue;
      const key = on.join(',');
      if (seen.has(key)) continue;
      seen.add(key);
      if (above) normal.negate();
      // Order the face's corners by angle around its middle.
      const mid = on.reduce((m, i) => m.add(corners[i]), new Vector3()).divideScalar(on.length);
      const u = new Vector3().subVectors(corners[on[0]], mid).normalize(), v = new Vector3().crossVectors(normal, u);
      const angle = i => { const d = new Vector3().subVectors(corners[i], mid); return Math.atan2(d.dot(v), d.dot(u)); };
      faces.push(on.slice().sort((i, j) => angle(i) - angle(j)));
    }
    return faces;
  }
  const PHI = (1 + Math.sqrt(5)) / 2;
  const SOLIDS = {
    Tetrahedron: [[1, 1, 1], [-1, -1, 1], [-1, 1, -1], [1, -1, -1]],
    Octahedron: [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]],
    Icosahedron: [[-1, PHI, 0], [1, PHI, 0], [-1, -PHI, 0], [1, -PHI, 0], [0, -1, PHI], [0, 1, PHI], [0, -1, -PHI], [0, 1, -PHI], [PHI, 0, -1], [PHI, 0, 1], [-PHI, 0, -1], [-PHI, 0, 1]],
    Dodecahedron: [[-1, -1, -1], [-1, -1, 1], [-1, 1, -1], [-1, 1, 1], [1, -1, -1], [1, -1, 1], [1, 1, -1], [1, 1, 1],
      [0, -1 / PHI, -PHI], [0, -1 / PHI, PHI], [0, 1 / PHI, -PHI], [0, 1 / PHI, PHI], [-1 / PHI, -PHI, 0], [-1 / PHI, PHI, 0], [1 / PHI, -PHI, 0], [1 / PHI, PHI, 0],
      [-PHI, 0, -1 / PHI], [PHI, 0, -1 / PHI], [-PHI, 0, 1 / PHI], [PHI, 0, 1 / PHI]],
  };
  // A regular solid on a sphere of `radius`; each `detail` splits every triangle's edges once more and rounds it out.
  class PolyhedronGeometry extends BufferGeometry {
    constructor(solid, radius = 1, detail = 0) {
      super(); this.type = solid + 'Geometry';
      this.parameters = { radius, detail };
      const corners = SOLIDS[solid].map(c => new Vector3(c[0], c[1], c[2]).normalize()), cols = whole(detail, 0, 0) + 1;
      const positions = [], normals = [];
      const push = (a, b, c) => { for (const p of [a, b, c]) positions.push(p.x * radius, p.y * radius, p.z * radius); return [a, b, c]; };
      for (const face of hullFaces(corners)) {
        // A face of more than three corners (the dodecahedron's pentagons) is a fan of triangles.
        for (let k = 1; k + 1 < face.length; k++) {
          const a = corners[face[0]], b = corners[face[k]], c = corners[face[k + 1]];
          // Rows of points from the edge a–b up to c, then the triangles between neighbouring rows.
          const rows = [];
          for (let i = 0; i <= cols; i++) {
            const aj = a.clone().lerp(c, i / cols), bj = b.clone().lerp(c, i / cols), count = cols - i, row = [];
            for (let j = 0; j <= count; j++) row.push((count === 0 ? aj.clone() : aj.clone().lerp(bj, j / count)).normalize());
            rows.push(row);
          }
          for (let i = 0; i < cols; i++) {
            for (let j = 0; j < 2 * (cols - i) - 1; j++) {
              const m = Math.floor(j / 2);
              const tri = j % 2 === 0 ? push(rows[i][m + 1], rows[i + 1][m], rows[i][m]) : push(rows[i][m + 1], rows[i + 1][m + 1], rows[i + 1][m]);
              if (cols === 1) {
                // No detail: flat faces.
                const n = new Vector3().subVectors(tri[1], tri[0]).cross(new Vector3().subVectors(tri[2], tri[0])).normalize();
                for (let q = 0; q < 3; q++) normals.push(n.x, n.y, n.z);
              } else for (const p of tri) normals.push(p.x, p.y, p.z);
            }
          }
        }
      }
      this._build(positions, normals, null);
    }
  }
  const solid = name => class extends PolyhedronGeometry { constructor(radius = 1, detail = 0) { super(name, radius, detail); } };
  const TetrahedronGeometry = solid('Tetrahedron'), OctahedronGeometry = solid('Octahedron'), IcosahedronGeometry = solid('Icosahedron'), DodecahedronGeometry = solid('Dodecahedron');

  // A tube of `radius` along a curve.
  class TubeGeometry extends BufferGeometry {
    constructor(path, tubularSegments = 64, radius = 1, radialSegments = 8, closed = false) {
      super(); this.type = 'TubeGeometry';
      if (!path || !path.isCurve) throw new Error('new THREE.TubeGeometry(path, …): path is a curve (CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3, CubicBezierCurve3)');
      this.parameters = { path, tubularSegments, radius, radialSegments, closed };
      const ts = whole(tubularSegments, 64, 1), rs = whole(radialSegments, 8, 2), frames = path.computeFrenetFrames(ts, closed);
      this.tangents = frames.tangents; this.normals = frames.normals; this.binormals = frames.binormals;
      const positions = [], normals = [], indices = [];
      for (let i = 0; i <= ts; i++) {
        const k = closed && i === ts ? 0 : i, p = path.getPointAt(k / ts, new Vector3()), N = frames.normals[k], B = frames.binormals[k];
        for (let j = 0; j <= rs; j++) {
          const v = j / rs * Math.PI * 2, sin = Math.sin(v), cos = -Math.cos(v);
          const n = new Vector3(cos * N.x + sin * B.x, cos * N.y + sin * B.y, cos * N.z + sin * B.z).normalize();
          normals.push(n.x, n.y, n.z); positions.push(p.x + radius * n.x, p.y + radius * n.y, p.z + radius * n.z);
        }
      }
      for (let j = 1; j <= ts; j++) {
        for (let i = 1; i <= rs; i++) {
          const a = (rs + 1) * (j - 1) + (i - 1), b = (rs + 1) * j + (i - 1), c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // A surface from a function: func(u, v, target) sets target (a Vector3) for u and v from 0 to 1.
  class ParametricGeometry extends BufferGeometry {
    constructor(func, slices = 8, stacks = 8) {
      super(); this.type = 'ParametricGeometry';
      if (typeof func !== 'function') throw new Error('new THREE.ParametricGeometry(func, slices, stacks): func is (u, v, target) => target.set(x, y, z), with u and v from 0 to 1');
      this.parameters = { func, slices, stacks };
      const sl = whole(slices, 8, 1), st = whole(stacks, 8, 1), positions = [], normals = [], indices = [];
      const at = (u, v) => { const t = new Vector3(), r = func(u, v, t); return r && r.isVector3 ? r.clone() : t; };
      const d = 0.00001;
      for (let i = 0; i <= st; i++) {
        const v = i / st;
        for (let j = 0; j <= sl; j++) {
          const u = j / sl, p = at(u, v);
          positions.push(p.x, p.y, p.z);
          // The normal: across the surface's two slopes, measured a small step either way.
          const pu = u - d >= 0 ? p.clone().sub(at(u - d, v)) : at(u + d, v).sub(p), pv = v - d >= 0 ? p.clone().sub(at(u, v - d)) : at(u, v + d).sub(p);
          const n = pu.cross(pv).normalize();
          normals.push(n.x, n.y, n.z);
        }
      }
      for (let i = 0; i < st; i++) {
        for (let j = 0; j < sl; j++) {
          const a = i * (sl + 1) + j, b = a + 1, c = (i + 1) * (sl + 1) + j + 1, e = (i + 1) * (sl + 1) + j;
          indices.push(a, b, e, b, c, e);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // The edges of a mesh where its surface turns by more than `thresholdAngle` degrees (and its open borders), for LineSegments.
  class EdgesGeometry extends BufferGeometry {
    constructor(geometry, thresholdAngle = 1) {
      super(); this.type = 'EdgesGeometry';
      if (!geometry || !geometry.isBufferGeometry) throw new Error('new THREE.EdgesGeometry(geometry, thresholdAngle): geometry is a mesh geometry');
      this.parameters = { geometry, thresholdAngle };
      const pos = geometry.attributes.position, ix = geometry.index ? geometry.index.array : null, count = ix ? ix.length : pos ? pos.count : 0;
      const limit = Math.cos(thresholdAngle * DEG), key = v => `${Math.round(v.x * 1e4)},${Math.round(v.y * 1e4)},${Math.round(v.z * 1e4)}`;
      const edges = new Map(), out = [];
      for (let t = 0; t + 2 < count; t += 3) {
        const v = [0, 1, 2].map(k => new Vector3().fromBufferAttribute(pos, ix ? ix[t + k] : t + k));
        const n = new Vector3().subVectors(v[1], v[0]).cross(new Vector3().subVectors(v[2], v[0]));
        if (n.lengthSq() === 0) continue;
        n.normalize();
        const keys = v.map(key);
        if (keys[0] === keys[1] || keys[1] === keys[2] || keys[2] === keys[0]) continue;
        for (let k = 0; k < 3; k++) {
          const a = keys[k], b = keys[(k + 1) % 3], back = edges.get(`${b}_${a}`);
          if (back) {
            // The same edge from the triangle on its other side.
            if (n.dot(back.n) <= limit) out.push(v[k].x, v[k].y, v[k].z, v[(k + 1) % 3].x, v[(k + 1) % 3].y, v[(k + 1) % 3].z);
            edges.delete(`${b}_${a}`);
          } else if (!edges.has(`${a}_${b}`)) edges.set(`${a}_${b}`, { n, p: v[k], q: v[(k + 1) % 3] });
        }
      }
      for (const e of edges.values()) out.push(e.p.x, e.p.y, e.p.z, e.q.x, e.q.y, e.q.z);
      this._build(out, null, null);
    }
  }

  // ================= objects that are drawn =================

  const geometryCheck = (g, what) => {
    if (g != null && !(g instanceof BufferGeometry)) throw new Error(`new THREE.${what}(geometry, material): geometry is a THREE geometry (BoxGeometry, SphereGeometry, BufferGeometry, …), not ${describe(g)}`);
  };
  class Mesh extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Mesh'; geometryCheck(geometry, 'Mesh'); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
  }
  Mesh.prototype.isMesh = true;
  class Line extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Line'; geometryCheck(geometry, this.constructor.name); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
    // Dashes are measured by the rasterizer; Three.js needs this call, so it is here to be called.
    computeLineDistances() { return this; }
  }
  Line.prototype.isLine = true;
  class LineSegments extends Line { constructor(geometry, material) { super(geometry, material); this.type = 'LineSegments'; } }
  LineSegments.prototype.isLineSegments = true;
  class LineLoop extends Line { constructor(geometry, material) { super(geometry, material); this.type = 'LineLoop'; } }
  LineLoop.prototype.isLineLoop = true;
  class Points extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Points'; geometryCheck(geometry, 'Points'); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
  }
  Points.prototype.isPoints = true;

  // ================= colour =================

  // three-spritetext's SpriteText: text that faces the camera, as an object of the scene. It moves and turns with its
  // parent, is hidden behind what is in front of it, and is sized in the scene's units (`textHeight`).
  class SpriteText extends Object3D {
    constructor(text = '', textHeight = 0.4, color = null) {
      super(); this.type = 'SpriteText';
      this.text = text; this.textHeight = textHeight; this.color = color; this.backgroundColor = false; this.fontWeight = 600;
      // Three.js's own way to keep a sprite on top: sprite.material.depthTest = false.
      this.material = { depthTest: true, opacity: 1, transparent: false };
      // f.faceText's: which face of its parent's box it sits on.
      this._face = null;
    }
  }
  SpriteText.prototype.isSpriteText = true;

  const srgbToLinear = v => (!(v > 0) ? 0 : v >= 1 ? 1 : v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4));
  const PALETTE = /^(blue|green|red|cyan|pink|violet|orange|yellow|ink|muted|faint|edge|line|bg|card|raised)(-(50|[1-9]00|950|soft))?(\/\d+(\.\d+)?)?$/;
  // CSS's names for colours agents write from habit, as sRGB: each lands on the palette's nearest (the palette's own eight hue names are read as the palette's).
  const CSS = { white: [1, 1, 1], black: [0, 0, 0], gray: [0.5, 0.5, 0.5], grey: [0.5, 0.5, 0.5], silver: [0.75, 0.75, 0.75], lightgray: [0.83, 0.83, 0.83], lightgrey: [0.83, 0.83, 0.83], darkgray: [0.66, 0.66, 0.66], darkgrey: [0.66, 0.66, 0.66], dimgray: [0.41, 0.41, 0.41],
    crimson: [0.86, 0.08, 0.24], tomato: [1, 0.39, 0.28], coral: [1, 0.5, 0.31], salmon: [0.98, 0.5, 0.45], maroon: [0.5, 0, 0], darkred: [0.55, 0, 0], orangered: [1, 0.27, 0], gold: [1, 0.84, 0], khaki: [0.94, 0.9, 0.55], brown: [0.65, 0.16, 0.16], tan: [0.82, 0.71, 0.55],
    lime: [0, 1, 0], olive: [0.5, 0.5, 0], darkgreen: [0, 0.39, 0], lightgreen: [0.56, 0.93, 0.56], seagreen: [0.18, 0.55, 0.34], teal: [0, 0.5, 0.5], aqua: [0, 1, 1], turquoise: [0.25, 0.88, 0.82], skyblue: [0.53, 0.81, 0.92], lightblue: [0.68, 0.85, 0.9],
    navy: [0, 0, 0.5], darkblue: [0, 0, 0.55], royalblue: [0.25, 0.41, 0.88], steelblue: [0.27, 0.51, 0.71], dodgerblue: [0.12, 0.56, 1], purple: [0.5, 0, 0.5], indigo: [0.29, 0, 0.51], magenta: [1, 0, 1], fuchsia: [1, 0, 1], hotpink: [1, 0.41, 0.71], orchid: [0.85, 0.44, 0.84] };
  const HUE_AT = { red: 0, orange: 27, yellow: 50, green: 135, cyan: 188, blue: 217, violet: 262, pink: 328 };
  function hueOf(r, g, b) {
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    if (d === 0) return 0;
    const h = max === r ? (g - b) / d : max === g ? 2 + (b - r) / d : 4 + (r - g) / d;
    return (h * 60 + 360) % 360;
  }
  // The palette's colour nearest a colour from outside it: a hue by its angle, a grey by its lightness.
  function nearestName(r, g, b) {
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    if (max - min < 0.12) return max >= 0.75 ? 'ink' : max >= 0.45 ? 'muted' : max >= 0.2 ? 'faint' : 'edge';
    const h = hueOf(r, g, b);
    let best = 'blue', far = 999;
    for (const name in HUE_AT) { const d = Math.min(Math.abs(h - HUE_AT[name]), 360 - Math.abs(h - HUE_AT[name])); if (d < far) { far = d; best = name; } }
    return best;
  }
  // A colour written the web's way (#hex, rgb(), hsl(), a CSS name), as sRGB 0–1; null if it isn't one.
  function parseCss(text) {
    const v = String(text).trim().toLowerCase();
    let m;
    if ((m = /^#([0-9a-f]{3,8})$/.exec(v))) {
      const h = m[1].length <= 4 ? m[1].slice(0, 3).split('').map(x => x + x).join('') : m[1].slice(0, 6);
      if (h.length !== 6) return null;
      return [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
    }
    if ((m = /^rgba?\(([^)]+)\)$/.exec(v))) {
      const c = m[1].split(/[\s,/]+/).filter(Boolean).slice(0, 3).map(x => (x.endsWith('%') ? parseFloat(x) / 100 : parseFloat(x) / 255));
      return c.length === 3 && c.every(isFinite) ? c : null;
    }
    if ((m = /^hsla?\(\s*([-\d.]+)(?:deg)?[\s,]+([\d.]+)%[\s,]+([\d.]+)%/.exec(v))) return hslToRgb(parseFloat(m[1]) / 360, parseFloat(m[2]) / 100, parseFloat(m[3]) / 100);
    return CSS[v] || null;
  }
  function hslToRgb(h, s, l) {
    h = ((h % 1) + 1) % 1; s = clamp(s, 0, 1); l = clamp(l, 0, 1);
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s, p = 2 * l - q;
    const f = t => { t = ((t % 1) + 1) % 1; return t < 1 / 6 ? p + (q - p) * 6 * t : t < 1 / 2 ? q : t < 2 / 3 ? p + (q - p) * (2 / 3 - t) * 6 : p; };
    return [f(h + 1 / 3), f(h), f(h - 1 / 3)];
  }
  const toHex = (rgb, a) => '#' + [rgb[0], rgb[1], rgb[2]].concat(a == null || a >= 1 ? [] : [a]).map(v => Math.round(clamp(v, 0, 1) * 255).toString(16).padStart(2, '0')).join('');

  // Plotly's colour scales, for when the engine has no f.scale: samples of each, evenly spaced.
  const SCALES = {
    Viridis: ['#440154', '#482878', '#3e4989', '#31688e', '#26828e', '#1f9e89', '#35b779', '#6ece58', '#b5de2b', '#fde725'],
    Plasma: ['#0d0887', '#46039f', '#7201a8', '#9c179e', '#bd3786', '#d8576b', '#ed7953', '#fb9f3a', '#fdca26', '#f0f921'],
    Inferno: ['#000004', '#1b0c41', '#4a0c6b', '#781c6d', '#a52c60', '#cf4446', '#ed6925', '#fb9b06', '#f7d13d', '#fcffa4'],
    Magma: ['#000004', '#180f3d', '#440f76', '#721f81', '#9e2f7f', '#cd4071', '#f1605d', '#fd9668', '#feca8d', '#fcfdbf'],
    Cividis: ['#00224e', '#123570', '#3b496c', '#575d6d', '#707173', '#8a8678', '#a59c74', '#c3b369', '#e1cc55', '#fee838'],
    Turbo: ['#30123b', '#4145ab', '#4675ed', '#39a2fc', '#1bcfd4', '#24eca6', '#61fc6c', '#a4fc3b', '#d1e834', '#f3c63a', '#fe9b2d', '#f36315', '#d93806', '#b11901', '#7a0402'],
    Spectral: ['#9e0142', '#d53e4f', '#f46d43', '#fdae61', '#fee08b', '#ffffbf', '#e6f598', '#abdda4', '#66c2a5', '#3288bd', '#5e4fa2'],
    // These run between the page's own colours, so they read in any theme.
    Blues: ['bg', 'blue'], Greens: ['bg', 'green'], Reds: ['bg', 'red'], Greys: ['bg', 'ink'], RdBu: ['blue', 'bg', 'red'], PiYG: ['pink', 'bg', 'green'],
  };

  // ================= one figure's 3D =================

  const figures = new WeakMap();
  // Everything of a figure that needs its engine (`kit`): colours, materials, lights, helpers, and the f.* functions.
  function figure3d(f, kit) {
    let state = figures.get(kit);
    if (!state) { state = makeFigure3d(f, kit); figures.set(kit, state); }
    return state;
  }

  function makeFigure3d(f, kit) {
    const scaled = new Set();   // '#rrggbb' strings a scale gave: exact colours, not ones from outside the palette
    // A palette colour (or one a scale computed) as [r, g, b, a]; null if the engine doesn't know it.
    function paletteRgb(name) {
      let c = null;
      try { c = kit.rgb(name); } catch (e) { c = null; }
      if (!c || !(c.length >= 3)) return null;
      return [+c[0], +c[1], +c[2], c[3] == null ? 1 : +c[3]];
    }
    const fallback = () => paletteRgb('ink') || [0.9, 0.9, 0.9, 1];
    // What a colour as written means: { name } a palette colour (looked up again each frame, so a theme change shows),
    // { literal } one from outside the palette (drawn as its nearest palette colour), or { exact } numbers to use as they are.
    function readColour(v) {
      if (typeof v === 'number') { const h = Math.floor(v); const literal = [(h >> 16 & 255) / 255, (h >> 8 & 255) / 255, (h & 255) / 255]; return { name: nearestName(...literal), literal }; }
      if (typeof v !== 'string') return null;
      const s = v.trim();
      if (PALETTE.test(s)) return { name: s };
      if (scaled.has(s)) { const c = paletteRgb(s) || parseCss(s); return c ? { exact: [c[0], c[1], c[2]] } : null; }
      const literal = parseCss(s);
      return literal ? { name: nearestName(...literal), literal } : null;
    }

    // Three.js's Color. Its r, g, b are sRGB, 0–1: what the palette's colour is in the page's theme.
    class Color {
      constructor(r, g, b) {
        this.r = 1; this.g = 1; this.b = 1;
        this._name = null; this._literal = null; this._snap = false; this._alpha = 1;
        if (r !== undefined) this.set(r, g, b); else this._fromRead({ name: 'ink', literal: [1, 1, 1] }, 'ink');
      }
      _fromRead(read, written) {
        if (!read) {
          kit.problem(`"${written}" isn't a colour of the palette (blue, green, red, cyan, pink, violet, orange, yellow, their shades as blue-300, and ink, muted, faint, edge, line, bg, card, raised)`);
          read = { name: 'ink' };
        }
        this._name = read.name || null; this._literal = read.literal || null; this._snap = false;
        const c = read.exact || paletteRgb(read.name) || read.literal || fallback();
        this.r = c[0]; this.g = c[1]; this.b = c[2]; this._alpha = c[3] == null ? 1 : c[3];
        return this;
      }
      set(r, g, b) {
        if (g !== undefined && b !== undefined) return this.setRGB(r, g, b);
        if (r && r.isColor) return this.copy(r);
        if (typeof r === 'number' || typeof r === 'string') return this._fromRead(readColour(r), r);
        throw new Error(`A colour is a palette name ('blue', 'blue-300', 'muted'), a scale's colour or a THREE.Color, not ${describe(r)}`);
      }
      setHex(hex) { return this._fromRead(readColour(Math.floor(hex)), hex); }
      setStyle(style) { return this._fromRead(readColour(String(style)), style); }
      setColorName(name) { return this.setStyle(name); }
      // Numbers set directly are kept (so vertex colours built from them are those numbers); as a material's colour they land on the nearest hue.
      setRGB(r, g, b) { this.r = r; this.g = g; this.b = b; this._name = null; this._literal = [r, g, b]; this._snap = true; this._alpha = 1; return this; }
      setHSL(h, s, l) { const c = hslToRgb(h, s, l); return this.setRGB(c[0], c[1], c[2]); }
      setScalar(v) { return this.setRGB(v, v, v); }
      _numbers(r, g, b, snap) { this.r = r; this.g = g; this.b = b; this._name = null; this._literal = null; this._snap = snap; return this; }
      clone() { return new Color().copy(this); }
      copy(c) { this.r = c.r; this.g = c.g; this.b = c.b; this._name = c._name; this._literal = c._literal; this._snap = c._snap; this._alpha = c._alpha; return this; }
      lerp(c, t) { return this._numbers(this.r + (c.r - this.r) * t, this.g + (c.g - this.g) * t, this.b + (c.b - this.b) * t, this._snap || c._snap); }
      lerpColors(a, b, t) { return this._numbers(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a._snap || b._snap); }
      multiplyScalar(s) { return this._numbers(this.r * s, this.g * s, this.b * s, this._snap); }
      multiply(c) { return this._numbers(this.r * c.r, this.g * c.g, this.b * c.b, this._snap || c._snap); }
      add(c) { return this._numbers(this.r + c.r, this.g + c.g, this.b + c.b, this._snap || c._snap); }
      getHSL(target = {}) {
        const max = Math.max(this.r, this.g, this.b), min = Math.min(this.r, this.g, this.b), l = (max + min) / 2, d = max - min;
        target.h = hueOf(this.r, this.g, this.b) / 360; target.s = d === 0 ? 0 : d / (l <= 0.5 ? max + min : 2 - max - min); target.l = l;
        return target;
      }
      offsetHSL(h, s, l) { const c = this.getHSL(), n = hslToRgb(c.h + h, c.s + s, c.l + l); return this._numbers(n[0], n[1], n[2], this._snap); }
      getHex() { return (Math.round(clamp(this.r, 0, 1) * 255) << 16) | (Math.round(clamp(this.g, 0, 1) * 255) << 8) | Math.round(clamp(this.b, 0, 1) * 255); }
      getHexString() { return this.getHex().toString(16).padStart(6, '0'); }
      getStyle() { return `rgb(${Math.round(this.r * 255)},${Math.round(this.g * 255)},${Math.round(this.b * 255)})`; }
      equals(c) { return c.r === this.r && c.g === this.g && c.b === this.b; }
      fromArray(a, o = 0) { return this.setRGB(a[o], a[o + 1], a[o + 2]); }
      toArray(a = [], o = 0) { a[o] = this.r; a[o + 1] = this.g; a[o + 2] = this.b; return a; }
      *[Symbol.iterator]() { yield this.r; yield this.g; yield this.b; }
      // As a surface's, line's or point's colour: [r, g, b, a] in the page's theme now.
      _surface() {
        if (this._name) return paletteRgb(this._name) || [this.r, this.g, this.b, this._alpha];
        if (this._snap) return paletteRgb(nearestName(this.r, this.g, this.b)) || [this.r, this.g, this.b, 1];
        return [this.r, this.g, this.b, this._alpha];
      }
      // As a light's colour: what was written (a white light is white in any theme).
      _light() { return this._literal || this._surface(); }
      // Written as white (or not written): under vertex colours, the base they multiply is white itself.
      _white() { return !!this._literal && Math.min(this._literal[0], this._literal[1], this._literal[2]) >= 0.9; }
    }
    Color.prototype.isColor = true;
    const asColor = v => (v && v.isColor ? v : new Color(v));

    // ---------- materials ----------
    // Options of Three.js's materials that change nothing here and are taken without a word (all lit materials are lit the same way).
    const QUIET = new Set(['metalness', 'roughness', 'shininess', 'specular', 'emissive', 'emissiveIntensity', 'fog', 'toneMapped', 'name', 'userData', 'dithering', 'envMapIntensity', 'reflectivity', 'refractionRatio',
      'clearcoat', 'clearcoatRoughness', 'ior', 'sheen', 'sheenRoughness', 'transmission', 'thickness', 'precision', 'polygonOffset', 'polygonOffsetFactor', 'polygonOffsetUnits', 'alphaTest', 'alphaToCoverage', 'premultipliedAlpha',
      'forceSinglePass', 'colorWrite', 'wireframeLinecap', 'wireframeLinejoin', 'linecap', 'linejoin', 'combine', 'shadowSide', 'needsUpdate']);
    const WHY = { map: 'textures aren\'t drawn', envMap: 'textures aren\'t drawn', normalMap: 'textures aren\'t drawn', bumpMap: 'textures aren\'t drawn', alphaMap: 'textures aren\'t drawn', aoMap: 'textures aren\'t drawn', lightMap: 'textures aren\'t drawn', emissiveMap: 'textures aren\'t drawn',
      roughnessMap: 'textures aren\'t drawn', metalnessMap: 'textures aren\'t drawn', displacementMap: 'textures aren\'t drawn', matcap: 'textures aren\'t drawn', gradientMap: 'textures aren\'t drawn',
      vertexShader: 'there are no custom shaders', fragmentShader: 'there are no custom shaders', uniforms: 'there are no custom shaders', onBeforeCompile: 'there are no custom shaders',
      blending: 'everything blends as THREE.NormalBlending', clippingPlanes: 'there are no clipping planes' };
    class Material {
      constructor(type, own, params) {
        this.type = type; this.name = '';
        this._color = new Color(); this._ignored = [];
        this.opacity = 1; this.transparent = false; this.visible = true; this.side = FrontSide;
        this.depthTest = true; this.depthWrite = true; this.vertexColors = false;
        Object.assign(this, own);
        if (params !== undefined) {
          if (params === null || typeof params !== 'object' || params.isColor) throw new Error(`new THREE.${type}({ color: 'blue', … }): the options are an object, not ${describe(params)}`);
          this.setValues(params);
        }
      }
      get color() { return this._color; }
      set color(v) { this._color.set(v); }
      get emissive() { return this._emissive || (this._emissive = new Color('bg')); }
      set emissive(v) {}
      setValues(params) {
        for (const [key, value] of Object.entries(params || {})) {
          if (value === undefined) continue;
          if (key === 'color') this.color = value;
          else if (key === 'blending') { if (value !== 1) this._ignored.push(key); }
          else if (key in this && key[0] !== '_') this[key] = value;
          else if (!QUIET.has(key)) this._ignored.push(key);
        }
        return this;
      }
      clone() { const m = new this.constructor(); for (const k of Object.keys(this)) if (k[0] !== '_') m[k] = this[k]; m._color.copy(this._color); m._ignored = this._ignored.slice(); return m; }
      copy(source) { for (const k of Object.keys(source)) if (k[0] !== '_') this[k] = source[k]; this._color.copy(source._color); return this; }
      set needsUpdate(v) {}
      dispose() {}
    }
    Material.prototype.isMaterial = true;
    const MESH = { wireframe: false, wireframeLinewidth: 1, flatShading: false };
    const material = (type, own, flag) => {
      const C = class extends Material { constructor(params) { super(type, own, params); } };
      Object.defineProperty(C, 'name', { value: type });
      C.prototype[flag] = true;
      return C;
    };
    const MeshStandardMaterial = material('MeshStandardMaterial', MESH, 'isMeshStandardMaterial');
    const MeshPhongMaterial = material('MeshPhongMaterial', MESH, 'isMeshPhongMaterial');
    const MeshLambertMaterial = material('MeshLambertMaterial', MESH, 'isMeshLambertMaterial');
    const MeshBasicMaterial = material('MeshBasicMaterial', MESH, 'isMeshBasicMaterial');
    const MeshNormalMaterial = material('MeshNormalMaterial', MESH, 'isMeshNormalMaterial');
    const LineBasicMaterial = material('LineBasicMaterial', { linewidth: 1 }, 'isLineBasicMaterial');
    const LineDashedMaterial = material('LineDashedMaterial', { linewidth: 1, dashSize: 3, gapSize: 1, scale: 1 }, 'isLineDashedMaterial');
    const PointsMaterial = material('PointsMaterial', { size: 1, sizeAttenuation: true }, 'isPointsMaterial');

    // ---------- lights ----------
    class Light extends Object3D {
      constructor(color = 0xffffff, intensity = 1) { super(); this.type = 'Light'; this._color = asColor(color); this.intensity = intensity; }
      get color() { return this._color; } set color(v) { this._color.set(v); }
      copy(source, recursive) { super.copy(source, recursive); if (source._color) this._color.copy(source._color); if (source._ground && this._ground) this._ground.copy(source._ground); if (source.intensity !== undefined) this.intensity = source.intensity; return this; }
      // Shadows aren't drawn; code that tunes them still runs.
      get shadow() { return this._shadowParts || (this._shadowParts = { mapSize: new Vector2(512, 512), camera: new OrthographicCamera(), bias: 0, normalBias: 0, radius: 1 }); }
    }
    Light.prototype.isLight = true;
    class AmbientLight extends Light { constructor(color, intensity) { super(color, intensity); this.type = 'AmbientLight'; } }
    AmbientLight.prototype.isAmbientLight = true;
    // Shines from its position towards its target (the origin, unless moved), on everything alike.
    class DirectionalLight extends Light {
      constructor(color, intensity) { super(color, intensity); this.type = 'DirectionalLight'; this.position.set(0, 1, 0); this.target = new Object3D(); }
    }
    DirectionalLight.prototype.isDirectionalLight = true;
    class HemisphereLight extends Light {
      constructor(skyColor, groundColor = 0xffffff, intensity) { super(skyColor, intensity); this.type = 'HemisphereLight'; this._ground = asColor(groundColor); this.position.set(0, 1, 0); }
      get groundColor() { return this._ground; } set groundColor(v) { this._ground.set(v); }
    }
    HemisphereLight.prototype.isHemisphereLight = true;
    // Lights with a place aren't in the format; these are drawn as a DirectionalLight from where they sit, and f.render says so.
    class PointLight extends Light { constructor(color, intensity, distance = 0, decay = 2) { super(color, intensity); this.type = 'PointLight'; this.distance = distance; this.decay = decay; } }
    PointLight.prototype.isPositionalLight = true;
    class SpotLight extends Light {
      constructor(color, intensity, distance = 0, angle = Math.PI / 3, penumbra = 0, decay = 2) { super(color, intensity); this.type = 'SpotLight'; this.position.set(0, 1, 0); this.target = new Object3D(); this.distance = distance; this.angle = angle; this.penumbra = penumbra; this.decay = decay; }
    }
    SpotLight.prototype.isPositionalLight = true;

    // ---------- helpers ----------
    // Vertex colours from palette colours, kept in step with the theme (f.render repaints before each frame).
    function paint(object, colours) {
      const flat = [];
      for (const c of colours) { const rgb = c._surface(); flat.push(rgb[0], rgb[1], rgb[2]); }
      const old = object.geometry.attributes.color;
      if (old && old.array.length === flat.length && flat.every((v, i) => Math.abs(old.array[i] - v) < 1e-6)) return;
      object.geometry.setAttribute('color', new BufferAttribute(new Float32Array(flat), 3));
    }
    // The x, y and z axes from the origin: red, green and blue.
    class AxesHelper extends LineSegments {
      constructor(size = 1) {
        super(new BufferGeometry()._build([0, 0, 0, size, 0, 0, 0, 0, 0, 0, size, 0, 0, 0, 0, 0, 0, size], null, null), new LineBasicMaterial({ vertexColors: true, linewidth: 2 }));
        this.type = 'AxesHelper';
        this._colours = [new Color('red'), new Color('green'), new Color('blue')];
        this._paint();
      }
      setColors(x, y, z) { this._colours = [asColor(x), asColor(y), asColor(z)]; this._paint(); return this; }
      _paint() { const c = this._colours; paint(this, [c[0], c[0], c[1], c[1], c[2], c[2]]); }
      dispose() {}
    }
    // A grid in the plane y = 0: `size` across, in `divisions` cells; the centre lines in the first colour.
    class GridHelper extends LineSegments {
      constructor(size = 10, divisions = 10, color1 = 'faint', color2 = 'line') {
        const n = whole(divisions, 10, 1), half = size / 2, positions = [];
        for (let i = 0; i <= n; i++) { const k = -half + size * i / n; positions.push(-half, 0, k, half, 0, k, k, 0, -half, k, 0, half); }
        super(new BufferGeometry()._build(positions, null, null), new LineBasicMaterial({ vertexColors: true }));
        this.type = 'GridHelper';
        this._divisions = n; this._colours = [asColor(color1), asColor(color2)];
        this._paint();
      }
      _paint() {
        const out = [], n = this._divisions;
        for (let i = 0; i <= n; i++) { const c = this._colours[i === n / 2 ? 0 : 1]; out.push(c, c, c, c); }
        paint(this, out);
      }
      dispose() {}
    }
    // An arrow from `origin` along `dir` (a unit vector).
    class ArrowHelper extends Object3D {
      constructor(dir = new Vector3(0, 0, 1), origin = new Vector3(), length = 1, color = 'yellow', headLength = length * 0.2, headWidth = headLength * 0.2) {
        super(); this.type = 'ArrowHelper';
        this.position.copy(vec3(origin, 'origin'));
        this.line = new Line(new BufferGeometry()._build([0, 0, 0, 0, 1, 0], null, null), new LineBasicMaterial({ color, linewidth: 1.5 }));
        const cone = new CylinderGeometry(0, 0.5, 1, 12, 1);
        cone.translate(0, -0.5, 0);
        this.cone = new Mesh(cone, new MeshBasicMaterial({ color }));
        this.add(this.line, this.cone);
        this.setDirection(vec3(dir, 'dir'));
        this.setLength(length, headLength, headWidth);
      }
      setDirection(dir) {
        if (dir.y > 0.99999) this.quaternion.set(0, 0, 0, 1);
        else if (dir.y < -0.99999) this.quaternion.set(1, 0, 0, 0);
        else this.quaternion.setFromAxisAngle(new Vector3(dir.z, 0, -dir.x).normalize(), Math.acos(dir.y));
        return this;
      }
      setLength(length, headLength = length * 0.2, headWidth = headLength * 0.2) {
        this.line.scale.set(1, Math.max(0.0001, length - headLength), 1);
        this.cone.scale.set(headWidth, headLength, headWidth);
        this.cone.position.y = length;
        return this;
      }
      setColor(color) { this.line.material.color = color; this.cone.material.color = color; return this; }
      dispose() {}
    }
    // The twelve edges of a THREE.Box3.
    class Box3Helper extends LineSegments {
      constructor(box, color = 'yellow') {
        if (!box || !box.isBox3) throw new Error('new THREE.Box3Helper(box, color): box is a THREE.Box3 (new THREE.Box3().setFromObject(mesh))');
        const g = new BufferGeometry()._build([1, 1, 1, -1, 1, 1, -1, -1, 1, 1, -1, 1, 1, 1, -1, -1, 1, -1, -1, -1, -1, 1, -1, -1], null, [0, 1, 1, 2, 2, 3, 3, 0, 4, 5, 5, 6, 6, 7, 7, 4, 0, 4, 1, 5, 2, 6, 3, 7]);
        super(g, new LineBasicMaterial({ color }));
        this.type = 'Box3Helper'; this.box = box;
      }
      updateMatrixWorld() {
        if (!this.box.isEmpty()) { this.box.getCenter(this.position); this.box.getSize(this.scale).multiplyScalar(0.5); }
        super.updateMatrixWorld();
      }
      dispose() {}
    }

    // ---------- the THREE an author gets ----------
    const api = {
      Object3D, Scene, Group, Mesh, Line, LineSegments, LineLoop, Points, SpriteText,
      PerspectiveCamera, OrthographicCamera,
      BufferGeometry, BufferAttribute, Float32BufferAttribute, Uint16BufferAttribute, Uint32BufferAttribute,
      BoxGeometry, SphereGeometry, CylinderGeometry, ConeGeometry, PlaneGeometry, CircleGeometry, RingGeometry, TorusGeometry,
      TetrahedronGeometry, OctahedronGeometry, IcosahedronGeometry, DodecahedronGeometry, TubeGeometry, ParametricGeometry, EdgesGeometry,
      MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial, MeshBasicMaterial, MeshNormalMaterial, LineBasicMaterial, LineDashedMaterial, PointsMaterial,
      AmbientLight, DirectionalLight, HemisphereLight, PointLight, SpotLight,
      ArrowHelper, AxesHelper, GridHelper, Box3Helper,
      Vector3, Vector2, Matrix4, Quaternion, Euler, Color, Box3, Sphere, Plane, MathUtils,
      Curve, CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3, CubicBezierCurve3,
      FrontSide, BackSide, DoubleSide, NormalBlending: 1, AdditiveBlending: 2,
    };
    // What agents reach for that isn't here, and what to write instead.
    const INSTEAD = [
      [/^(Sprite|SpriteMaterial|CanvasTexture|CSS2DObject|CSS2DRenderer|CSS3DObject|CSS3DRenderer|CSS3DSprite|TextGeometry|FontLoader|Font|TextSprite|Text)$/, 'text in a scene is written without a canvas, a font file or the DOM: new THREE.SpriteText(text, textHeight, color) is three-spritetext\'s sprite (add it to an object and it moves with it, hidden behind what is in front), f.faceText(mesh, text) puts a value on a mesh\'s face, and f.label3d(point, text) is a 2D label at a point'],
      [/Texture|Loader/, 'the format\'s 3D has no textures or loaders: colour with a material\'s color or vertex colours, and write on a mesh with f.faceText(mesh, text)'],
      [/^(WebGLRenderer|WebGL\w*|Renderer)$/, 'there is no renderer to make: f.render(scene, camera) draws the scene into the figure'],
      [/^(OrbitControls|TrackballControls|ArcballControls|FlyControls)$/, 'f.orbit(camera, { target }) is OrbitControls: drag turns, a pinch or ⌘-wheel zooms (zoom: \'wheel\' for the plain wheel)'],
      [/^(Clock|AnimationMixer|AnimationClip)$/, 'time comes from the figure: f.play, f.every or a tween (f.to), with the scene drawn in the figure\'s draw function'],
      [/^Raycaster$/, 'f.unproject(x, y, camera, plane) gives the 3D point under a 2D one, and f.project(point, camera) the 2D place of a 3D point'],
      [/^(ShaderMaterial|RawShaderMaterial)$/, 'there are no custom shaders: the materials are MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial (lit), MeshBasicMaterial (unlit) and MeshNormalMaterial'],
      [/^Mesh\w+Material$/, 'the mesh materials are MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial (all lit the same way), MeshBasicMaterial (unlit) and MeshNormalMaterial'],
      [/Light(Helper)?$/, 'the lights are AmbientLight, DirectionalLight and HemisphereLight (PointLight and SpotLight are drawn as directional ones)'],
      [/Shadow|^(Fog|FogExp2)$/, 'shadows cast by objects and fog aren\'t drawn'],
      [/^(ExtrudeGeometry|ShapeGeometry|LatheGeometry|CapsuleGeometry|TorusKnotGeometry|WireframeGeometry|Shape|Path)$/, 'build it from the geometries there are, from ParametricGeometry((u, v, target) => …), or from a BufferGeometry with your own positions'],
      [/^(InstancedMesh|SkinnedMesh|Bone|Skeleton|LOD)$/, 'there are no instanced or skinned meshes: add one Mesh per copy (they can share a geometry and a material)'],
      [/^(EffectComposer|\w+Pass)$/, 'there is no post-processing'],
      [/^(Spherical|Cylindrical)$/, 'new THREE.Vector3().setFromSphericalCoords(radius, phi, theta) and setFromCylindricalCoords place a point by angles'],
      [/^Matrix3$/, 'THREE.Matrix4 is the matrix here'],
      [/^Vector4$/, 'the vectors are Vector3 and Vector2'],
      [/ColorSpace$|Encoding$|ToneMapping$/, 'colours are the page\'s palette and are drawn as written: there is nothing to set'],
    ];
    const NAMES = Object.keys(api).filter(k => /^[A-Z]/.test(k) && typeof api[k] !== 'number').join(', ');
    const THREE = new Proxy(api, {
      get(target, key) {
        if (typeof key !== 'string' || key in target) return target[key];
        // Not errors: how JavaScript itself looks at an object.
        if (key === 'then' || key === 'toJSON' || key === 'constructor' || key === 'prototype' || key === 'default') return undefined;
        const hint = INSTEAD.find(([pattern]) => pattern.test(key));
        throw new Error(`THREE.${key} isn't in the format's 3D${hint ? ': ' + hint[1] : ''}. THREE has: ${NAMES} (visual_format topic "3d")`);
      },
    });

    // ---------- geometry buffers ----------
    const bufferIds = new Map();   // a buffer's content → its id, so geometry made again each draw keeps its id
    const live = new Map();        // a buffer's id → the render that last used it
    const contentOf = new Map();   // a buffer's id → its content's key
    const views = new Map();       // what each view last drew (its shape): those buffers are on the screen
    let renders = 0;
    // Buffers nothing draws any more are given back to the engine (where it takes them back), so a geometry
    // that changes every frame doesn't pile up. Not at once: a host may still be drawing the frame before.
    function sweep(view, shape) {
      views.delete(view);
      views.set(view, shape);
      if (views.size > 64) views.delete(views.keys().next().value);
      renders++;
      if (typeof kit.release !== 'function' || renders % 4) return;
      const shown = new Set();
      for (const s of views.values()) for (const o of s.objects) shown.add(o.geometry);
      const grace = 8 + 4 * views.size;
      for (const [id, at] of live) {
        if (shown.has(id)) live.set(id, renders);
        else if (renders - at > grace) { live.delete(id); bufferIds.delete(contentOf.get(id)); contentOf.delete(id); kit.release(id); }
      }
    }
    const words = new Float32Array(1), bits = new Uint32Array(words.buffer);
    function contentKey(data) {
      let h1 = 0x811c9dc5, h2 = 0x9e3779b9, lengths = '';
      for (const name of ['positions', 'indices', 'normals', 'colors']) {
        const a = data[name];
        lengths += (a ? a.length : -1) + ',';
        if (!a) continue;
        for (let i = 0; i < a.length; i++) {
          words[0] = a[i];
          const k = bits[0];
          h1 = Math.imul(h1 ^ k, 16777619);
          h2 = Math.imul(h2 + k, 0x85ebca6b); h2 ^= h2 >>> 13;
        }
      }
      return lengths + (h1 >>> 0) + ',' + (h2 >>> 0);
    }
    const triples = (attribute, count) => {
      const out = new Array(count * 3), a = attribute.array, size = attribute.itemSize;
      for (let i = 0; i < count; i++) for (let k = 0; k < 3; k++) out[i * 3 + k] = k < size ? +a[i * size + k] : 0;
      return out;
    };
    // The id of a geometry's buffer: a new one only when its data changed (setAttribute, setIndex, needsUpdate).
    function bufferOf(geometry, loop) {
      const at = geometry.attributes, pos = at.position;
      const stamp = `${geometry.version}:${pos.version}:${at.normal ? at.normal.version : '-'}:${at.color ? at.color.version : '-'}:${geometry.index ? geometry.index.version : '-'}`;
      const slot = loop ? '_loopBuffer' : '_buffer', kept = geometry[slot];
      if (kept && kept.stamp === stamp && kept.kit === kit && live.has(kept.id)) { live.set(kept.id, renders); return kept.id; }
      const count = pos.count;
      const data = {
        positions: triples(pos, count),
        indices: geometry.index ? Array.from(geometry.index.array, Number) : null,
        normals: at.normal && at.normal.count === count ? triples(at.normal, count) : null,
        colors: at.color && at.color.count === count ? triples(at.color, count) : null,
      };
      if (loop) {
        // A LineLoop is its line and one more segment, back to the start.
        if (!data.indices) { data.indices = []; for (let i = 0; i < count; i++) data.indices.push(i); }
        if (data.indices.length) data.indices.push(data.indices[0]);
      }
      const key = contentKey(data);
      let id = bufferIds.get(key);
      if (id === undefined) {
        id = kit.buffer(data);
        bufferIds.set(key, id);
        contentOf.set(id, key);
        if (bufferIds.size > 512) bufferIds.delete(bufferIds.keys().next().value);
      }
      live.set(id, renders);
      Object.defineProperty(geometry, slot, { value: { stamp, id, kit }, writable: true, configurable: true, enumerable: false });
      return id;
    }

    // ---------- a scene as the frame's shape ----------
    const defaults = { mesh: null, line: null, points: null };
    const SIDES = ['front', 'back', 'double'];
    const lin = c => [srgbToLinear(c[0]), srgbToLinear(c[1]), srgbToLinear(c[2])];
    const elements = m => Array.from(m.elements);
    // The default light when a scene has none: a little from everywhere, and one from the viewer's upper left,
    // turning with the camera so a box always shows three different faces.
    const DEFAULT_AMBIENT = 0.3, DEFAULT_KEY = 0.85, DEFAULT_FROM = [-0.45, 0.75, 0.5];
    // Light past this is scaled back, whatever a scene's intensities (Three.js's own have meant different things over its versions).
    const MAX_LIGHT = 1.25;

    function flatten(scene, camera, rect, options, report) {
      report = report || (() => {});
      if (camera._auto) {
        // A camera f.three made keeps the shape of what it draws into.
        const aspect = rect.w / rect.h || 1;
        if (camera.isPerspectiveCamera) { if (camera.aspect !== aspect) { camera.aspect = aspect; camera.updateProjectionMatrix(); } }
        else if (camera._height) { camera.top = camera._height / 2; camera.bottom = -camera.top; camera.right = camera.top * aspect; camera.left = -camera.right; camera.updateProjectionMatrix(); }
      }
      scene.updateMatrixWorld();
      camera.updateWorldMatrix(true, false);
      const ambient = [0, 0, 0], sky = [0, 0, 0], ground = [0, 0, 0], lights = [], objects = [];
      let hemisphere = false, anyLight = false, shadows = false;
      const here = new Vector3(), there = new Vector3();
      scene.traverseVisible(o => {
        if (o._shadow) shadows = true;
        if (o._paint) o._paint();
        if (o.isLight) {
          anyLight = true;
          const k = isNum(o.intensity) ? Math.max(0, o.intensity) : 1, c = lin(o.color._light());
          if (o.isAmbientLight) for (let i = 0; i < 3; i++) ambient[i] += c[i] * k;
          else if (o.isHemisphereLight) {
            hemisphere = true;
            const g = lin(o.groundColor._light());
            for (let i = 0; i < 3; i++) { sky[i] += c[i] * k; ground[i] += g[i] * k; }
          } else {
            if (o.isPositionalLight) report(`${o.type} is drawn as a DirectionalLight shining from its position: the lights are AmbientLight, DirectionalLight and HemisphereLight`);
            here.setFromMatrixPosition(o.matrixWorld);
            if (o.target) { if (!o.target.parent) o.target.updateMatrixWorld(); there.setFromMatrixPosition(o.target.matrixWorld); } else there.set(0, 0, 0);
            const d = here.clone().sub(there);
            if (d.lengthSq() === 0) d.set(0, 1, 0);
            d.normalize();
            lights.push({ direction: [d.x, d.y, d.z], color: [c[0] * k, c[1] * k, c[2] * k] });
          }
          return;
        }
        const kind = o.isMesh ? 'mesh' : o.isPoints ? 'points' : o.isLineSegments ? 'segments' : o.isLine ? 'lines' : null;
        if (!kind) return;
        const g = o.geometry;
        if (!g || !g.isBufferGeometry || !g.attributes.position || g.attributes.position.count === 0) return;
        let m = o.material;
        if (Array.isArray(m)) { report(`${o.type}: one material per object is drawn (the first of the ${m.length} given)`); m = m[0]; }
        if (m == null) {
          const slot = o.isMesh ? 'mesh' : o.isPoints ? 'points' : 'line';
          m = defaults[slot] || (defaults[slot] = o.isMesh ? new MeshBasicMaterial() : o.isPoints ? new PointsMaterial() : new LineBasicMaterial());
        }
        if (!m.isMaterial) throw new Error(`${o.type}.material is a THREE material (MeshStandardMaterial, MeshBasicMaterial, LineBasicMaterial, PointsMaterial, …), not ${describe(m)}`);
        if (m.visible === false) return;
        for (const key of m._ignored) report(`${m.type}.${key} is ignored: ${WHY[key] || 'the format\'s materials have color, opacity, transparent, wireframe, side, flatShading, vertexColors, linewidth, size, depthTest and depthWrite'}`);
        const vertexColors = !!m.vertexColors && !!g.attributes.color;
        const c = vertexColors && m._color._white() ? [1, 1, 1, 1] : m._color._surface();
        const lit = o.isMesh && (m.isMeshStandardMaterial || m.isMeshPhongMaterial || m.isMeshLambertMaterial);
        const dashed = !o.isMesh && m.isLineDashedMaterial && m.dashSize > 0;
        const scale = dashed && m.scale > 0 ? m.scale : 1;
        // Its place in the frame's list (a label inside it names it: the mesh doesn't hide its own label).
        o._at = objects.length;
        objects.push({
          geometry: bufferOf(g, !!o.isLineLoop), kind, matrix: elements(o.matrixWorld),
          color: [c[0], c[1], c[2]], opacity: clamp((m.transparent ? (isNum(m.opacity) ? m.opacity : 1) : 1) * (c[3] == null ? 1 : c[3]), 0, 1),
          lit: !!lit, flat: !!m.flatShading, normalColors: !!(o.isMesh && m.isMeshNormalMaterial), vertexColors,
          side: SIDES[m.side] || 'front', wireframe: !!(o.isMesh && m.wireframe),
          width: o.isMesh ? (isNum(m.wireframeLinewidth) ? m.wireframeLinewidth : 1) : isNum(m.linewidth) ? m.linewidth : 1,
          size: isNum(m.size) ? m.size : 1, sizeAttenuation: m.sizeAttenuation !== false,
          dash: dashed ? [m.dashSize / scale, Math.max(0, m.gapSize) / scale] : null,
          depthTest: m.depthTest !== false, depthWrite: m.depthWrite !== false, order: isNum(o.renderOrder) ? o.renderOrder : 0,
        });
      });
      if (shadows) report('castShadow and receiveShadow are ignored: shadows cast by objects aren\'t drawn');
      if (!anyLight) {
        for (let i = 0; i < 3; i++) ambient[i] = DEFAULT_AMBIENT;
        const d = new Vector3(DEFAULT_FROM[0], DEFAULT_FROM[1], DEFAULT_FROM[2]).transformDirection(camera.matrixWorld);
        lights.push({ direction: [d.x, d.y, d.z], color: [DEFAULT_KEY, DEFAULT_KEY, DEFAULT_KEY] });
      }
      // Sky and ground each take the ambient light too: ambient light is the same from every side.
      const up = hemisphere ? [ambient[0] + sky[0], ambient[1] + sky[1], ambient[2] + sky[2]] : ambient;
      const down = hemisphere ? [ambient[0] + ground[0], ambient[1] + ground[1], ambient[2] + ground[2]] : null;
      const lum = c => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
      const total = (down ? (lum(up) + lum(down)) / 2 : lum(up)) + lights.reduce((s, l) => s + lum(l.color), 0);
      if (total > MAX_LIGHT) {
        const k = MAX_LIGHT / total;
        for (let i = 0; i < 3; i++) { up[i] *= k; if (down) down[i] *= k; }
        for (const l of lights) l.color = l.color.map(v => v * k);
      }
      let background = null;
      const back = options.background !== undefined ? options.background : scene.background;
      if (back != null) {
        const colour = asColor(back);
        if (colour._literal) report(`A background from outside the palette is ignored (the page shows through): give a palette colour, as 'bg', 'card' or 'raised'`);
        else { const b = colour._surface(); background = toHex(b, b[3]).length === 7 ? toHex(b) + 'ff' : toHex(b, b[3]); }
      }
      // Where the camera is and what it looks at, in words a report can use (hosts draw from `view` and `projection`).
      const eye = here.setFromMatrixPosition(camera.matrixWorld), at = camera._orbit ? camera._orbit.target : camera._target || null;
      const round = v => +(+v).toFixed(3);
      const about = { position: [round(eye.x), round(eye.y), round(eye.z)], target: at ? [round(at.x), round(at.y), round(at.z)] : null, orthographic: !!camera.isOrthographicCamera };
      return { x: rect.x, y: rect.y, w: rect.w, h: rect.h, view: elements(camera.matrixWorldInverse), projection: elements(camera.projectionMatrix), background, ambient: up, ground: down, lights, objects, camera: about };
    }

    // ---------- f.three, f.render, f.orbit ----------
    const num = (v, d) => (isNum(v) ? v : d);
    const cameraCheck = (camera, call) => { if (!camera || !camera.isCamera) throw new Error(`${call}: camera is a THREE.PerspectiveCamera or THREE.OrthographicCamera (f.three gives one)`); };
    const wholeRect = () => ({ x: 0, y: 0, w: f.width, h: f.height });
    // After a handler moved a camera: what was drawn with it follows, even in a figure with no draw function.
    // Such a figure's shapes stay placed, so they are changed in place and the frame the engine gives next carries them
    // (the frame of the event that moved the camera; kit.redraw asks for one where there is no event).
    // A figure with a draw function draws again after the handler (and each animation frame), and that draw renders the
    // scene anew: following here too would lay the scene and its text out twice for every move of a drag.
    function refresh(camera) {
      if (typeof kit.draws === 'function' && kit.draws()) return;
      if (camera._views) for (const again of camera._views.values()) again();
    }
    // The cameras that have drawn: a theme change in a figure with no draw function colours their scenes again.
    const cameras = new Set();
    let watching = false;
    function watch(camera) {
      cameras.add(camera);
      if (cameras.size > 32) cameras.delete(cameras.values().next().value);
      if (watching || typeof kit.recolour !== 'function') return;
      watching = true;
      kit.recolour(() => { for (const c of cameras) refresh(c); });
    }
    // How an orbit's zoom is asked for: 'pinch' (a pinch or ⌘-wheel; a plain wheel scrolls the page) unless the page chose the plain wheel.
    function zoomHandlers(orbit, shape, handlers) {
      handlers.wheel = orbit._wheel;
      if (orbit._zoomWith !== 'wheel') shape.wheelMode = 'pinch';
    }

    function three(o) {
      o = o || {};
      for (const k of Object.keys(o)) if (!['fov', 'position', 'lookAt', 'near', 'far', 'orthographic', 'fit'].includes(k)) kit.problem(`f.three: "${k}" isn't an option (fov, position, lookAt, near, far, orthographic, fit)`);
      const aspect = f.width / f.height || 1, fov = num(o.fov, 45), near = num(o.near, 0.1), far = num(o.far, 1000);
      const position = vec3(o.position || [4, 3, 5], 'position'), target = vec3(o.lookAt || [0, 0, 0], 'lookAt');
      let camera;
      if (o.orthographic) {
        // As much of the scene as the perspective camera would show at its target (or `orthographic` units, top to bottom).
        const height = isNum(o.orthographic) && o.orthographic !== true ? o.orthographic : 2 * position.distanceTo(target) * Math.tan(fov * DEG / 2);
        camera = new OrthographicCamera(-height * aspect / 2, height * aspect / 2, height / 2, -height / 2, near, far);
        camera._height = height;
      } else camera = new PerspectiveCamera(fov, aspect, near, far);
      camera._auto = true;
      camera.position.copy(position);
      camera.lookAt(target);
      camera._target = target.clone();
      // `fit`: every render frames what the scene holds (f.fit), easing there when it changes.
      if (o.fit) camera._fit = { margin: o.fit === true ? FIT_MARGIN : num(o.fit.margin, FIT_MARGIN), at: null, want: null, stop: null, from: null };
      return { THREE, scene: new Scene(), camera };
    }

    function render(scene, camera, o) {
      o = o || {};
      if (!scene || !scene.isObject3D) throw new Error('f.render(scene, camera): scene is a THREE.Scene (f.three gives one)');
      cameraCheck(camera, 'f.render(scene, camera)');
      const x = num(o.x, 0), y = num(o.y, 0);
      const rect = { x, y, w: num(o.width, f.width - x), h: num(o.height, f.height - y) };
      if (!(rect.w > 0 && rect.h > 0)) throw new Error('f.render: width and height are positive (the drawing\'s size by default)');
      const seen = new Set();
      camera._rect = rect;
      if (camera._fit) autoFit(scene, camera);
      const shape = Object.assign({ k: 'scene3d' }, flatten(scene, camera, rect, o, text => { if (!seen.has(text)) { seen.add(text); kit.problem(text); } }));
      // Named, so the labels drawn over it can say which scene hides them (a group's `probe`).
      shape.id = 's' + sceneSerial++;
      camera._shape = shape; camera._scene = scene;
      const handlers = {}, orbit = camera._orbit;
      if (orbit && orbit.enabled) {
        if (orbit.enableRotate) { handlers.drag = orbit._drag; handlers.grab = orbit._grab; }
        if (orbit.enableZoom) zoomHandlers(orbit, shape, handlers);
      }
      // The page's own handlers, as any shape's: its wheel is an ordinary one (every wheel over the scene is its).
      for (const k of ['drag', 'click', 'hover', 'wheel']) if (typeof o[k] === 'function') { handlers[k] = o[k]; if (k === 'drag') delete handlers.grab; if (k === 'wheel') delete shape.wheelMode; }
      kit.place(shape, handlers);
      // The scene's text (SpriteText, f.faceText), over its picture and under what the page draws next.
      const texts = sprites(scene, camera, shape), overlay = texts.any ? { k: 'group', matrix: null, opacity: null, clip: null, children: texts.shapes } : null;
      if (overlay) kit.place(overlay);
      watch(camera);
      if (!camera._views) camera._views = new Map();
      const view = `${scene.id}:${rect.x},${rect.y},${rect.w},${rect.h}`;
      camera._views.set(view, () => { Object.assign(shape, flatten(scene, camera, rect, o, null)); if (overlay) overlay.children = sprites(scene, camera, shape).shapes; });
      if (camera._views.size > 8) camera._views.delete(camera._views.keys().next().value);
      sweep(`${camera.id}:${view}`, shape);
      return shape;
    }

    // Three.js's OrbitControls: dragging turns the camera about its target; zooming moves it nearer or farther.
    // A scene must not swallow the page's scroll, so by default a pinch (or ⌘-wheel) zooms and a plain wheel
    // scrolls the page; `zoom: 'wheel'` gives the plain wheel to the scene, as OrbitControls has it; `zoom: false` is none.
    function orbit(camera, o) {
      cameraCheck(camera, 'f.orbit(camera)');
      if (camera._orbit) return camera._orbit;
      o = o || {};
      for (const k of Object.keys(o)) if (!['target', 'zoom', 'rotate', 'autoRotate', 'autoRotateSpeed', 'minDistance', 'maxDistance', 'minPolarAngle', 'maxPolarAngle', 'minAzimuthAngle', 'maxAzimuthAngle', 'minZoom', 'maxZoom', 'rotateSpeed', 'zoomSpeed'].includes(k)) kit.problem(`f.orbit: "${k}" isn't an option (target, zoom, autoRotate, minDistance, maxDistance, minPolarAngle, maxPolarAngle, rotateSpeed, zoomSpeed)`);
      if (o.zoom != null && ![true, false, 'wheel', 'pinch'].includes(o.zoom)) kit.problem(`f.orbit: zoom is 'pinch' (the default: a pinch or ⌘-wheel zooms, a plain wheel scrolls the page), 'wheel' (a plain wheel zooms) or false, not ${describe(o.zoom)}`);
      const listeners = [];
      let last = null, stop = null, spinning = false;
      const c = {
        object: camera,
        target: vec3(o.target || camera._target || [0, 0, 0], 'target').clone(),
        // (A camera that keeps its scene framed, f.three({ fit: true }), sets its own distance: nothing to zoom.)
        enabled: true, enableRotate: o.rotate !== false, enableZoom: o.zoom !== false && !camera._fit, enablePan: false, enableDamping: false, dampingFactor: 0.05,
        rotateSpeed: num(o.rotateSpeed, 1), zoomSpeed: num(o.zoomSpeed, 1),
        minDistance: num(o.minDistance, 0), maxDistance: num(o.maxDistance, Infinity), minZoom: num(o.minZoom, 0), maxZoom: num(o.maxZoom, Infinity),
        minPolarAngle: num(o.minPolarAngle, 0), maxPolarAngle: num(o.maxPolarAngle, Math.PI), minAzimuthAngle: num(o.minAzimuthAngle, -Infinity), maxAzimuthAngle: num(o.maxAzimuthAngle, Infinity),
        autoRotateSpeed: num(o.autoRotateSpeed, 2),
        get autoRotate() { return spinning; },
        set autoRotate(v) { v = !!v; if (v === spinning) return; spinning = v; if (v) spin(); else if (stop) { stop(); stop = null; } },
        getDistance: () => camera.position.distanceTo(c.target),
        getPolarAngle: () => spherical().phi,
        getAzimuthalAngle: () => spherical().theta,
        // Turns by angles (radians) and scales the distance, within the limits; then the camera looks at the target.
        turn(dTheta, dPhi, scale) {
          const s = spherical();
          s.theta = clamp(s.theta + (dTheta || 0), c.minAzimuthAngle, c.maxAzimuthAngle);
          // Never over the pole: the camera would flip.
          s.phi = clamp(clamp(s.phi + (dPhi || 0), c.minPolarAngle, c.maxPolarAngle), 1e-6, Math.PI - 1e-6);
          if (scale && scale !== 1) {
            if (camera.isOrthographicCamera) { camera.zoom = clamp(camera.zoom / scale, Math.max(c.minZoom, 1e-6), c.maxZoom); camera.updateProjectionMatrix(); }
            else s.radius = clamp(s.radius * scale, Math.max(c.minDistance, 1e-6), c.maxDistance);
          }
          const offset = new Vector3().setFromSphericalCoords(s.radius, s.phi, s.theta).applyQuaternion(s.back);
          camera.position.copy(c.target).add(offset);
          camera.lookAt(c.target);
          for (const fn of listeners) fn({ type: 'change', target: c });
          return c;
        },
        update: () => { c.turn(0, 0, 1); return false; },
        reset() { camera.position.copy(home.position); c.target.copy(home.target); camera.zoom = home.zoom; if (camera.updateProjectionMatrix) camera.updateProjectionMatrix(); return c.turn(0, 0, 1); },
        saveState() { home.position.copy(camera.position); home.target.copy(c.target); home.zoom = camera.zoom; },
        addEventListener(type, fn) { if (type === 'change' && typeof fn === 'function') listeners.push(fn); },
        removeEventListener(type, fn) { const i = listeners.indexOf(fn); if (i >= 0) listeners.splice(i, 1); },
        dispose() { c.autoRotate = false; },
      };
      const home = { position: camera.position.clone(), target: c.target.clone(), zoom: camera.zoom };
      // The camera's place about the target as angles: phi down from the camera's up, theta around it.
      function spherical() {
        const toY = new Quaternion().setFromUnitVectors(camera.up.clone().normalize(), new Vector3(0, 1, 0));
        const v = camera.position.clone().sub(c.target).applyQuaternion(toY), radius = v.length() || 1e-6;
        return { radius, theta: Math.atan2(v.x, v.z), phi: Math.acos(clamp(v.y / radius, -1, 1)), back: toY.clone().invert() };
      }
      function spin() {
        if (stop || typeof kit.animate !== 'function') return;
        let before = null;
        stop = kit.animate(now => {
          if (!spinning) { stop = null; return false; }
          const dt = before == null ? 0 : Math.min(0.1, (now - before) / 1000);
          before = now;
          // OrbitControls' pace: a full turn in 60 / autoRotateSpeed seconds.
          c.turn(-2 * Math.PI / 60 * c.autoRotateSpeed * dt, 0, 1);
          refresh(camera);
          if (typeof kit.redraw === 'function') kit.redraw();
          return true;
        });
      }
      // The engine says where each drag begins (`grab`, with the pointer's place when the host gives it): moves turn
      // from there. Without a place, the drag's first move only says where it began.
      c._grab = (x, y) => { last = isNum(x) && isNum(y) ? [x, y] : null; if (last) c.autoRotate = false; };
      c._drag = (x, y) => {
        if (!c.enabled || !c.enableRotate || !isNum(x) || !isNum(y)) return;
        const h = (camera._rect ? camera._rect.h : f.height) || 1;
        if (last) {
          c.autoRotate = false;
          c.turn(-2 * Math.PI * (x - last[0]) / h * c.rotateSpeed, -2 * Math.PI * (y - last[1]) / h * c.rotateSpeed, 1);
          refresh(camera);
        }
        last = [x, y];
      };
      c._drag.grab = c._grab;
      c._zoomWith = o.zoom === 'wheel' ? 'wheel' : 'pinch';
      c._wheel = dy => {
        if (!c.enabled || !c.enableZoom || !isNum(dy) || dy === 0) return;
        // A notch of a wheel (100) is OrbitControls' step of 5%.
        c.turn(0, 0, Math.pow(0.95, -c.zoomSpeed * clamp(dy, -400, 400) / 100));
        refresh(camera);
      };
      Object.defineProperty(camera, '_orbit', { value: c, writable: true, configurable: true });
      c.turn(0, 0, 1);
      if (o.autoRotate) c.autoRotate = true;
      return c;
    }

    // ---------- between the drawing and the scene ----------
    // Where a point of the world is in the drawing, for pinning 2D shapes to it.
    function project(point, camera) {
      cameraCheck(camera, 'f.project(point, camera)');
      const p = vec3(point, 'f.project(point, camera): point'), rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const v = camera.matrixWorldInverse.elements, q = camera.projectionMatrix.elements;
      const ex = v[0] * p.x + v[4] * p.y + v[8] * p.z + v[12], ey = v[1] * p.x + v[5] * p.y + v[9] * p.z + v[13], ez = v[2] * p.x + v[6] * p.y + v[10] * p.z + v[14];
      const cx = q[0] * ex + q[4] * ey + q[8] * ez + q[12], cy = q[1] * ex + q[5] * ey + q[9] * ez + q[13], cz = q[2] * ex + q[6] * ey + q[10] * ez + q[14], cw = q[3] * ex + q[7] * ey + q[11] * ez + q[15];
      const w = Math.abs(cw) || 1e-12, nx = cx / w, ny = cy / w, nz = cz / w;
      return { x: rect.x + (nx * 0.5 + 0.5) * rect.w, y: rect.y + (0.5 - ny * 0.5) * rect.h, visible: cw > 0 && Math.abs(nx) <= 1 && Math.abs(ny) <= 1 && Math.abs(nz) <= 1, depth: -ez };
    }
    // f.project for many points of one picture: the camera's matrices read once (f.project reads them for each point).
    function projector(camera) {
      const rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const v = camera.matrixWorldInverse.elements, q = camera.projectionMatrix.elements;
      return (x, y, z) => {
        const ex = v[0] * x + v[4] * y + v[8] * z + v[12], ey = v[1] * x + v[5] * y + v[9] * z + v[13], ez = v[2] * x + v[6] * y + v[10] * z + v[14];
        const cx = q[0] * ex + q[4] * ey + q[8] * ez + q[12], cy = q[1] * ex + q[5] * ey + q[9] * ez + q[13], cz = q[2] * ex + q[6] * ey + q[10] * ez + q[14], cw = q[3] * ex + q[7] * ey + q[11] * ez + q[15];
        const w = Math.abs(cw) || 1e-12, nx = cx / w, ny = cy / w, nz = cz / w;
        return { x: rect.x + (nx * 0.5 + 0.5) * rect.w, y: rect.y + (0.5 - ny * 0.5) * rect.h, visible: cw > 0 && Math.abs(nx) <= 1 && Math.abs(ny) <= 1 && Math.abs(nz) <= 1, depth: -ez };
      };
    }
    // The point of the world under a point of the drawing, on a plane: 'xy', 'xz' or 'yz' (through the origin),
    // a THREE.Plane, { normal, point } or { normal, constant }; by default the plane through the orbit's target facing the camera.
    function unproject(x, y, camera, plane) {
      cameraCheck(camera, 'f.unproject(x, y, camera, plane)');
      const rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const nx = (x - rect.x) / rect.w * 2 - 1, ny = 1 - (y - rect.y) / rect.h * 2;
      const near = new Vector3(nx, ny, -1).unproject(camera), far = new Vector3(nx, ny, 1).unproject(camera), dir = far.clone().sub(near).normalize();
      let normal, constant;
      if (plane == null) {
        normal = camera.getWorldDirection(new Vector3()).negate();
        constant = -normal.dot(camera._orbit ? camera._orbit.target : camera._target || new Vector3());
      } else if (typeof plane === 'string') {
        normal = { xy: new Vector3(0, 0, 1), yx: new Vector3(0, 0, 1), xz: new Vector3(0, 1, 0), zx: new Vector3(0, 1, 0), yz: new Vector3(1, 0, 0), zy: new Vector3(1, 0, 0) }[plane.toLowerCase()];
        if (!normal) throw new Error(`f.unproject: a plane is 'xy', 'xz', 'yz', a THREE.Plane or { normal, point }, not "${plane}"`);
        constant = 0;
      } else if (plane.normal) {
        normal = vec3(plane.normal, 'plane.normal').clone().normalize();
        constant = plane.point ? -normal.dot(vec3(plane.point, 'plane.point')) : (num(plane.constant, 0)) / (vec3(plane.normal).length() || 1);
      } else throw new Error('f.unproject: a plane is \'xy\', \'xz\', \'yz\', a THREE.Plane or { normal, point }');
      const along = normal.dot(dir);
      if (Math.abs(along) < 1e-9) return null;
      const t = -(normal.dot(near) + constant) / along;
      return t < 0 || !isFinite(t) ? null : near.addScaledVector(dir, t);
    }
    // ---------- labels that belong to the scene ----------
    // What this draw's labels cover: one that would lie over a nearer label of its scene moves aside, or is left out.
    let placed = [], dropped = 0, sceneSerial = 0, labelCalls = new Map();
    let drewAt = -Infinity;
    if (typeof kit.afterDraw === 'function') kit.afterDraw(() => { placed = []; dropped = 0; sceneSerial = 0; labelCalls = new Map(); drewAt = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : -Infinity; });
    // Where each label of a scene was moved to, kept between draws (by its camera, its text and which of that text it
    // is), so that as the camera turns a label keeps a place while it stays clear and glides to a new one when it must.
    const LABEL_EASE = 140;
    let labelsMovedAt = -Infinity, labelEasing = null;
    function labelMemo(camera, text) {
      if (!camera._labels) camera._labels = new Map();
      const n = (labelCalls.get(camera.id + '|' + text) || 0) + 1;
      labelCalls.set(camera.id + '|' + text, n);
      const key = text + '|' + n;
      let memo = camera._labels.get(key);
      if (!memo) {
        memo = { target: null, shown: null, at: null };
        camera._labels.set(key, memo);
        if (camera._labels.size > 64) camera._labels.delete(camera._labels.keys().next().value);
      }
      return memo;
    }
    // The offset shown now: eased towards `target` (from where it was shown) in a figure that draws again, at once otherwise.
    function easeLabel(memo, target) {
      const now = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : null;
      const still = now == null || !(typeof kit.draws === 'function' && kit.draws()) || (kit.host.reducedMotion && kit.host.reducedMotion()) || typeof kit.animate !== 'function';
      if (still || !memo.shown || memo.at == null || now - memo.at > 500) memo.shown = target.slice();
      else {
        const k = 1 - Math.exp(-Math.max(0, now - memo.at) / LABEL_EASE);
        memo.shown = [memo.shown[0] + (target[0] - memo.shown[0]) * k, memo.shown[1] + (target[1] - memo.shown[1]) * k];
        if (Math.abs(target[0] - memo.shown[0]) < 0.4 && Math.abs(target[1] - memo.shown[1]) < 0.4) memo.shown = target.slice();
      }
      memo.target = target.slice();
      memo.at = now;
      if (!still && (memo.shown[0] !== target[0] || memo.shown[1] !== target[1])) {
        labelsMovedAt = now;
        // Frames keep coming while a label is on its way, though nothing else moves.
        // (Not while something else draws the figure at a display frame's pace, as a drag does: those draws move it on.)
        if (!labelEasing) labelEasing = kit.animate(t => { if (t - labelsMovedAt > 40) { labelEasing = null; return false; } return t - drewAt < 20 ? 'wait' : true; });
      }
      return memo.shown;
    }
    const LABEL_PLACES = { above: [0.5, 1, 0, -1], below: [0.5, 0, 0, 1], left: [1, 0.5, -1, 0], right: [0, 0.5, 1, 0], center: [0.5, 0.5, 0, 0] };
    function anchorOf(anchor) {
      if (Array.isArray(anchor)) return [clamp(+anchor[0], 0, 1), clamp(+anchor[1], 0, 1)];
      let ax = 0.5, ay = 0.5;
      for (const w of String(anchor).toLowerCase().split(/[\s-]+/)) { if (w === 'left' || w === 'start') ax = 0; else if (w === 'right' || w === 'end') ax = 1; else if (w === 'top') ay = 0; else if (w === 'bottom') ay = 1; }
      return [ax, ay];
    }
    // The meshes a point of the world is inside (by their boxes), as their places in the frame's objects: a label at a
    // mesh's middle is seen through the mesh itself, and hidden only by what is in front of it.
    // The scene's meshes with their boxes and inverse matrices, found once for each picture (`stamp`: the shape rendered).
    const solidsOf = new WeakMap();
    function solids(scene, stamp) {
      const kept = solidsOf.get(scene);
      if (kept && stamp && kept.stamp === stamp) return kept.list;
      const list = [];
      scene.traverseVisible(o => {
        if (!o.isMesh || !isNum(o._at) || !o.geometry || !o.geometry.isBufferGeometry) return;
        if (!o.geometry.boundingBox) o.geometry.computeBoundingBox();
        const box = o.geometry.boundingBox;
        if (box.isEmpty()) return;
        list.push({ at: o._at, box, inverse: new Matrix4().copy(o.matrixWorld).invert(), slack: 1e-6 + 1e-3 * box.getSize(new Vector3()).length() });
      });
      solidsOf.set(scene, { stamp, list });
      return list;
    }
    function around(scene, point, stamp) {
      const out = [], local = new Vector3();
      if (!scene) return out;
      for (const { at, box, inverse, slack } of solids(scene, stamp)) {
        local.copy(point).applyMatrix4(inverse);
        if (local.x >= box.min.x - slack && local.x <= box.max.x + slack && local.y >= box.min.y - slack && local.y <= box.max.y + slack && local.z >= box.min.z - slack && local.z <= box.max.z + slack) out.push(at);
      }
      return out;
    }
    // A label at a point of the world: plain text, or the format's inline HTML (through f.label, where the engine has it).
    // It is part of its scene: faded where geometry is in front of its point (`occlude`), on a small backing so it reads
    // over any surface (`plate`), kept inside the drawing and clear of the scene's other labels.
    function label3d(point, content, s) {
      s = Object.assign({}, s);
      const camera = s.camera || lastCamera;
      delete s.camera;
      if (!camera) throw new Error('f.label3d(point, text): draw the scene first (f.render), or give the camera: f.label3d(point, text, { camera })');
      const at = project(point, camera), dx = num(s.dx, 0), dy = num(s.dy, 0);
      const occlude = s.occlude === undefined ? true : s.occlude, plate = s.plate === undefined ? true : !!s.plate;
      delete s.dx; delete s.dy; delete s.occlude; delete s.plate;
      if (![true, false, 'fade', 'hide'].includes(occlude)) kit.problem(`f.label3d: occlude is true (the default: the label fades where geometry is in front of its point), 'hide' or false, not ${describe(occlude)}`);
      if (!at.visible) return at;
      const text = String(content), world = vec3(point, 'f.label3d(point, text): point');
      let rich = null;
      if (/[<$]/.test(text)) { try { rich = f.label; } catch (e) { rich = null; } }
      // Its box in the drawing, and how it is drawn with that box's corner at a point.
      let box, draw;
      if (typeof rich === 'function') {
        const size = +s['font-size'] || +s.fontSize || 14, width = s.width == null ? null : +s.width;
        const m = (kit.host && kit.host.measureHtml ? kit.host.measureHtml(text, width, size) : null) || kit.measure(text.replace(/<[^>]*>/g, ''), { 'font-size': size, 'font-family': 'sans' });
        let [ax, ay] = anchorOf(s.anchor == null ? 'bottom' : s.anchor), x = at.x + dx, y = at.y + dy;
        const side = s.place == null ? null : LABEL_PLACES[s.place];
        if (side) { const gap = s.gap == null ? 6 : +s.gap; ax = side[0]; ay = side[1]; x += side[2] * gap; y += side[3] * gap; }
        const own = Object.assign({}, s, { anchor: [ax, ay] }), bw = +m.width || 0, bh = +m.height || 0;
        delete own.place; delete own.gap;
        box = [x - ax * bw, y - ay * bh, bw, bh];
        draw = (bx, by) => rich.call(f, bx + ax * bw, by + ay * bh, text, own);
      } else {
        const style = Object.assign({ 'text-anchor': 'middle', 'font-size': 13 }, s), size = +style['font-size'] || 13, anchor = style['text-anchor'];
        const w = kit.measure(text, style).width, lead = anchor === 'middle' || anchor === 'center' ? w / 2 : anchor === 'end' || anchor === 'right' ? w : 0;
        box = [at.x + dx - lead, at.y + dy - size * 0.82, w, size * 1.12];
        draw = (bx, by) => f.text(bx + lead, by + size * 0.82, text, style);
      }
      const pad = plate ? [5, 2] : [0, 0];
      let outer = [box[0] - pad[0], box[1] - pad[1], box[2] + 2 * pad[0], box[3] + 2 * pad[1]];
      // Inside the drawing.
      const within = b => [clamp(b[0], 2, Math.max(2, f.width - 2 - b[2])), clamp(b[1], 2, Math.max(2, f.height - 2 - b[3])), b[2], b[3]];
      outer = within(outer);
      const home = outer, memo = labelMemo(camera, text);
      const hits = (a, b) => a[0] < b[0] + b[2] + 2 && b[0] < a[0] + a[2] + 2 && a[1] < b[1] + b[3] + 2 && b[1] < a[1] + a[3] + 2;
      // Off the scene's own text (a mesh's value on its face), with as little movement as it can: home when home is clear (by a few points more
      // than it needs, if it is elsewhere now, so it doesn't hop back and forth across an edge), else where it was if
      // that is still clear, else the clear place nearest where it was, out from the middle of that text or to a side.
      const written = camera._written;
      if (written) {
        // Clear: over no more than a fifth of any text (a label over the corner of a number leaves it readable, and
        // doesn't move for it); `more`: near no text at all, by that many points. Only text it could reach is asked about.
        const cx0 = home[0] + home[2] / 2, cy0 = home[1] + home[3] / 2, reachX = 250 + home[2], reachY = 250 + home[3];
        const near = written.boxes.filter(w => Math.abs(w[0] + w[2] / 2 - cx0) < reachX && Math.abs(w[1] + w[3] / 2 - cy0) < reachY);
        const over = (a, w) => Math.max(0, Math.min(a[0] + a[2], w[0] + w[2]) - Math.max(a[0], w[0])) * Math.max(0, Math.min(a[1] + a[3], w[1] + w[3]) - Math.max(a[1], w[1]));
        const clear = (b, more) => more ? !near.some(w => hits([b[0] - more, b[1] - more, b[2] + 2 * more, b[3] + 2 * more], w)) : !near.some(w => over(b, w) > 0.2 * w[2] * w[3]);
        const was = memo.target && (memo.target[0] || memo.target[1]) ? within([home[0] + memo.target[0], home[1] + memo.target[1], home[2], home[3]]) : null;
        if (was ? clear(home, 4) : clear(home)) outer = home;
        else if (was && clear(was)) outer = was;
        else {
          let ux = home[0] + home[2] / 2 - written.centre[0], uy = home[1] + home[3] / 2 - written.centre[1];
          const l = Math.hypot(ux, uy);
          if (l < 1e-6) { ux = 0; uy = -1; } else { ux /= l; uy /= l; }
          const from = was || home, ways = [[ux, uy], [uy, -ux], [-uy, ux], [0, -1], [0, 1], [1, 0], [-1, 0]];
          let best = null, cost = Infinity;
          for (const [wx, wy] of ways) {
            for (let step = 4; step <= 240; step += 4) {
              const moved = within([home[0] + wx * step, home[1] + wy * step, home[2], home[3]]);
              if (!clear(moved)) continue;
              // Near where it is shown now, and not far from its point.
              const c = Math.hypot(moved[0] - from[0], moved[1] - from[1]) + 0.35 * Math.hypot(moved[0] - home[0], moved[1] - home[1]);
              if (c < cost) { cost = c; best = moved; }
              break;
            }
          }
          if (best) outer = best;
        }
      }
      // Clear of the scene's other labels: of two that would overlap, the farther moves up or down, else is left out.
      const others = placed.filter(l => l.camera === camera);
      const free = (b, skip, also) => b[1] >= 2 && b[1] + b[3] <= f.height - 2 && !others.some(l => l !== skip && !l.gone && hits(b, l.box)) && !(also && hits(b, also));
      const aside = (b, from, skip, also) => {
        const up = [b[0], from[1] - b[3] - 3, b[2], b[3]], down = [b[0], from[1] + from[3] + 3, b[2], b[3]];
        return (Math.abs(up[1] - b[1]) <= Math.abs(down[1] - b[1]) ? [up, down] : [down, up]).find(c => free(c, skip, also)) || null;
      };
      const leaveOut = () => { dropped++; if (dropped === 3) kit.problem('Labels of a 3D scene would lie over nearer ones, and three or more are left out: use fewer or shorter labels, or put the text on the objects themselves (f.faceText, THREE.SpriteText)'); };
      for (const l of others) {
        if (l.gone || !hits(outer, l.box)) continue;
        if (at.depth >= l.depth) {
          const moved = aside(outer, l.box, null, null);
          if (!moved) { leaveOut(); return Object.assign(at, { dropped: true }); }
          outer = moved;
        } else {
          const moved = aside(l.box, outer, l, outer);
          if (moved) { l.group.matrix = [1, 0, 0, 1, (l.group.matrix ? l.group.matrix[4] : 0) + moved[0] - l.box[0], (l.group.matrix ? l.group.matrix[5] : 0) + moved[1] - l.box[1]]; l.box = moved; }
          else { l.gone = true; l.group.children.length = 0; leaveOut(); }
        }
      }
      if (others.some(l => !l.gone && hits(outer, l.box))) { leaveOut(); return Object.assign(at, { dropped: true }); }
      // Its place as shown: on its way to `outer` from where it was (other labels are kept clear of where it is going).
      const shownAt = easeLabel(memo, [outer[0] - home[0], outer[1] - home[1]]), target = outer;
      outer = within([home[0] + shownAt[0], home[1] + shownAt[1], home[2], home[3]]);
      // (An engine without groups draws the words alone.)
      let grouped = null;
      try { grouped = f.group; } catch (e) { grouped = null; }
      if (typeof grouped !== 'function') { draw(outer[0] + pad[0], outer[1] + pad[1]); return at; }
      const inside = () => grouped.call(f, () => {
        if (plate) f.rect(outer[0], outer[1], outer[2], outer[3], { fill: 'card/85', stroke: 'none', rx: 4 });
        draw(outer[0] + pad[0], outer[1] + pad[1]);
      });
      const group = typeof kit.by === 'function' ? kit.by('label3d', inside) : inside();
      // The host asks the scene's depth buffer whether geometry is in front of the point, and fades (or hides) the label.
      if (occlude !== false && camera._shape) {
        const inside = around(camera._scene, world, camera._shape);
        group.probe = Object.assign({ scene: camera._shape.id, point: [world.x, world.y, world.z], hidden: occlude === 'hide' ? 0 : 0.25 }, inside.length ? { inside } : null);
      }
      placed.push({ camera, box: target, depth: at.depth, group, gone: false });
      return at;
    }

    // ---------- text in the scene: SpriteText objects, drawn as 2D text over the scene's picture ----------
    const FACES = { '+x': [1, 0, 0], '-x': [-1, 0, 0], '+y': [0, 1, 0], '-y': [0, -1, 0], '+z': [0, 0, 1], '-z': [0, 0, -1] };
    const AXES = ['x', 'y', 'z'], FACE_NAMES = Object.keys(FACES);
    // A sprite's size as shown, in the drawing's units: no smaller than can be read, no larger than a heading.
    const SPRITE_LEAST = 9, SPRITE_MIN = 10, SPRITE_MAX = 30;
    const luminance = c => 0.2126 * srgbToLinear(c[0]) + 0.7152 * srgbToLinear(c[1]) + 0.0722 * srgbToLinear(c[2]);
    // Ink or the background, whichever stands out more against a surface's colour.
    function readableOn(surface) {
      const ink = paletteRgb('ink'), bg = paletteRgb('bg');
      if (!surface || !ink || !bg) return 'ink';
      const l = luminance(surface), ratio = c => (Math.max(l, luminance(c)) + 0.05) / (Math.min(l, luminance(c)) + 0.05);
      return ratio(ink) >= ratio(bg) ? 'ink' : 'bg';
    }
    // The shapes of a scene's sprites as its camera sees them now: each a group of text (on a backing, if it has one) that
    // carries the point the host tests against the scene's depth. `any`: whether the scene has sprites at all.
    // A sprite's text width at a size: measured once for each text and weight (at 100), then scaled.
    const widths = new Map();
    function widthOf(text, size, weight) {
      const key = (weight || '') + '|' + text;
      let w = widths.get(key);
      if (w === undefined) {
        w = kit.measure(text, { 'font-size': 100, 'font-weight': weight }).width / 100;
        if (widths.size > 2000) widths.clear();
        widths.set(key, w);
      }
      return w * size;
    }
    function sprites(scene, camera, shape) {
      const shapes = [];
      let any = false;
      const persp = !!camera.isPerspectiveCamera, rect = camera._rect, eye = new Vector3().setFromMatrixPosition(camera.matrixWorld), see = projector(camera);
      const back = new Vector3(0, 0, 1).transformDirection(camera.matrixWorld);   // from the scene towards the camera
      // The drawing's units a unit of the scene spans, that far along the view.
      const unitAt = depth => (persp ? rect.h / 2 / (Math.max(depth, 1e-9) * Math.tan(camera.fov * DEG / 2) / (camera.zoom || 1)) : rect.h * (camera.zoom || 1) / Math.max(1e-9, camera.top - camera.bottom));
      // Where each sprite's text is (its first choice), for the labels drawn after to keep off it.
      const boxes = [];
      const emit = (o, text, p, size, colour, point, unless, also) => {
        const w = widthOf(text, size, o.fontWeight), children = [];
        if (!unless || !unless.length) boxes.push([p.x - w / 2 - 1, p.y - size * 0.6, w + 2, size * 1.2]);
        if (o.backgroundColor) children.push({ k: 'rect', x: p.x - w / 2 - 4, y: p.y - size * 0.62 - 1, w: w + 8, h: size * 1.24 + 2, s: kit.resolve('rect', { fill: o.backgroundColor === true ? 'card/85' : o.backgroundColor, stroke: 'none', rx: 4 })[0], by: 'SpriteText' });
        children.push({ k: 'text', x: p.x, y: p.y + 0.34 * size, spans: [{ t: text }], s: kit.resolve('text', { fill: colour, 'font-size': +size.toFixed(2), 'font-weight': o.fontWeight, 'text-anchor': 'middle' })[0] });
        const m = o.material || {}, opacity = m.transparent && isNum(m.opacity) ? clamp(m.opacity, 0, 1) : 1;
        const group = { k: 'group', matrix: null, opacity: opacity < 1 ? opacity : null, clip: null, children };
        if (m.depthTest !== false) {
          const inside = unless ? [] : around(scene, point, shape);
          group.probe = Object.assign({ scene: shape.id, point: [point.x, point.y, point.z], hidden: 0 }, unless && unless.length ? { unless } : null, also && also.length ? { also } : null, inside.length ? { inside } : null);
        }
        shapes.push(group);
      };
      scene.traverseVisible(o => {
        if (!o.isSpriteText) return;
        any = true;
        const text = o.text == null ? '' : String(o.text), parent = o.parent;
        if (!text) return;
        const material = parent && parent.isMesh ? (Array.isArray(parent.material) ? parent.material[0] : parent.material) : null;
        const colour = o.color != null ? o.color : readableOn(material && material._color ? material._color._surface() : null);
        if (!o._face || !parent || !parent.geometry || !parent.geometry.isBufferGeometry) {
          // On its own point, facing the camera: sized by its distance, within what can be read.
          const point = new Vector3().setFromMatrixPosition(o.matrixWorld), p = project(point, camera);
          if (!p.visible) return;
          emit(o, text, p, clamp((isNum(o.textHeight) ? o.textHeight : 0.4) * unitAt(p.depth), SPRITE_MIN, SPRITE_MAX), colour, point, null);
          return;
        }
        // On a face of its parent's box: the face asked for, or ('front') the one turned most to the camera that can be
        // seen. The text is sized to fit the face as it is seen, and left out where the face is too thin to hold it.
        const g = parent.geometry;
        if (!g.boundingBox) g.computeBoundingBox();
        // The box's faces in the world: its middle, and each axis of the mesh's matrix scaled to half the box that way.
        const bb = g.boundingBox, e = parent.matrixWorld.elements;
        const lc = [(bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2, (bb.min.z + bb.max.z) / 2], half = [(bb.max.x - bb.min.x) / 2, (bb.max.y - bb.min.y) / 2, (bb.max.z - bb.min.z) / 2];
        const mid = [e[0] * lc[0] + e[4] * lc[1] + e[8] * lc[2] + e[12], e[1] * lc[0] + e[5] * lc[1] + e[9] * lc[2] + e[13], e[2] * lc[0] + e[6] * lc[1] + e[10] * lc[2] + e[14]];
        const axis = [0, 1, 2].map(i => [e[4 * i] * half[i], e[4 * i + 1] * half[i], e[4 * i + 2] * half[i]]);
        const found = [];
        for (const name of FACE_NAMES) {
          if (o._face.face !== 'front' && o._face.face !== name) continue;
          const n = FACES[name], a = n[0] ? 0 : n[1] ? 1 : 2, sign = n[a], off = axis[a];
          const at = [mid[0] + sign * off[0], mid[1] + sign * off[1], mid[2] + sign * off[2]], reach = Math.hypot(off[0], off[1], off[2]);
          if (!(reach > 0)) continue;
          const normal = [sign * off[0] / reach, sign * off[1] / reach, sign * off[2] / reach];
          let facing;
          if (persp) { const tx = eye.x - at[0], ty = eye.y - at[1], tz = eye.z - at[2], tl = Math.hypot(tx, ty, tz) || 1; facing = (normal[0] * tx + normal[1] * ty + normal[2] * tz) / tl; }
          else facing = normal[0] * back.x + normal[1] * back.y + normal[2] * back.z;
          if (!(facing > 0.1)) continue;
          const p = see(at[0], at[1], at[2]);
          if (!p.visible) continue;
          const u = axis[(a + 1) % 3], v = axis[(a + 2) % 3];
          const s0 = see(at[0] + u[0], at[1] + u[1], at[2] + u[2]), s1 = see(at[0] - u[0], at[1] - u[1], at[2] - u[2]);
          const s2 = see(at[0] + v[0], at[1] + v[1], at[2] + v[2]), s3 = see(at[0] - v[0], at[1] - v[1], at[2] - v[2]);
          const su = [s0.x - s1.x, s0.y - s1.y], sv = [s2.x - s3.x, s2.y - s3.y];
          const long = Math.max(Math.hypot(su[0], su[1]), Math.hypot(sv[0], sv[1])), thick = long > 0 ? Math.abs(su[0] * sv[1] - su[1] * sv[0]) / long : 0;
          const side = 2 * Math.min(Math.hypot(u[0], u[1], u[2]), Math.hypot(v[0], v[1], v[2]));
          let size = Math.min((isNum(o._face.size) ? o._face.size : 0.46 * side) * unitAt(p.depth), 0.62 * thick, SPRITE_MAX);
          const w = widthOf(text, size, o.fontWeight);
          if (w > 0.82 * long) size *= 0.82 * long / w;
          if (size < SPRITE_LEAST) continue;
          // Points across the part of the face its text covers: it is shown only where all of them are seen, so a face
          // glimpsed through a gap narrower than its text keeps its text hidden (its middle alone would show it).
          const lift = 0.02 * reach, reachOf = Math.min(0.8, Math.max(0.2, Math.max(widthOf(text, Math.max(size, SPRITE_MIN), o.fontWeight), size) / Math.max(long, 1e-9)));
          const also = [[1, 0], [-1, 0], [0, 1], [0, -1], [0.7, 0.7], [-0.7, 0.7], [0.7, -0.7], [-0.7, -0.7]].map(([a1, b1]) => [0, 1, 2].map(k => Math.round((at[k] + normal[k] * lift + (u[k] * a1 + v[k] * b1) * reachOf) * 1e4) / 1e4));
          found.push({ facing, p, size: Math.max(size, SPRITE_MIN), also, point: new Vector3(at[0] + normal[0] * lift, at[1] + normal[1] * lift, at[2] + normal[2] * lift) });
        }
        found.sort((x, y) => y.facing - x.facing);
        const better = [];
        for (const c of found.slice(0, 3)) { emit(o, text, c.p, c.size, colour, c.point, better.slice(), c.also); better.push([c.point.x, c.point.y, c.point.z]); }
      });
      camera._written = boxes.length ? { boxes, centre: [boxes.reduce((s, b) => s + b[0] + b[2] / 2, 0) / boxes.length, boxes.reduce((s, b) => s + b[1] + b[3] / 2, 0) / boxes.length] } : null;
      return { shapes, any };
    }
    // A value on a mesh: text on a face of its box, turning with it, hidden where the face can't be seen.
    function faceText(mesh, text, o) {
      if (!mesh || !mesh.isObject3D || !mesh.geometry || !mesh.geometry.isBufferGeometry) throw new Error('f.faceText(mesh, text, { face }): mesh is a THREE.Mesh; the text sits on a face of its box');
      o = o || {};
      for (const k of Object.keys(o)) if (!['face', 'size', 'color'].includes(k)) kit.problem(`f.faceText: "${k}" isn't an option (face, size, color)`);
      const face = o.face == null ? 'front' : String(o.face);
      if (face !== 'front' && !FACES[face]) throw new Error(`f.faceText: face is 'front' (the default: whichever face is turned most to the camera and can be seen) or one of ${Object.keys(FACES).join(', ')}, not ${describe(o.face)}`);
      // One a mesh: asked again, its text changes.
      let sprite = mesh.children.find(c => c.isSpriteText && c._face);
      if (!sprite) { sprite = new SpriteText(); mesh.add(sprite); }
      sprite.text = text == null ? '' : typeof text === 'number' ? f.num(text) : String(text);
      sprite._face = { face, size: isNum(o.size) ? o.size : null };
      if (o.color !== undefined) sprite.color = o.color;
      return sprite;
    }

    // ---------- framing: the camera moved so that something fills the view ----------
    const FIT_MARGIN = 0.1;
    function boxOf(target, call) {
      if (target && target.isBox3) return target;
      if (target && target.isObject3D) {
        // What is drawn of it: the world box of its visible meshes, lines and points.
        const box = new Box3(), p = new Vector3();
        target.updateWorldMatrix(true, true);
        target.traverseVisible(o => {
          const a = o.geometry && o.geometry.attributes && o.geometry.attributes.position;
          if (a && !o.isLight) for (let i = 0; i < a.count; i++) box.expandByPoint(p.fromBufferAttribute(a, i).applyMatrix4(o.matrixWorld));
        });
        return box;
      }
      if (Array.isArray(target) && target.length && (Array.isArray(target[0]) || (target[0] && target[0].isVector3))) return new Box3().setFromPoints(target);
      throw new Error(`${call}: what to frame is the scene, an object of it, a THREE.Box3 or a list of points, not ${describe(target)}`);
    }
    // Where the camera must stand, looking the way it looks now, for `box` to fill its view less `margin` of it on each side.
    // From what the camera looks at, towards the camera.
    function towards(camera) {
      const dir = camera.position.clone().sub(camera._orbit ? camera._orbit.target : camera._target || new Vector3());
      if (dir.lengthSq() < 1e-12) dir.set(0, 0, 1);
      return dir.normalize();
    }
    // `from`: the direction the box is framed along, looking the way the camera looks now (by default, from where it is).
    // A camera that keeps its scene framed (fit: true) is framed along the way it first looked, so turning it never moves
    // it in or out: framed from where it is, it would (a long box's outline is smaller seen end on than across it).
    function framing(camera, box, margin, from) {
      const center = box.getCenter(new Vector3()), aim = camera._orbit ? camera._orbit.target : camera._target || new Vector3();
      const dir = towards(camera), d = from || dir;
      const right = new Vector3().crossVectors(camera.up, d);
      if (right.lengthSq() < 1e-9) right.set(1, 0, 0);
      right.normalize();
      const up = new Vector3().crossVectors(d, right), rect = camera._rect || wholeRect(), aspect = rect.w / rect.h || 1, k = 1 - 2 * clamp(isNum(margin) ? margin : FIT_MARGIN, 0, 0.45);
      let across = 0, tall = 0, near = -Infinity, distance = 0;
      const ty = camera.isPerspectiveCamera ? Math.tan(camera.fov * DEG / 2) / (camera.zoom || 1) * k : 1, tx = ty * aspect, rel = new Vector3();
      for (let i = 0; i < 8; i++) {
        rel.set(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z).sub(center);
        const x = Math.abs(rel.dot(right)), y = Math.abs(rel.dot(up)), z = rel.dot(d);
        across = Math.max(across, x); tall = Math.max(tall, y); near = Math.max(near, z);
        distance = Math.max(distance, z + x / tx, z + y / ty);
      }
      // However it is turned, the camera stays clear of the box (its near plane outside the box's sphere).
      const clear = box.getSize(new Vector3()).length() / 2 + 2 * (camera.near || 0.1);
      if (camera.isPerspectiveCamera) return { center, dir, distance: Math.max(distance, from ? clear : near + 2 * (camera.near || 0.1)), zoom: null };
      const zoom = Math.min((camera.top - camera.bottom) / 2 * k / Math.max(tall, 1e-9), (camera.right - camera.left) / 2 * k / Math.max(across, 1e-9));
      return { center, dir, distance: Math.max(camera.position.distanceTo(aim), from ? clear : near + 2 * (camera.near || 0.1)), zoom };
    }
    function frame(camera, to) {
      camera.position.copy(to.center).addScaledVector(to.dir, to.distance);
      camera.lookAt(to.center);
      if (camera._target) camera._target.copy(to.center); else camera._target = to.center.clone();
      if (camera._orbit) camera._orbit.target.copy(to.center);
      if (to.zoom != null && camera.zoom !== to.zoom) { camera.zoom = to.zoom; camera.updateProjectionMatrix(); }
    }
    // f.fit(camera, scene | object | box, { margin }): Three.js's usual way to frame an object
    // (new THREE.Box3().setFromObject(object), then the distance from the camera's fov), keeping the way the camera looks.
    function fit(camera, target, o) {
      cameraCheck(camera, 'f.fit(camera, scene)');
      o = o || {};
      for (const k of Object.keys(o)) if (k !== 'margin') kit.problem(`f.fit: "${k}" isn't an option (margin: the share of the view left clear on each side, ${FIT_MARGIN} by default)`);
      const box = boxOf(target, 'f.fit(camera, scene)');
      if (!box.isEmpty()) { frame(camera, framing(camera, box, o.margin)); refresh(camera); }
      return camera;
    }
    // f.three({ fit: true }): before each render the camera is framed on what the scene holds now. A change is eased, so a
    // scene that shrinks or grows is followed, not jumped to.
    function autoFit(scene, camera) {
      const state = camera._fit, box = boxOf(scene, 'f.render');
      if (box.isEmpty()) return;
      if (!state.from) state.from = towards(camera).clone();
      const want = framing(camera, box, state.margin, state.from);
      const still = kit.host && kit.host.reducedMotion && kit.host.reducedMotion();
      if (!state.at || still || typeof kit.animate !== 'function') { state.at = { center: want.center.clone(), distance: want.distance, zoom: want.zoom }; state.want = want; frame(camera, want); return; }
      state.want = want;
      const apart = () => state.at.center.distanceTo(state.want.center) > 0.002 * state.want.distance || Math.abs(state.at.distance - state.want.distance) > 0.002 * state.want.distance || (state.want.zoom != null && Math.abs(state.at.zoom - state.want.zoom) > 0.002 * state.want.zoom);
      frame(camera, { center: state.at.center, dir: want.dir, distance: state.at.distance, zoom: state.at.zoom });
      if (!apart() || state.stop) return;
      let before = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : null;
      state.stop = kit.animate(now => {
        const dt = before == null ? 16 : Math.max(0, now - before), k = 1 - Math.exp(-dt / 110), to = state.want;
        before = now;
        state.at.center.lerp(to.center, k);
        state.at.distance += (to.distance - state.at.distance) * k;
        if (to.zoom != null) state.at.zoom = (state.at.zoom == null ? to.zoom : state.at.zoom) + (to.zoom - (state.at.zoom == null ? to.zoom : state.at.zoom)) * k;
        const more = apart();
        if (!more) { state.at.center.copy(to.center); state.at.distance = to.distance; state.at.zoom = to.zoom; }
        frame(camera, { center: state.at.center, dir: towards(camera), distance: state.at.distance, zoom: state.at.zoom });
        refresh(camera);
        if (!more) { state.stop = null; return false; }
        return true;
      });
    }
    let lastCamera = null;

    return { THREE, Color, sweep, three, render: (scene, camera, o) => { const shape = render(scene, camera, o); lastCamera = camera; return shape; }, orbit, project, unproject, label3d, faceText, fit, flatten, refresh, watch, zoomHandlers, paletteRgb, readColour, scaled, materials: { MeshStandardMaterial, MeshBasicMaterial, LineBasicMaterial, PointsMaterial }, plots: new Map() };
  }

  // ================= Plotly's 3D traces =================

  const TRACES_3D = ['scatter3d', 'surface', 'mesh3d', 'cone'];
  const NOT_DRAWN_3D = ['isosurface', 'volume', 'streamtube'];
  const traceList = data => (Array.isArray(data) ? data : [data]).filter(t => t && typeof t === 'object');
  const has3d = data => traceList(data).some(t => TRACES_3D.includes(t.type) || NOT_DRAWN_3D.includes(t.type));
  const titleText = t => (t == null ? null : typeof t === 'object' ? (t.text == null ? null : String(t.text)) : String(t));
  // About `count` round values (1, 2, 2.5 or 5 times a power of ten) within [lo, hi].
  function niceTicks(lo, hi, count) {
    if (!(hi > lo)) return [lo];
    const raw = (hi - lo) / Math.max(1, count), mag = Math.pow(10, Math.floor(Math.log10(raw)));
    const step = [1, 2, 2.5, 5, 10].map(m => m * mag).find(s => s >= raw) || raw;
    const out = [];
    for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(+v.toFixed(12));
    return out;
  }
  // What each trace reads; anything else written on a trace is listed in the frame's problems as ignored.
  const READ = {
    all: ['type', 'name', 'showlegend', 'visible', 'opacity', 'hoverinfo', 'hovertemplate', 'hovertext', 'legendgroup', 'uid', 'scene', 'meta', 'customdata', 'ids'],
    scatter3d: ['x', 'y', 'z', 'mode', 'marker', 'line', 'text', 'textposition', 'textfont', 'connectgaps'],
    surface: ['x', 'y', 'z', 'surfacecolor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'contours', 'lighting', 'lightposition'],
    mesh3d: ['x', 'y', 'z', 'i', 'j', 'k', 'intensity', 'intensitymode', 'color', 'vertexcolor', 'facecolor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'flatshading', 'lighting', 'lightposition'],
    cone: ['x', 'y', 'z', 'u', 'v', 'w', 'sizemode', 'sizeref', 'anchor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'lighting', 'lightposition'],
  };

  // f.plot(data, layout) for 3D traces: Plotly's boxed axes, z up, turned by dragging.
  function plot3d(f, kit, data, layout) {
    const fig = figure3d(f, kit), T = fig.THREE, M = fig.materials;
    layout = layout || {};
    const traces = traceList(data).filter(t => t.visible !== false && t.visible !== 'legendonly');
    for (const t of traces) {
      if (NOT_DRAWN_3D.includes(t.type)) throw new Error(`A trace of type "${t.type}" isn't drawn by the format's charts; the 3D traces are ${TRACES_3D.join(', ')} (visual_format topic "3d")`);
      if (!TRACES_3D.includes(t.type)) throw new Error(`f.plot draws 2D traces or 3D traces (${TRACES_3D.join(', ')}), not both in one plot: "${t.type || 'scatter'}" is 2D. Draw it in a plot of its own (f.grid places plots side by side)`);
      for (const key of Object.keys(t)) if (!READ.all.includes(key) && !READ[t.type].includes(key)) kit.problem(`${t.type}.${key} is ignored`);
    }
    const ls = layout.scene || {};
    for (const key of Object.keys(ls)) if (!['xaxis', 'yaxis', 'zaxis', 'camera', 'aspectmode', 'aspectratio', 'dragmode', 'bgcolor', 'domain'].includes(key)) kit.problem(`layout.scene.${key} is ignored`);
    const W = f.width, H = f.height, title = titleText(layout.title);
    const rgbOf = colour => {
      const read = typeof colour === 'string' || typeof colour === 'number' ? fig.readColour(colour) : null;
      if (!read) { if (colour != null) kit.problem(`"${colour}" isn't a colour the charts know`); return fig.paletteRgb('ink') || [1, 1, 1, 1]; }
      return read.exact || fig.paletteRgb(read.name) || read.literal;
    };
    // A colour scale as v => [r, g, b]: the engine's f.scale (Plotly's names), or the copies above when it has none.
    function scale(spec, lo, hi, reverse) {
      if (!(hi > lo)) { lo -= 0.5; hi = lo + 1; }
      const stops = Array.isArray(spec) ? spec.map(s => [+s[0], typeof s[1] === 'string' && PALETTE.test(s[1]) ? s[1] : (c => (c ? nearestName(c[0], c[1], c[2]) : 'ink'))(parseCss(s[1]))]) : null;
      const name = stops ? null : spec == null ? 'Viridis' : String(spec);
      let engine = null;
      try { engine = f.scale; } catch (e) { engine = null; }
      if (typeof engine === 'function') {
        const fn = engine.call(f, stops || name, reverse ? [hi, lo] : [lo, hi]), seen = new Map();
        return v => {
          const c = fn(v);
          if (typeof c !== 'string') return Array.isArray(c) ? c : [0.5, 0.5, 0.5];
          let rgb = seen.get(c);
          if (!rgb) { rgb = fig.paletteRgb(c) || parseCss(c) || [0.5, 0.5, 0.5]; seen.set(c, rgb); }
          return rgb;
        };
      }
      const found = stops ? null : Object.keys(SCALES).find(k => k.toLowerCase() === name.toLowerCase());
      if (!stops && !found) throw new Error(`colorscale "${name}" isn't one the charts have: ${Object.keys(SCALES).join(', ')}, or stops between palette colours as [[0, 'blue'], [1, 'red']]`);
      const colours = stops ? stops.map(s => s[1]) : SCALES[found], at = stops ? stops.map(s => s[0]) : colours.map((_, i) => i / (colours.length - 1));
      const rgb = colours.map(c => (c[0] === '#' ? parseCss(c) : fig.paletteRgb(c) || [0.5, 0.5, 0.5]));
      return v => {
        let t = clamp((v - lo) / (hi - lo), 0, 1);
        if (reverse) t = 1 - t;
        if (!(t >= 0)) return [0.5, 0.5, 0.5];
        let i = 0;
        while (i < at.length - 2 && t > at[i + 1]) i++;
        const k = clamp((t - at[i]) / ((at[i + 1] - at[i]) || 1), 0, 1), a = rgb[i], b = rgb[i + 1];
        return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
      };
    }
    const extent = values => { let lo = Infinity, hi = -Infinity; for (const v of values) if (isNum(v)) { if (v < lo) lo = v; if (v > hi) hi = v; } return lo <= hi ? [lo, hi] : [0, 1]; };
    const column = (t, key, n) => { const a = t[key]; if (a == null) throw new Error(`A ${t.type} trace needs ${key}: an array of numbers`); if (n != null && a.length !== n) throw new Error(`${t.type}: ${key} has ${a.length} values where x has ${n}`); return a; };
    const HUES = ['blue', 'violet', 'green', 'red', 'cyan', 'pink', 'orange', 'yellow'];

    // ----- read the traces: their points (for the axes' ranges), and how to build each once the ranges are known
    const parts = [];
    let bar = null;
    traces.forEach((t, index) => {
      const hue = HUES[index % HUES.length], part = { t, xs: [], ys: [], zs: [], build: null, swatch: hue, labels: null };
      const opacity = isNum(t.opacity) ? clamp(t.opacity, 0, 1) : 1;
      const see = { transparent: opacity < 1, opacity };
      const colourBar = (fn, range, on) => { if (on && !bar) bar = { fn, range, title: titleText(t.colorbar && t.colorbar.title) }; };
      if (t.type === 'surface') {
        const z = t.z;
        if (!Array.isArray(z) || !z.length || !(Array.isArray(z[0]) || ArrayBuffer.isView(z[0]))) throw new Error('A surface trace needs z as a grid of numbers: z: [[…], […], …], one row for each y');
        const rows = z.length, cols = Math.max(...z.map(r => r.length));
        const grid = a => a != null && a.length > 0 && (Array.isArray(a[0]) || ArrayBuffer.isView(a[0]));
        const xAt = (i, j) => (t.x == null ? j : grid(t.x) ? t.x[i][j] : t.x[j]), yAt = (i, j) => (t.y == null ? i : grid(t.y) ? t.y[i][j] : t.y[i]);
        const cAt = t.surfacecolor ? (i, j) => t.surfacecolor[i][j] : (i, j) => z[i][j];
        const cs = [];
        for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) { part.xs.push(xAt(i, j)); part.ys.push(yAt(i, j)); part.zs.push(z[i][j]); cs.push(cAt(i, j)); }
        const auto = extent(cs), range = [isNum(t.cmin) ? t.cmin : auto[0], isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
        colourBar(fn, range, t.showscale !== false);
        part.swatch = toHex(fn((range[0] + range[1]) / 2));
        part.build = (world, scene) => {
          const positions = [], colors = [], indices = [], ok = [];
          for (let k = 0; k < rows * cols; k++) {
            const good = isNum(part.xs[k]) && isNum(part.ys[k]) && isNum(part.zs[k]);
            ok.push(good);
            const p = good ? world(part.xs[k], part.ys[k], part.zs[k]) : [0, 0, 0], c = fn(cs[k]);
            positions.push(p[0], p[1], p[2]); colors.push(c[0], c[1], c[2]);
          }
          for (let i = 0; i + 1 < rows; i++) {
            for (let j = 0; j + 1 < cols; j++) {
              const a = i * cols + j, b = a + 1, c = a + cols, d = c + 1;
              if (ok[a] && ok[b] && ok[c]) indices.push(a, b, c);
              if (ok[b] && ok[d] && ok[c]) indices.push(b, d, c);
            }
          }
          const g = new BufferGeometry()._build(positions, null, indices);
          g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ vertexColors: true, side: DoubleSide }, see))));
          // Contour lines on the surface: where it crosses each level of an axis.
          const contours = t.contours || {};
          for (const axis of ['x', 'y', 'z']) {
            const spec = contours[axis];
            if (!spec || !spec.show) continue;
            const values = axis === 'x' ? part.xs : axis === 'y' ? part.ys : part.zs, span = extent(values);
            let levels;
            if (isNum(spec.size) && spec.size > 0) { levels = []; for (let v = isNum(spec.start) ? spec.start : span[0]; v <= (isNum(spec.end) ? spec.end : span[1]) + 1e-9; v += spec.size) levels.push(v); }
            else levels = niceTicks(span[0], span[1], 10);
            const segments = [];
            for (let q = 0; q + 2 < indices.length; q += 3) {
              const tri = [indices[q], indices[q + 1], indices[q + 2]];
              for (const level of levels) {
                const cut = [];
                for (let e = 0; e < 3; e++) {
                  const a = tri[e], b = tri[(e + 1) % 3], va = values[a] - level, vb = values[b] - level;
                  if ((va < 0) === (vb < 0)) continue;
                  const k = va / (va - vb);
                  cut.push(positions[a * 3] + (positions[b * 3] - positions[a * 3]) * k, positions[a * 3 + 1] + (positions[b * 3 + 1] - positions[a * 3 + 1]) * k, positions[a * 3 + 2] + (positions[b * 3 + 2] - positions[a * 3 + 2]) * k);
                }
                if (cut.length === 6) segments.push(...cut);
              }
            }
            if (segments.length) scene.add(new LineSegments(new BufferGeometry()._build(segments, null, null), new M.LineBasicMaterial({ color: spec.color == null ? 'bg' : spec.color, linewidth: isNum(spec.width) ? spec.width : 1, transparent: true, opacity: 0.7 })));
          }
        };
      } else if (t.type === 'scatter3d') {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n);
        for (let i = 0; i < n; i++) { part.xs.push(x[i]); part.ys.push(y[i]); part.zs.push(z[i]); }
        const mode = t.mode || (n < 20 ? 'lines+markers' : 'lines'), marker = t.marker || {}, line = t.line || {};
        for (const key of Object.keys(marker)) if (!['size', 'color', 'colorscale', 'reversescale', 'cmin', 'cmax', 'opacity', 'showscale', 'colorbar', 'sizemode', 'sizeref', 'sizemin'].includes(key)) kit.problem(`scatter3d.marker.${key} is ignored`);
        for (const key of Object.keys(line)) if (!['width', 'color', 'colorscale', 'reversescale', 'cmin', 'cmax', 'dash'].includes(key)) kit.problem(`scatter3d.line.${key} is ignored`);
        // One colour (a palette's, or the trace's turn in the palette) or one per point (numbers through a scale, or colours).
        const perPoint = (spec, own) => {
          if (!Array.isArray(spec) && !ArrayBuffer.isView(spec)) return null;
          if (Array.from(spec).every(v => typeof v === 'number')) {
            const auto = extent(spec), range = [isNum(own.cmin) ? own.cmin : auto[0], isNum(own.cmax) ? own.cmax : auto[1]], fn = scale(own.colorscale, range[0], range[1], !!own.reversescale);
            colourBar(fn, range, !!own.showscale);
            return Array.from(spec, v => fn(v));
          }
          return Array.from(spec, v => rgbOf(v));
        };
        const markerColours = perPoint(marker.color, marker), lineColours = perPoint(line.color, line);
        const markerColour = markerColours ? null : marker.color != null ? marker.color : hue, lineColour = lineColours ? null : line.color != null ? line.color : markerColours ? hue : markerColour;
        const middle = list => toHex(list[Math.floor(list.length / 2)] || [0.5, 0.5, 0.5]);
        part.swatch = mode.includes('markers') ? (markerColours ? middle(markerColours) : markerColour) : lineColours ? middle(lineColours) : lineColour;
        part.build = (world, scene) => {
          const at = [], good = [];
          for (let i = 0; i < n; i++) { good.push(isNum(x[i]) && isNum(y[i]) && isNum(z[i])); at.push(good[i] ? world(x[i], y[i], z[i]) : [0, 0, 0]); }
          if (mode.includes('lines')) {
            const positions = [], colors = [];
            for (let i = 0; i + 1 < n; i++) {
              if (!good[i] || !good[i + 1]) continue;
              positions.push(...at[i], ...at[i + 1]);
              if (lineColours) colors.push(...lineColours[i].slice(0, 3), ...lineColours[i + 1].slice(0, 3));
            }
            if (positions.length) {
              const g = new BufferGeometry()._build(positions, null, null);
              if (lineColours) g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
              const dash = { dash: [0.05, 0.03], dot: [0.012, 0.03], dashdot: [0.05, 0.03], longdash: [0.09, 0.04] }[line.dash];
              const options = Object.assign({ linewidth: isNum(line.width) ? line.width : 2 }, lineColours ? { vertexColors: true } : { color: lineColour }, see);
              scene.add(new LineSegments(g, dash ? new T.LineDashedMaterial(Object.assign(options, { dashSize: dash[0], gapSize: dash[1] })) : new M.LineBasicMaterial(options)));
            }
          }
          if (mode.includes('markers')) {
            // Points of one size share an object; many sizes (a bubble chart) fall into at most twelve.
            const sizes = Array.isArray(marker.size) || ArrayBuffer.isView(marker.size) ? Array.from(marker.size, v => (isNum(v) ? Math.max(0, v) : 0)) : null;
            const ref = isNum(marker.sizeref) && marker.sizeref > 0 ? marker.sizeref : 1;
            const span = sizes ? extent(sizes) : null, many = sizes && new Set(sizes).size > 12, groups = new Map();
            for (let i = 0; i < n; i++) {
              if (!good[i]) continue;
              let size = sizes ? sizes[i] : isNum(marker.size) ? marker.size : 8;
              if (many) size = span[0] + Math.round((size - span[0]) / ((span[1] - span[0]) || 1) * 11) / 11 * (span[1] - span[0]);
              if (sizes) size /= ref;
              if (!(size > 0)) continue;
              let g = groups.get(size);
              if (!g) groups.set(size, (g = { positions: [], colors: [] }));
              g.positions.push(...at[i]);
              if (markerColours) g.colors.push(...markerColours[i].slice(0, 3));
            }
            const alpha = isNum(marker.opacity) ? clamp(marker.opacity, 0, 1) * opacity : opacity;
            for (const [size, g] of groups) {
              const geometry = new BufferGeometry()._build(g.positions, null, null);
              if (markerColours) geometry.setAttribute('color', new BufferAttribute(new Float32Array(g.colors), 3));
              scene.add(new Points(geometry, new M.PointsMaterial(Object.assign({ size, sizeAttenuation: false, transparent: alpha < 1, opacity: alpha }, markerColours ? { vertexColors: true } : { color: markerColour }))));
            }
          }
          if (mode.includes('text') && t.text != null) {
            part.labels = [];
            for (let i = 0; i < n; i++) if (good[i]) { const text = Array.isArray(t.text) ? t.text[i] : t.text; if (text != null) part.labels.push({ at: at[i], text: String(text), position: t.textposition || 'top center' }); }
          }
        };
      } else if (t.type === 'mesh3d') {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n);
        if (t.i == null || t.j == null || t.k == null) throw new Error('A mesh3d trace needs its triangles: i, j and k, the three corners\' indices of each (triangulating bare points, Plotly\'s alphahull and delaunayaxis, isn\'t in the format)');
        for (let q = 0; q < n; q++) { part.xs.push(x[q]); part.ys.push(y[q]); part.zs.push(z[q]); }
        const faces = Math.min(t.i.length, t.j.length, t.k.length), perFace = t.intensitymode === 'cell' || t.facecolor != null;
        let colours = null;
        if (t.intensity != null) {
          const auto = extent(t.intensity), range = [isNum(t.cmin) ? t.cmin : auto[0], isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
          colourBar(fn, range, t.showscale !== false);
          colours = Array.from(t.intensity, v => fn(v));
          part.swatch = toHex(fn((range[0] + range[1]) / 2));
        } else if (t.facecolor != null) colours = Array.from(t.facecolor, c => rgbOf(c));
        else if (t.vertexcolor != null) colours = Array.from(t.vertexcolor, c => (Array.isArray(c) ? c.map(v => v / (Math.max(...c.slice(0, 3)) > 1 ? 255 : 1)) : rgbOf(c)));
        else part.swatch = t.color != null ? t.color : hue;
        part.build = (world, scene) => {
          const positions = [], colors = [], indices = [];
          const corner = q => (isNum(x[q]) && isNum(y[q]) && isNum(z[q]) ? world(x[q], y[q], z[q]) : null);
          if (perFace) {
            // A colour per triangle: each triangle its own three vertices.
            for (let q = 0; q < faces; q++) {
              const p = [corner(t.i[q]), corner(t.j[q]), corner(t.k[q])], c = colours && colours[q] ? colours[q] : [1, 1, 1];
              if (p.some(v => !v)) continue;
              for (const v of p) { positions.push(v[0], v[1], v[2]); colors.push(c[0], c[1], c[2]); }
            }
          } else {
            for (let q = 0; q < n; q++) { const p = corner(q) || [0, 0, 0], c = colours && colours[q] ? colours[q] : [1, 1, 1]; positions.push(p[0], p[1], p[2]); colors.push(c[0], c[1], c[2]); }
            for (let q = 0; q < faces; q++) { const a = t.i[q], b = t.j[q], c = t.k[q]; if (corner(a) && corner(b) && corner(c)) indices.push(a, b, c); }
          }
          const g = new BufferGeometry()._build(positions, null, perFace ? null : indices);
          if (colours) g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ side: DoubleSide, flatShading: !!t.flatshading || perFace }, colours ? { vertexColors: true } : { color: part.swatch }, see))));
        };
      } else {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n), u = column(t, 'u', n), v = column(t, 'v', n), w = column(t, 'w', n);
        const norms = [];
        for (let q = 0; q < n; q++) { part.xs.push(x[q]); part.ys.push(y[q]); part.zs.push(z[q]); norms.push(Math.hypot(u[q], v[q], w[q])); }
        const auto = extent(norms), range = [isNum(t.cmin) ? t.cmin : Math.min(0, auto[0]), isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
        colourBar(fn, range, t.showscale !== false);
        part.swatch = toHex(fn((range[0] + range[1]) / 2));
        part.build = (world, scene, direction, size) => {
          const positions = [], colors = [], indices = [], sides = 10, biggest = auto[1] || 1;
          // The longest arrow is `sizeref` of the room each has (the plot's volume shared out); the rest in proportion.
          const room = Math.cbrt(size[0] * size[1] * size[2] / Math.max(1, n)), sizeref = isNum(t.sizeref) && t.sizeref > 0 ? t.sizeref : 1;
          const anchor = { tail: 0, tip: 1, center: 0.5, cm: 0.5 }[t.anchor] == null ? 0.5 : { tail: 0, tip: 1, center: 0.5, cm: 0.5 }[t.anchor];
          for (let q = 0; q < n; q++) {
            if (!(isNum(x[q]) && isNum(y[q]) && isNum(z[q]) && norms[q] > 0)) continue;
            const d = new Vector3(...direction(u[q], v[q], w[q]));
            const length = t.sizemode === 'absolute' ? d.length() * sizeref : 0.9 * room * sizeref * norms[q] / biggest;
            if (!(length > 0) || !isFinite(length)) continue;
            d.normalize();
            const p = new Vector3(...world(x[q], y[q], z[q])), base = p.clone().addScaledVector(d, -anchor * length), tip = base.clone().addScaledVector(d, length);
            const side = Math.abs(d.y) < 0.9 ? new Vector3(0, 1, 0) : new Vector3(1, 0, 0), a = new Vector3().crossVectors(d, side).normalize(), b = new Vector3().crossVectors(d, a), c = fn(norms[q]);
            const first = positions.length / 3, radius = 0.24 * length;
            positions.push(tip.x, tip.y, tip.z, base.x, base.y, base.z);
            for (let s = 0; s < sides; s++) { const ang = s / sides * Math.PI * 2, r = base.clone().addScaledVector(a, Math.cos(ang) * radius).addScaledVector(b, Math.sin(ang) * radius); positions.push(r.x, r.y, r.z); }
            for (let s = 0; s < sides + 2; s++) colors.push(c[0], c[1], c[2]);
            for (let s = 0; s < sides; s++) { const i0 = first + 2 + s, i1 = first + 2 + (s + 1) % sides; indices.push(first, i0, i1, first + 1, i1, i0); }
          }
          if (!positions.length) return;
          const g = new BufferGeometry()._build(positions, null, indices);
          g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ vertexColors: true, side: DoubleSide, flatShading: true }, see))));
        };
      }
      parts.push(part);
    });

    // ----- the axes: ranges, the box's proportions, ticks
    const axes = ['x', 'y', 'z'].map(name => {
      const spec = ls[name + 'axis'] || {}, auto = extent(parts.flatMap(p => p[name + 's']));
      let range = Array.isArray(spec.range) && isNum(spec.range[0]) && isNum(spec.range[1]) && spec.range[0] !== spec.range[1] ? [spec.range[0], spec.range[1]] : auto;
      if (range[0] === range[1]) range = [range[0] - 1, range[1] + 1];
      const lo = Math.min(range[0], range[1]), hi = Math.max(range[0], range[1]);
      const ticks = Array.isArray(spec.tickvals) ? spec.tickvals.filter(v => v >= lo && v <= hi) : niceTicks(lo, hi, isNum(spec.nticks) ? spec.nticks : 5);
      return { name, range, lo, hi, ticks, ticktext: Array.isArray(spec.ticktext) ? spec.ticktext : null, tickvals: spec.tickvals, title: spec.title === undefined ? name : titleText(spec.title), grid: spec.showgrid !== false, labels: spec.showticklabels !== false, visible: spec.visible !== false };
    });
    const spans = axes.map(a => a.hi - a.lo);
    let mode = ls.aspectmode || (ls.aspectratio ? 'manual' : 'auto');
    if (mode === 'auto') mode = Math.max(...spans) / Math.min(...spans) <= 4 ? 'data' : 'cube';
    let size = [1, 1, 1];
    if (mode === 'data') { const mean = Math.cbrt(spans[0] * spans[1] * spans[2]); size = spans.map(s => s / mean); }
    else if (mode === 'manual') { const r = ls.aspectratio || {}; size = [num3(r.x), num3(r.y), num3(r.z)]; }
    else if (mode !== 'cube') throw new Error(`layout.scene.aspectmode "${mode}" isn't cube, data, manual or auto`);
    // Plotly's z is up; the scene's y is. A point of the data in the scene: each axis scaled into the box, then (x, y, z) → (x, z, −y).
    const unit = (v, i) => ((v - axes[i].range[0]) / (axes[i].range[1] - axes[i].range[0]) - 0.5) * size[i];
    const world = (x, y, z) => [unit(x, 0), unit(z, 2), -unit(y, 1)];
    const direction = (u, v, w) => [u / (axes[0].range[1] - axes[0].range[0]) * size[0], w / (axes[2].range[1] - axes[2].range[0]) * size[2], -v / (axes[1].range[1] - axes[1].range[0]) * size[1]];
    const fromPlotly = p => new Vector3(num3(p && p.x, 0), num3(p && p.z, 0), -num3(p && p.y, 0));

    const scene = new Scene();
    for (const part of parts) part.build(world, scene, direction, size);

    // ----- the camera: kept between draws, so a plot stays where the learner turned it
    const top = title ? 26 : 0, barWidth = bar ? 62 : 0;
    const rect = { x: 0, y: top, w: Math.max(40, W - barWidth), h: Math.max(40, H - top) };
    const cam = ls.camera || {}, setup = JSON.stringify([cam, size, rect]);
    const key = JSON.stringify([traces.map(t => [t.type, t.name == null ? null : String(t.name), (t.x || t.z || []).length]), title, W, H]);
    let kept = fig.plots.get(key);
    if (!kept || kept.setup !== setup) {
      // Plotly's default eye: (1.25, 1.25, 1.25), looking at the box's middle.
      const e = cam.eye || {}, eye = new Vector3(num3(e.x, 1.25), num3(e.z, 1.25), -num3(e.y, 1.25)), centre = fromPlotly(cam.center);
      // Wide enough for the box and its labels at Plotly's default eye; taller when the plot is narrow.
      const aspect = rect.w / rect.h, fov = 2 * Math.atan(Math.tan(27 * DEG) * Math.max(1, 1.15 / aspect)) / DEG;
      const ortho = cam.projection && cam.projection.type === 'orthographic';
      let camera;
      if (ortho) { const h = 2 * eye.distanceTo(centre) * Math.tan(fov * DEG / 2); camera = new OrthographicCamera(-h * aspect / 2, h * aspect / 2, h / 2, -h / 2, 0.01, 100); camera._height = h; }
      else camera = new PerspectiveCamera(fov, aspect, 0.01, 100);
      camera._auto = true;
      camera.position.copy(eye);
      camera.lookAt(centre);
      const turn = layout.dragmode !== false && ls.dragmode !== false;
      kept = { setup, camera, orbit: turn ? fig.orbit(camera, { target: centre, minDistance: 0.4, maxDistance: 20 }) : null };
      fig.plots.set(key, kept);
    }
    const camera = kept.camera;

    // ----- the box: the three faces behind the data, as grids
    const half = size.map(s => s / 2);
    // A point given by its place along each Plotly axis (box units), in the scene.
    const P = (x, y, z) => [x, z, -y];
    let boxKey = null, boxObjects = [], labelAt = [];
    function box() {
      const e = camera.position.clone().sub(kept.orbit ? kept.orbit.target : new Vector3()), eye = [e.x, -e.z, e.y];
      // Per axis: −1 or 1, the side of the box away from the camera.
      const back = eye.map(v => (v >= 0 ? -1 : 1));
      // The z axis's labels go on the upright edge that is further left on the screen.
      const zEdges = [[-back[0], back[1]], [back[0], -back[1]]].map(s => ({ s, x: fig.project(P(s[0] * half[0], s[1] * half[1], 0), camera).x }));
      const zSide = zEdges[0].x <= zEdges[1].x ? zEdges[0].s : zEdges[1].s;
      const keyNow = back.join() + '|' + zSide.join();
      if (keyNow === boxKey) return;
      boxKey = keyNow;
      for (const o of boxObjects) scene.remove(o);
      const grid = [], frame = [];
      const at = (i, v) => clamp(unit(v, i), -half[i], half[i]);
      const point = c => P(c[0], c[1], c[2]);
      for (let k = 0; k < 3; k++) {
        // The face across axis k, on its far side: lines of the other two axes' ticks, and its outline.
        const i = (k + 1) % 3, j = (k + 2) % 3, c = [0, 0, 0];
        c[k] = back[k] * half[k];
        const line = (out, a, b) => { out.push(...point(a), ...point(b)); };
        for (const [p, q] of [[i, j], [j, i]]) {
          if (!axes[p].visible || !axes[p].grid) continue;
          for (const v of axes[p].ticks) {
            const a = c.slice(), b = c.slice();
            a[p] = b[p] = at(p, v); a[q] = -half[q]; b[q] = half[q];
            line(grid, a, b);
          }
        }
        for (const [p, q] of [[i, j], [j, i]]) for (const s of [-1, 1]) { const a = c.slice(), b = c.slice(); a[p] = b[p] = s * half[p]; a[q] = -half[q]; b[q] = half[q]; line(frame, a, b); }
      }
      // Where each axis's ticks and title go: along one edge of the box's outline, pointing away from the box.
      labelAt = [];
      const edges = [
        { axis: 0, fixed: [null, -back[1], back[2]], out: [0, -back[1], 0] },
        { axis: 1, fixed: [-back[0], null, back[2]], out: [-back[0], 0, 0] },
        { axis: 2, fixed: [zSide[0], zSide[1], null], out: zSide[0] === -back[0] ? [zSide[0], 0, 0] : [0, zSide[1], 0] },
      ];
      for (const edge of edges) {
        const a = axes[edge.axis];
        if (!a.visible) continue;
        const on = v => edge.fixed.map((s, i) => (s == null ? v : s * half[i])), out = edge.out;
        const off = (c, d) => c.map((v, i) => v + out[i] * d);
        let widest = 0;
        a.ticks.forEach((v, n) => {
          const c = on(at(edge.axis, v)), label = a.ticktext && a.tickvals ? String(a.ticktext[a.tickvals.indexOf(v)] ?? '') : number(v);
          frame.push(...point(c), ...point(off(c, 0.025)));
          if (a.labels) { labelAt.push({ from: point(c), at: point(off(c, 0.075)), text: label, size: 11 }); widest = Math.max(widest, width(label, 11)); }
        });
        // The title goes past the tick labels: `clear` is how wide they are.
        if (a.title) labelAt.push({ from: point(on(0)), at: point(off(on(0), 0.075)), text: a.title, size: 12, title: true, clear: widest });
      }
      boxObjects = [];
      if (grid.length) boxObjects.push(new LineSegments(new BufferGeometry()._build(grid, null, null), new M.LineBasicMaterial({ color: 'line', linewidth: 1 })));
      if (frame.length) boxObjects.push(new LineSegments(new BufferGeometry()._build(frame, null, null), new M.LineBasicMaterial({ color: 'faint', linewidth: 1 })));
      for (const o of boxObjects) { o.renderOrder = -1; scene.add(o); }
    }
    const number = v => { try { return f.num(v); } catch (e) { return String(+(+v).toFixed(3)); } };
    const width = (content, size) => { try { return +kit.measure(String(content), { 'font-size': size }).width || 0; } catch (e) { return String(content).length * size * 0.55; } };

    // ----- the words: tick labels, titles, text markers, the colour bar, the legend (2D shapes, placed by projecting)
    const resolved = (kind, style) => { const r = kit.resolve(kind, style); return Array.isArray(r) ? r[0] : r; };
    const text = (x, y, content, style) => ({ k: 'text', x, y, spans: [{ t: String(content) }], s: resolved('text', style) });
    const swatch = (x, y, w, h, colour, rx) => ({ k: 'rect', x, y, w, h, s: Object.assign(resolved('rect', { fill: 'none', stroke: 'none', rx }), { fill: colour }) });
    function words() {
      const out = [], taken = [];
      // A tick's label that would sit on one already placed (where two axes meet at a corner) is left out.
      const free = (x, y, content, size, anchor) => {
        const w = width(content, size), left = anchor === 'middle' ? x - w / 2 : anchor === 'end' ? x - w : x, box = [left - 2, y - size, left + w + 2, y + 2];
        if (taken.some(t => box[0] < t[2] && t[0] < box[2] && box[1] < t[3] && t[1] < box[3])) return false;
        taken.push(box);
        return true;
      };
      for (const l of labelAt) {
        const a = fig.project(l.from, camera), b = fig.project(l.at, camera);
        if (!isFinite(b.x) || !isFinite(b.y)) continue;
        // Which way the label leaves the box on the screen decides how it is anchored.
        const dx = b.x - a.x, dy = b.y - a.y, far = Math.hypot(dx, dy) || 1, flat = Math.abs(dx) < Math.abs(dy) * 0.6;
        if (l.title) {
          // A title: further the same way, past the tick labels (their width when they run sideways, a line when they sit below or above).
          const ux = dx / far, uy = dy / far, reach = 14 + Math.abs(ux) * (l.clear + width(l.text, l.size) / 2) + Math.abs(uy) * 16;
          out.push(text(b.x + ux * reach, b.y + uy * reach + 4, l.text, { 'font-size': l.size, fill: 'ink', 'text-anchor': 'middle' }));
        } else {
          const anchor = flat ? 'middle' : dx > 0 ? 'start' : 'end', y = b.y + (dy > 0 && flat ? 9 : 4);
          if (free(b.x, y, l.text, l.size, anchor)) out.push(text(b.x, y, l.text, { 'font-size': l.size, fill: 'muted', 'text-anchor': anchor }));
        }
      }
      for (const part of parts) {
        for (const l of part.labels || []) {
          const p = fig.project(l.at, camera);
          if (!p.visible) continue;
          const where = l.position, dy = where.includes('top') ? -8 : where.includes('bottom') ? 16 : 4;
          out.push(text(p.x + (where.includes('left') ? -8 : where.includes('right') ? 8 : 0), p.y + dy, l.text, { 'font-size': 12, 'text-anchor': where.includes('left') ? 'end' : where.includes('right') ? 'start' : 'middle' }));
        }
      }
      if (title) out.push(text(0, 16, title, { 'font-size': 14, 'font-weight': 700 }));
      if (bar) {
        const x = W - barWidth + 14, y0 = top + 24, height = Math.max(40, H - top - 48), steps = 32;
        if (bar.title) out.push(text(x, y0 - 9, bar.title, { 'font-size': 11, fill: 'muted' }));
        for (let i = 0; i < steps; i++) out.push(swatch(x, y0 + height * (1 - (i + 1) / steps), 12, height / steps + 0.5, toHex(bar.fn(bar.range[0] + (bar.range[1] - bar.range[0]) * (i + 0.5) / steps)), 0));
        for (const v of niceTicks(bar.range[0], bar.range[1], 5)) out.push(text(x + 17, y0 + height * (1 - (v - bar.range[0]) / ((bar.range[1] - bar.range[0]) || 1)) + 4, number(v), { 'font-size': 11, fill: 'muted' }));
      }
      const named = parts.filter(p => p.t.name != null && p.t.showlegend !== false);
      if (layout.showlegend === undefined ? named.length > 1 : layout.showlegend) {
        named.forEach((p, i) => {
          const y = top + 8 + i * 18;
          out.push(swatch(W - barWidth - 150, y, 12, 12, typeof p.swatch === 'string' && p.swatch[0] !== '#' ? toHex(rgbOf(p.swatch)) : p.swatch, 3));
          out.push(text(W - barWidth - 132, y + 10, p.t.name, { 'font-size': 12, fill: 'muted' }));
        });
      }
      return out;
    }

    // ----- place it; and keep it turning with the camera, even where nothing redraws
    camera._rect = rect;
    box();
    if (!kept.fitted) {
      // Once, from where the plot starts: open the lens until the box and the words around it are all in.
      kept.fitted = true;
      const points = labelAt.map(l => (l.title ? l.at.map((v, i) => v + (v - l.from[i]) * 3.2) : l.at));
      for (const sx of [-1, 1]) for (const sy of [-1, 1]) for (const sz of [-1, 1]) points.push(P(sx * half[0], sy * half[1], sz * half[2]));
      const roomX = 1 - 2 * 30 / rect.w, roomY = 1 - 2 * 16 / rect.h;
      let need = 0;
      for (const p of points) {
        const q = fig.project(p, camera);
        need = Math.max(need, Math.abs((q.x - rect.x) / rect.w * 2 - 1) / roomX, Math.abs((q.y - rect.y) / rect.h * 2 - 1) / roomY);
      }
      if (need > 0 && isFinite(need)) {
        if (camera.isPerspectiveCamera) camera.fov = clamp(2 * Math.atan(Math.tan(camera.fov * DEG / 2) * need) / DEG, 5, 120);
        else { camera._height *= need; camera.top = camera._height / 2; camera.bottom = -camera.top; camera.right = camera.top * rect.w / rect.h; camera.left = -camera.right; }
        camera.updateProjectionMatrix();
      }
    }
    const seen = new Set();
    const shape = Object.assign({ k: 'scene3d' }, fig.flatten(scene, camera, rect, {}, problem => { if (!seen.has(problem)) { seen.add(problem); kit.problem(problem); } }));
    const handlers = {};
    if (kept.orbit) { handlers.drag = kept.orbit._drag; handlers.grab = kept.orbit._grab; fig.zoomHandlers(kept.orbit, shape, handlers); }
    kit.place(shape, handlers);
    fig.watch(camera);
    const group = kit.place({ k: 'group', transform: null, matrix: null, opacity: null, clip: null, children: words() });
    camera._views = new Map([['plot', () => { box(); Object.assign(shape, fig.flatten(scene, camera, rect, {}, null)); group.children = words(); }]]);
    fig.sweep('plot:' + key, shape);
    return { scene, camera, orbit: kept.orbit, box: rect, project: (x, y, z) => fig.project(world(x, y, z), camera) };
  }
  const num3 = (v, d = 1) => (isNum(v) ? v : d);

  // ================= registration =================

  function install(f, kit) {
    const lazy = () => figure3d(f, kit);
    f.three = o => lazy().three(o);
    f.render = (scene, camera, o) => lazy().render(scene, camera, o);
    f.orbit = (camera, o) => lazy().orbit(camera, o);
    f.project = (point, camera) => lazy().project(point, camera);
    f.unproject = (x, y, camera, plane) => lazy().unproject(x, y, camera, plane);
    f.label3d = (point, content, s) => lazy().label3d(point, content, s);
    f.faceText = (mesh, text, o) => lazy().faceText(mesh, text, o);
    f.fit = (camera, target, o) => lazy().fit(camera, target, o);
    // Colours a scale gave are exact; any other #hex is from outside the palette and lands on its nearest hue.
    let scaleFn = null;
    try { scaleFn = f.scale; } catch (e) { scaleFn = null; }
    if (typeof scaleFn === 'function') {
      f.scale = function () {
        const fn = scaleFn.apply(f, arguments);
        if (typeof fn !== 'function') return fn;
        const wrapped = v => { const c = fn(v); if (typeof c === 'string' && c[0] === '#') lazy().scaled.add(c.trim()); return c; };
        return Object.assign(wrapped, fn);
      };
    }
    // f.plot hands the 3D traces over; everything else goes where it went.
    let plot = null;
    try { plot = f.plot; } catch (e) { plot = null; }
    f.plot = (data, layout) => {
      if (has3d(data)) return plot3d(f, kit, data, layout);
      if (typeof plot !== 'function') throw new Error('f.plot draws only 3D traces here (scatter3d, surface, mesh3d, cone): the charts module isn\'t loaded');
      return plot.call(f, data, layout);
    };
  }

  const Core = global.ExplainerCore;
  if (Core && typeof Core.extend === 'function') Core.extend(install, { topic: '3d' });
  if (Core) Core.plot3d = plot3d;
  // For the engine's hosts and tests: the installer, and whether a plot's data is 3D.
  global.ExplainerScene3d = { install, plot3d, has3d, traces: TRACES_3D.slice() };
})(typeof globalThis !== 'undefined' ? globalThis : this);
