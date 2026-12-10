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

export async function readCatalog(): Promise<Catalog> {
  if (isTauri()) return invoke<Catalog>("read_catalog");

  const read = async <T,>(resource: "releases" | "seasons"): Promise<T> => {
    const response = await fetch(`/api/v1/${resource}`, {
      cache: "no-store",
      signal: AbortSignal.timeout(12_000),
    });
    if (!response.ok) throw { status: response.status };
    return response.json();
  };
  const [releases, seasons] = await Promise.all([
    read<Catalog["releases"]>("releases"),
    read<Catalog["seasons"]>("seasons"),
  ]);
  return { releases, seasons };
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
