import { invoke, isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

export const site = "https://bumbles.mooo.com";
export type Channel = "regular" | "eternal";

export interface Release {
  id: number;
  channel: Channel;
  title: string;
  version: string | null;
  seasonId: string | null;
  filename: string;
  sizeBytes: number;
  publishedAt: string;
  downloadUrl: string;
  liteDownloadUrl: string | null;
  manifestUrl?: string | null;
  liteManifestUrl?: string | null;
}

export interface SeasonTheme {
  id: string;
  name: string;
  emoji: string;
  color1: string;
  color2: string;
  description: string;
  iconUrl: string | null;
}

export interface Season extends SeasonTheme {
  starts: string;
  ends: string | null;
}

export interface Catalog {
  releases: Record<Channel, Release | null>;
  seasons: {
    currentId: string | null;
    latestId: string | null;
    seasons: Season[];
    eternal: SeasonTheme;
  };
}

export interface PlayerStats {
  place: number;
  hours: number;
  deaths: number;
  score: number;
}

export interface Standings {
  seasonId: string;
  players: (PlayerStats & { nick: string })[];
}

export interface PlayerProfile {
  nick: string;
  registeredAt: string;
  rank: { name: string; color: string | null } | null;
  avatarUrl: string | null;
  skinPreviewUrl: string | null;
  stats: (PlayerStats & { seasonId: string })[];
  eternal: PlayerStats | null;
}

export const playerNick = /^[A-Za-z0-9_]{3,16}$/;
const seasonIdPattern = /^(?:eternal|[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})$/i;

async function read<T>(resource: string): Promise<T> {
  const response = await fetch(`/api/v1/${resource}`, {
    cache: "no-store",
    signal: AbortSignal.timeout(12_000),
  });
  if (!response.ok) throw { status: response.status };
  return response.json();
}

export async function readStandings(seasonId: string): Promise<Standings> {
  if (!seasonIdPattern.test(seasonId)) throw "invalid_input";
  if (isTauri()) return invoke("read_standings", { seasonId });
  const standings = await read<Standings>(`stats/${seasonId}`);
  if (standings?.seasonId !== seasonId || !Array.isArray(standings.players)) throw "invalid_response";
  return standings;
}

export async function readPlayer(nick: string): Promise<PlayerProfile> {
  if (!playerNick.test(nick)) throw "invalid_input";
  if (isTauri()) return invoke("read_player", { nick });
  const profile = await read<PlayerProfile>(`players/${nick}`);
  if (typeof profile?.nick !== "string" || profile.nick.toLowerCase() !== nick.toLowerCase() ||
      !Array.isArray(profile.stats)) throw "invalid_response";
  return profile;
}

export async function readHeroBackground() {
  if (isTauri()) {
    const bytes = await invoke<ArrayBuffer>("read_hero_background");
    return bytes.byteLength ? URL.createObjectURL(new Blob([bytes])) : null;
  }
  const path = await previewBackground();
  return path && /^\/backgrounds\/[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(path) ? site + path : null;
}

async function previewBackground() {
  const response = await fetch("/portal-background", {
    credentials: "omit", redirect: "error", cache: "no-store", signal: AbortSignal.timeout(12_000),
  });
  if (!response.ok) return null;
  const fragment = document.createElement("template");
  fragment.innerHTML = await response.text();
  return fragment.content.querySelector("img.hero-background")?.getAttribute("src") ?? null;
}

export function playerImageUrl(nick: string, kind: "avatar" | "body") {
  if (!playerNick.test(nick)) return null;
  const size = kind === "avatar" ? 64 : 160;
  return `https://mc-heads.net/${kind}/${nick}/${size}`;
}

export function playerImage(nick: string, url: string | null, kind: "avatar" | "body") {
  const expected = playerImageUrl(nick, kind);
  return url === expected ? expected : null;
}

export function portalErrorStatus(error: unknown) {
  if (typeof error === "object" && error !== null && "status" in error && typeof error.status === "number") {
    return error.status;
  }
}

export type CatalogView = { catalog: Catalog; savedAt: number; offline: boolean };

export async function readCatalog(): Promise<CatalogView> {
  if (isTauri()) return invoke<CatalogView>("read_catalog");

  const [releases, seasons] = await Promise.all([
    read<Catalog["releases"]>("releases"),
    read<Catalog["seasons"]>("seasons"),
  ]);
  return { catalog: { releases, seasons }, savedAt: Math.floor(Date.now() / 1000), offline: false };
}

export function portalUrl(path: string | null, kind: "download" | "icon"): string | null {
  if (!path) return null;
  const pattern = kind === "download"
    ? /^\/download\/\d+(?:\/lite)?$/
    : /^\/season-icons\/(?:[a-f0-9-]{36}|eternal)$/i;
  return pattern.test(path) ? site + path : null;
}

export async function openInBrowser(event: React.MouseEvent<HTMLAnchorElement>) {
  if (!isTauri()) return;
  event.preventDefault();
  await openUrl(event.currentTarget.href);
}
