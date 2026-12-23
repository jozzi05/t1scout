/** Types for oklch.js, which the Node tests and scripts import without a build step. */

/** `[L, C, h]` */
export type Oklch = [number, number, number];

export interface ColorToken {
  light: Oklch;
  dark: Oklch;
}

export type ColorScheme = 'light' | 'dark';

export const COLOR_TOKEN: RegExp;
export function parseColorTokens(source: string): Record<string, ColorToken>;
export function colorBlocks(source: string): [header: string, body: string][];
export function defaultColorTokens(source: string): Record<string, ColorToken>;
export function oklchToLinearSrgb(color: Oklch): [number, number, number];
export function linearSrgbToOklab(rgb: [number, number, number]): [number, number, number];
export function oklchToHex(color: Oklch): string;
export function tokenHex(source: string, name: string, scheme: ColorScheme): string;
