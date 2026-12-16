import type { BackgroundFill, RgbaColor } from "../lib/types";

export interface BackgroundPreset {
  id: string;
  name: string;
  fill: BackgroundFill;
}

const rgb = (r: number, g: number, b: number): RgbaColor => ({ r, g, b, a: 255 });

export function rgbaToCss(c: RgbaColor): string {
  return `rgba(${c.r}, ${c.g}, ${c.b}, ${(c.a / 255).toFixed(3)})`;
}

export function rgbaToHex(c: RgbaColor): string {
  const h = (n: number) => n.toString(16).padStart(2, "0");
  return `#${h(c.r)}${h(c.g)}${h(c.b)}`;
}

export function hexToRgba(hex: string, alpha = 255): RgbaColor {
  const clean = hex.replace("#", "").trim();
  if (clean.length !== 6) return rgb(244, 63, 94);
  return {
    r: Number.parseInt(clean.slice(0, 2), 16) || 0,
    g: Number.parseInt(clean.slice(2, 4), 16) || 0,
    b: Number.parseInt(clean.slice(4, 6), 16) || 0,
    a: alpha,
  };
}

export function fillToCss(fill: BackgroundFill): string {
  if (fill.type === "transparent") return "transparent";
  if (fill.type === "solid") return rgbaToCss(fill.color);
  const stops = fill.stops
    .map((s) => `${rgbaToCss(s.color)} ${Math.round(s.offset * 100)}%`)
    .join(", ");
  return `linear-gradient(${fill.angle_deg}deg, ${stops})`;
}

/** Curated 100% original Kaptu annotation color swatches. */
export const ANNOTATION_SWATCHES: { name: string; color: RgbaColor }[] = [
  { name: "Crimson", color: rgb(244, 63, 94) },
  { name: "Sky", color: rgb(56, 189, 248) },
  { name: "Amber", color: rgb(251, 191, 36) },
  { name: "Emerald", color: rgb(52, 211, 153) },
  { name: "Violet", color: rgb(167, 139, 250) },
  { name: "Coral", color: rgb(251, 113, 133) },
  { name: "Snow", color: rgb(248, 250, 252) },
  { name: "Obsidian", color: rgb(24, 24, 27) },
];

/** Curated 100% original Kaptu gradient & solid backgrounds for the Beautifier. */
export const BACKGROUND_PRESETS: BackgroundPreset[] = [
  {
    id: "midnight-aurora",
    name: "Midnight Aurora",
    fill: {
      type: "linear_gradient",
      angle_deg: 135,
      stops: [
        { offset: 0, color: rgb(26, 31, 58) },
        { offset: 0.5, color: rgb(46, 39, 86) },
        { offset: 1, color: rgb(20, 74, 92) },
      ],
    },
  },
  {
    id: "obsidian-cyan",
    name: "Obsidian Cyan",
    fill: {
      type: "linear_gradient",
      angle_deg: 125,
      stops: [
        { offset: 0, color: rgb(12, 24, 44) },
        { offset: 0.55, color: rgb(14, 72, 102) },
        { offset: 1, color: rgb(56, 189, 248) },
      ],
    },
  },
  {
    id: "sunset-ember",
    name: "Sunset Ember",
    fill: {
      type: "linear_gradient",
      angle_deg: 130,
      stops: [
        { offset: 0, color: rgb(251, 146, 60) },
        { offset: 0.52, color: rgb(236, 72, 153) },
        { offset: 1, color: rgb(91, 33, 182) },
      ],
    },
  },
  {
    id: "nordic-frost",
    name: "Nordic Frost",
    fill: {
      type: "linear_gradient",
      angle_deg: 140,
      stops: [
        { offset: 0, color: rgb(203, 213, 225) },
        { offset: 0.5, color: rgb(147, 197, 253) },
        { offset: 1, color: rgb(129, 140, 248) },
      ],
    },
  },
  {
    id: "emerald-dusk",
    name: "Emerald Dusk",
    fill: {
      type: "linear_gradient",
      angle_deg: 135,
      stops: [
        { offset: 0, color: rgb(6, 78, 59) },
        { offset: 0.5, color: rgb(13, 148, 136) },
        { offset: 1, color: rgb(52, 211, 153) },
      ],
    },
  },
  {
    id: "velvet-plum",
    name: "Velvet Plum",
    fill: {
      type: "linear_gradient",
      angle_deg: 145,
      stops: [
        { offset: 0, color: rgb(49, 16, 66) },
        { offset: 0.5, color: rgb(126, 34, 206) },
        { offset: 1, color: rgb(244, 114, 182) },
      ],
    },
  },
  {
    id: "solar-peach",
    name: "Solar Peach",
    fill: {
      type: "linear_gradient",
      angle_deg: 120,
      stops: [
        { offset: 0, color: rgb(254, 215, 170) },
        { offset: 0.5, color: rgb(253, 164, 175) },
        { offset: 1, color: rgb(192, 132, 252) },
      ],
    },
  },
  {
    id: "deep-ocean",
    name: "Deep Ocean",
    fill: {
      type: "linear_gradient",
      angle_deg: 160,
      stops: [
        { offset: 0, color: rgb(15, 23, 42) },
        { offset: 0.5, color: rgb(30, 58, 138) },
        { offset: 1, color: rgb(37, 99, 235) },
      ],
    },
  },
  {
    id: "carbon-slate",
    name: "Carbon Slate",
    fill: {
      type: "solid",
      color: rgb(24, 26, 33),
    },
  },
  {
    id: "paper-mist",
    name: "Paper Mist",
    fill: {
      type: "solid",
      color: rgb(238, 241, 246),
    },
  },
];
