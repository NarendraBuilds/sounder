/**
 * Generated media for the mock backend: a pseudo-QR placeholder SVG (not scannable), short tone
 * WAVs as data URLs (Freesound previews) or bytes (voice-line previews), and deterministic waveform peaks.
 */
import { hashString, prng } from "./seed";

const QR_SIZE = 29;

function finder(cells: boolean[][], ox: number, oy: number): void {
  for (let y = -1; y <= 7; y++) {
    for (let x = -1; x <= 7; x++) {
      const cx = ox + x;
      const cy = oy + y;
      if (cx < 0 || cy < 0 || cx >= QR_SIZE || cy >= QR_SIZE) continue;
      const ring = Math.max(Math.abs(x - 3), Math.abs(y - 3));
      cells[cy]![cx] = ring !== 2 && ring !== 4;
    }
  }
}

/**
 * Deterministic QR-looking SVG for `text`. It has finder and timing patterns but the data modules
 * are pseudo-random, so it is NOT a scannable code (the real one comes from the deck server).
 */
export function placeholderQrSvg(text: string): string {
  const rand = prng(hashString(text));
  const cells: boolean[][] = Array.from({ length: QR_SIZE }, () => Array.from({ length: QR_SIZE }, () => rand() > 0.52));
  // Quiet zones around the finders.
  finder(cells, 0, 0);
  finder(cells, QR_SIZE - 7, 0);
  finder(cells, 0, QR_SIZE - 7);
  for (let i = 8; i < QR_SIZE - 8; i++) {
    cells[6]![i] = i % 2 === 0;
    cells[i]![6] = i % 2 === 0;
  }
  const border = 2;
  const dim = QR_SIZE + border * 2;
  let path = "";
  for (let y = 0; y < QR_SIZE; y++) {
    for (let x = 0; x < QR_SIZE; x++) {
      if (cells[y]![x]) path += `M${x + border} ${y + border}h1v1h-1z`;
    }
  }
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${dim} ${dim}" shape-rendering="crispEdges">` +
    `<rect width="${dim}" height="${dim}" fill="#ffffff"/>` +
    `<path d="${path}" fill="#0b0d12"/></svg>`
  );
}

/** Encode bytes as base64 without relying on Node's Buffer. */
function base64(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}

/** A short mono 8-bit WAV tone (with a decaying envelope) as a `data:` URL. */
export function toneWavDataUrl(freqHz: number, durationMs = 450, sampleRate = 8000): string {
  return `data:audio/wav;base64,${base64(toneWav(freqHz, durationMs, sampleRate))}`;
}

/** A short mono 8-bit WAV tone (with a decaying envelope) as file bytes. */
export function toneWav(freqHz: number, durationMs = 450, sampleRate = 8000): Uint8Array {
  const n = Math.max(1, Math.round((durationMs / 1000) * sampleRate));
  const buf = new Uint8Array(44 + n);
  const view = new DataView(buf.buffer);
  const ascii = (off: number, s: string) => {
    for (let i = 0; i < s.length; i++) buf[off + i] = s.charCodeAt(i);
  };
  ascii(0, "RIFF");
  view.setUint32(4, 36 + n, true);
  ascii(8, "WAVE");
  ascii(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate, true);
  view.setUint16(32, 1, true);
  view.setUint16(34, 8, true);
  ascii(36, "data");
  view.setUint32(40, n, true);
  for (let i = 0; i < n; i++) {
    const t = i / sampleRate;
    const env = Math.min(1, i / 80) * Math.exp((-3 * i) / n);
    const s = Math.sin(2 * Math.PI * freqHz * t) * 0.6 + Math.sin(4 * Math.PI * freqHz * t) * 0.15;
    buf[44 + i] = Math.max(0, Math.min(255, Math.round(128 + 127 * s * env)));
  }
  return buf;
}

/** Deterministic waveform peaks (0..1) for a clip id, shaped like a short sound with an attack and decay. */
export function mockWaveform(clipId: string, buckets: number): number[] {
  const n = Math.max(1, Math.min(4096, Math.floor(buckets)));
  const rand = prng(hashString(`wave:${clipId}`));
  const bursts = 1 + Math.floor(rand() * 4);
  const centers = Array.from({ length: bursts }, () => rand());
  const out: number[] = [];
  for (let i = 0; i < n; i++) {
    const x = i / n;
    let env = 0;
    for (const c of centers) env = Math.max(env, Math.exp(-Math.pow((x - c) * 4.5, 2)));
    const attack = Math.min(1, x * 30);
    const tail = 1 - Math.pow(x, 6);
    const v = (0.15 + 0.85 * env) * attack * tail * (0.55 + 0.45 * rand());
    out.push(Math.round(Math.max(0, Math.min(1, v)) * 1000) / 1000);
  }
  return out;
}
