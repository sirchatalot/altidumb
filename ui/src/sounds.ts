// Sound effects for routing, if somebody wants them. All of them are made here from a few tones and some noise,
// so there are no files, and nothing is taken from a game.

import { settings } from "./settings.ts";

/** One tone that glides from one pitch to another, in hertz and seconds. */
export interface Tone {
  wave: "sine" | "square" | "sawtooth" | "triangle" | "noise";
  from: number;
  to?: number;
  at: number;
  for: number;
  /** From 0 to 1. */
  loud: number;
}

const tone = (wave: Tone["wave"], from: number, to: number, at: number, length: number, loud: number): Tone => ({
  wave,
  from,
  to,
  at,
  for: length,
  loud,
});

export const SOUNDS = {
  /** A radio that opens: what to route was chosen. */
  start: [
    tone("noise", 2400, 2400, 0, 0.03, 0.25),
    tone("square", 620, 620, 0.03, 0.05, 0.12),
    tone("square", 930, 940, 0.09, 0.08, 0.12),
  ],
  /** A bolt that snaps in: a corner is fixed. */
  corner: [tone("noise", 3200, 900, 0, 0.025, 0.3), tone("triangle", 1300, 420, 0.005, 0.07, 0.3)],
  /** A drill goes through the board. */
  via: [
    tone("sawtooth", 1100, 90, 0, 0.2, 0.16),
    tone("noise", 700, 200, 0.02, 0.18, 0.2),
    tone("sine", 95, 55, 0.18, 0.16, 0.5),
  ],
  /** Construction complete. */
  done: [
    tone("sawtooth", 294, 294, 0, 0.1, 0.1),
    tone("sawtooth", 440, 440, 0.1, 0.1, 0.1),
    tone("sawtooth", 587, 589, 0.2, 0.28, 0.12),
    tone("triangle", 147, 147, 0.2, 0.3, 0.3),
  ],
  /** Can't build there. */
  refused: [tone("square", 150, 140, 0, 0.09, 0.14), tone("square", 112, 104, 0.12, 0.16, 0.14)],
  /** The other way around: the last piece is taken back. */
  back: [tone("square", 900, 600, 0, 0.06, 0.1), tone("square", 560, 380, 0.07, 0.07, 0.1)],
  /** The base is under attack: a design rule is broken. */
  alarm: [
    tone("sawtooth", 420, 640, 0, 0.14, 0.13),
    tone("sawtooth", 420, 640, 0.18, 0.14, 0.13),
    tone("noise", 1200, 600, 0.32, 0.06, 0.15),
  ],
} satisfies Record<string, Tone[]>;

export type Sound = keyof typeof SOUNDS;

let context: AudioContext | null = null;
let hiss: AudioBuffer | null = null;

/** A second of noise, made once. */
function noise(audio: AudioContext): AudioBuffer {
  if (hiss) return hiss;
  hiss = audio.createBuffer(1, audio.sampleRate, audio.sampleRate);
  const samples = hiss.getChannelData(0);
  for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
  return hiss;
}

function sound(audio: AudioContext, { wave, from, to = from, at, for: length, loud }: Tone) {
  const begin = audio.currentTime + 0.01 + at;
  const end = begin + length;
  const volume = audio.createGain();
  // Without a slope at both ends there would be clicks.
  volume.gain.setValueAtTime(0, begin);
  volume.gain.linearRampToValueAtTime(loud * 0.4, begin + Math.min(0.008, length / 4));
  volume.gain.exponentialRampToValueAtTime(0.0005, end);
  volume.connect(audio.destination);
  let source: AudioScheduledSourceNode;
  if (wave === "noise") {
    const player = audio.createBufferSource();
    player.buffer = noise(audio);
    const filter = audio.createBiquadFilter();
    filter.type = "bandpass";
    filter.frequency.setValueAtTime(from, begin);
    filter.frequency.exponentialRampToValueAtTime(to, end);
    player.connect(filter).connect(volume);
    source = player;
  } else {
    const oscillator = audio.createOscillator();
    oscillator.type = wave;
    oscillator.frequency.setValueAtTime(from, begin);
    oscillator.frequency.exponentialRampToValueAtTime(to, end);
    oscillator.connect(volume);
    source = oscillator;
  }
  source.start(begin);
  source.stop(end + 0.02);
}

/** Plays a sound, if the user has switched them on. Without sound on this machine nothing happens. */
export function play(name: Sound) {
  if (!settings.value.sounds) return;
  try {
    context ??= new AudioContext();
    if (context.state === "suspended") void context.resume();
    for (const one of SOUNDS[name]) sound(context, one);
  } catch {
    // Routing goes on without it.
  }
}
