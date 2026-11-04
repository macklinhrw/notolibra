/**
 * Adds two numbers.
 *
 * Works with **any** finite numbers. See {@link Math.max} for related helpers.
 * @param a - The first number.
 * @param b The second number.
 * @returns The sum of `a` and `b`.
 * @example
 * ```ts
 * add(1, 2) // 3
 * ```
 * @deprecated Use `sum` instead.
 * @see https://example.com/docs
 * @throws {RangeError} When a result overflows.
 */
export function add(a: number, b: number): number {
  return a + b;
}
const xs = [1, 2, 3].map((x) => add(x, 1));
JSON.stringify(xs);
