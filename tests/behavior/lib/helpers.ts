export type Shape = { kind: 'circle'; r: number } | { kind: 'rect'; w: number; h: number };

export const clampTo = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));

export function label(n: number): string {
  return `#${n}`;
}
