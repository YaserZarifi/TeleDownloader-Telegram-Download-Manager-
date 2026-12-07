import type { MediaItem } from "./types";

export interface BrowserMediaGroups {
  items: MediaItem[];
  downloadIds: Map<number, number[]>;
  versions: Map<number, MediaItem[]>;
  covers: Map<number, number>;
}

const imageExt = /\.(png|jpe?g|webp|gif|bmp|heic|avif)$/i;
const gameExt = /\.(iso|img|bin|cue|7z|zip|rar|nsp|xci|pkg|rom|gba|nds|3ds|cso|chd|apk|obb)$/i;

function archiveKey(name: string): string | null {
  const clean = name.replace(/\s+/g, " ").trim();
  const patterns = [
    /^(.*)\.part\d+\.rar$/i,
    /^(.*)\.(?:7z|zip)\.\d{3,}$/i,
    /^(.*)\.r\d{2}$/i,
    /^(.*)\.rar$/i,
  ];
  for (const pattern of patterns) {
    const match = clean.match(pattern);
    if (match?.[1]) return match[1].toLowerCase().replace(/[._-]+/g, " ").trim();
  }
  return null;
}

function variant(name: string): { base: string; label: string } | null {
  const stem = name.replace(/\.[^.]+$/, "");
  const tags = [...stem.matchAll(/[\[(]([^\])]+)[\])]/g)]
    .map((m) => m[1].trim())
    .filter((tag) => /\b(USA|US|Europe|EU|Japan|JP|World|English|Multi(?:-\d+)?|French|German|Spanish|Italian|Korean|Chinese|Russian|PAL|NTSC)\b/i.test(tag));
  const suffix = stem.match(/(?:^|[ _.-])(?:USA|US|Europe|EU|Japan|JP|World|English|Multi(?:-\d+)?|French|German|Spanish|Italian|Korean|Chinese|Russian|PAL|NTSC)(?:$|[ _.-])/i)?.[0]?.trim();
  const labels = [...tags, ...(suffix ? [suffix] : [])];
  if (!labels.length) return null;
  const base = stem.replace(/[\[(][^\])]+[\])]/g, " ")
    .replace(/(?:^|[ _.-])(?:USA|US|Europe|EU|Japan|JP|World|English|Multi(?:-\d+)?|French|German|Spanish|Italian|Korean|Chinese|Russian|PAL|NTSC)(?=$|[ _.-])/ig, " ")
    .replace(/[._-]+/g, " ").replace(/\s+/g, " ").trim().toLowerCase();
  return base ? { base, label: labels.join(" / ") } : null;
}

/** Derive compact browser tiles while retaining Telegram message ids for IPC. */
export function groupBrowserMedia(source: MediaItem[]): BrowserMediaGroups {
  const entries = source.map((item) => ({ item, hidden: false }));
  const downloadIds = new Map<number, number[]>();
  const versions = new Map<number, MediaItem[]>();
  const covers = new Map<number, number>();

  const archives = new Map<string, MediaItem[]>();
  for (const item of source) {
    const key = archiveKey(item.name);
    if (key) archives.set(key, [...(archives.get(key) ?? []), item]);
  }
  for (const parts of archives.values()) {
    if (parts.length < 2) continue;
    parts.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    const primary = parts[0]!;
    downloadIds.set(primary.message_id, parts.map((part) => part.message_id));
    for (const part of parts.slice(1)) {
      const entry = entries.find((candidate) => candidate.item.message_id === part.message_id);
      if (entry) entry.hidden = true;
    }
    const entry = entries.find((candidate) => candidate.item.message_id === primary.message_id);
    if (entry) entry.item = { ...primary, name: `${primary.name} · ${parts.length} parts` };
  }

  const variantsByBase = new Map<string, Array<{ item: MediaItem; label: string }>>();
  for (const item of source) {
    if (!gameExt.test(item.name)) continue;
    const parsed = variant(item.name);
    if (parsed) variantsByBase.set(parsed.base, [...(variantsByBase.get(parsed.base) ?? []), { item, label: parsed.label }]);
  }
  for (const candidates of variantsByBase.values()) {
    const unique = [...new Map(candidates.map((candidate) => [candidate.item.message_id, candidate])).values()];
    if (unique.length < 2) continue;
    const primary = unique[0]!.item;
    const primaryEntry = entries.find((candidate) => candidate.item.message_id === primary.message_id);
    if (!primaryEntry) continue;
    versions.set(primary.message_id, unique.map((candidate) => candidate.item));
    primaryEntry.item = { ...primary, name: `${primary.name} · ${unique.map((candidate) => candidate.label).join(" / ")}` };
    for (const candidate of unique.slice(1)) {
      const entry = entries.find((row) => row.item.message_id === candidate.item.message_id);
      if (entry) entry.hidden = true;
    }
  }

  // Artwork belongs to a nearby game when its filename shares a meaningful
  // title token, or when it is explicitly named cover/poster within 8 posts.
  const games = entries.filter((entry) => !entry.hidden && gameExt.test(entry.item.name));
  for (const art of entries.filter((entry) => !entry.hidden && entry.item.kind === "photo" && imageExt.test(entry.item.name))) {
    const artStem = art.item.name.replace(/\.[^.]+$/, "").toLowerCase().replace(/[._-]+/g, " ");
    const nearby = games.map(({ item }) => {
      const gameStem = item.name.replace(/\.[^.]+$/, "").toLowerCase().replace(/[._-]+/g, " ");
      const named = /\b(cover|poster|box ?art)\b/i.test(artStem) && Math.abs(item.message_id - art.item.message_id) <= 8;
      const common = artStem.length > 4 && (gameStem.includes(artStem) || artStem.includes(gameStem));
      return { item, score: common ? 0 : named ? 1 : Infinity };
    }).filter((candidate) => Number.isFinite(candidate.score)).sort((a, b) => a.score - b.score || Math.abs(a.item.message_id - art.item.message_id) - Math.abs(b.item.message_id - art.item.message_id));
    if (nearby.length && (nearby.length === 1 || nearby[0]!.score !== nearby[1]!.score || Math.abs(nearby[0]!.item.message_id - art.item.message_id) !== Math.abs(nearby[1]!.item.message_id - art.item.message_id))) {
      const game = nearby[0]!.item;
      covers.set(game.message_id, art.item.message_id);
      art.hidden = true;
    }
  }

  return { items: entries.filter((entry) => !entry.hidden).map((entry) => entry.item), downloadIds, versions, covers };
}

