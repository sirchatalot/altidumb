// The commands of src-tauri/src/commands.rs. Positions are in mils.

import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";

export type Kind =
  | "schematic"
  | "symbolLibrary"
  | "board"
  | "footprintLibrary"
  | "integratedLibrary";

export type Point = [number, number];
/** Left, bottom, right, top. */
export type Rect = [number, number, number, number];

export interface Place {
  path: string;
  page: number;
}

export interface ProjectFile {
  name: string;
  path: string;
  exists: boolean;
  kind: Kind | null;
}

export interface Project {
  path: string;
  documents: ProjectFile[];
  parameters: [string, string][];
}

export interface DocumentInfo {
  kind: Kind;
  warnings: string[];
  pages: { name: string; description: string; board: boolean }[];
}

export interface LayerInfo {
  id: number;
  name: string;
  group: "signal" | "plane" | "componentPair" | "mechanical" | "labels" | "other";
  color: [number, number, number];
  shown: boolean;
  used: boolean;
}

export interface PageInfo {
  origin: Point;
  datum: Point;
  area: Rect;
  metric: boolean;
  layers: LayerInfo[];
  components: { object: number; name: string }[];
  nets: { name: string; nodes: number }[];
}

export interface Summary {
  object: number;
  kind: string;
  name: string;
  net: string | null;
  owner: string | null;
}

export type Value =
  | { type: "text"; value: string }
  | { type: "length"; value: number }
  | { type: "point"; value: Point }
  | { type: "angle"; value: number }
  | { type: "flag"; value: boolean }
  | { type: "color"; value: [number, number, number] }
  | { type: "net"; value: string };

export interface Section {
  title: string;
  rows: { name: string; value: Value }[];
}

export interface Description {
  objects: Summary[];
  sections: Section[];
  members: number[];
  bounds: Rect | null;
  boxes: Rect[];
}

export interface Found {
  place: Place;
  object: number;
  kind: string;
  name: string;
}

async function invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (import.meta.env.DEV && !isTauri()) {
    // In a browser during development: see src-tauri/examples/bridge.rs.
    const reply = await fetch(`/bridge/${command}`, { method: "POST", body: JSON.stringify(args) });
    if (!reply.ok) throw (await reply.text()) || "The bridge is not running";
    const binary = reply.headers.get("Content-Type") === "application/octet-stream";
    return (await (binary ? reply.arrayBuffer() : reply.json())) as T;
  }
  return tauriInvoke<T>(command, args);
}

export const api = {
  openProject: (path: string) => invoke<Project>("open_project", { path }),
  hierarchy: (paths: string[]) =>
    invoke<{ path: string; children: string[] }[]>("hierarchy", { paths }),
  openDocument: (path: string) => invoke<DocumentInfo>("open_document", { path }),
  closeDocument: (path: string) => invoke<void>("close_document", { path }),
  pageInfo: (place: Place) => invoke<PageInfo>("page_info", { place }),
  pageScene: (place: Place) => invoke<ArrayBuffer>("page_scene", { place }),
  hit: (place: Place, at: Point, reach: number, shown: number[]) =>
    invoke<Summary[]>("hit", { place, at, reach, shown }),
  selectArea: (place: Place, area: Rect, touching: boolean, shown: number[]) =>
    invoke<number[]>("select_area", { place, area, touching, shown }),
  describe: (place: Place, objects: number[]) =>
    invoke<Description>("describe", { place, objects }),
  netObjects: (place: Place, net: string) => invoke<number[]>("net_objects", { place, net }),
  findText: (text: string, paths: string[]) => invoke<Found[]>("find_text", { text, paths }),
  crossProbe: (place: Place, object: number, paths: string[]) =>
    invoke<{ place: Place; objects: number[] } | null>("cross_probe", { place, object, paths }),
  startup: () => invoke<{ paths: string[]; benchmark: boolean }>("startup"),
  finishBenchmark: (report: unknown) => invoke<void>("finish_benchmark", { report }),
};
