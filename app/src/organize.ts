import type { MeetingInfo } from "./api";
import { t } from "./i18n";

export const MAX_TAGS = 20;
export const MAX_TAG = 30;
export const MAX_FOLDER_NAME = 40;
export const MAX_DEPTH = 3;

export const TAG_LONG = t("태그는 {n}자까지 쓸 수 있습니다.", { n: MAX_TAG });
export const TAGS_MANY = t("태그는 {n}개까지 붙일 수 있습니다.", { n: MAX_TAGS });
export const FOLDER_EMPTY = t("폴더 이름을 입력하세요.");
export const FOLDER_LONG = t("폴더 이름은 {n}자까지 쓸 수 있습니다.", { n: MAX_FOLDER_NAME });
export const FOLDER_SLASH = t("폴더 이름에 /는 쓸 수 없습니다.");
export const FOLDER_RESERVED = t("‘none’은 폴더 이름으로 쓸 수 없습니다.");
export const FOLDER_DUP = t("같은 위치에 이름이 같은 폴더가 있습니다.");
export const FOLDER_DEPTH = t("폴더는 {n}단계까지 만들 수 있습니다.", { n: MAX_DEPTH });

export interface Folder {
  id: string;
  name: string;
  parent: string | null;
  order: number;
  created_at: string;
}

export interface NoteMeta {
  favorite: boolean;
  tags: string[];
  folder: string | null;
}

export type MetaPatch = Partial<NoteMeta>;

export type OrganisedNote = Pick<MeetingInfo, "id" | "title" | "created_at" | "duration_sec"> & Partial<Pick<MeetingInfo, "favorite" | "tags" | "folder" | "updated_at">>;

export const visible = (s: string): string => s.replace(/\p{Cf}/gu, (c) => (c === "\u200d" ? c : ""));

export const foldKey = (s: string): string => s.normalize("NFC").toUpperCase().toLowerCase().replace(/ς/g, "σ");

export function cmpCodePoints(a: string, b: string): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const x = a.charCodeAt(i);
    const y = b.charCodeAt(i);
    if (x === y) continue;
    const xs = x >= 0xd800 && x <= 0xdfff;
    if (xs !== (y >= 0xd800 && y <= 0xdfff)) return xs ? 1 : -1;
    return x < y ? -1 : 1;
  }
  return Math.sign(a.length - b.length);
}

export type SortKey = "updated" | "created" | "title" | "duration";
export type SortOrder = "asc" | "desc";

export const SORTS: { key: SortKey; label: string }[] = [
  { key: "updated", label: t("최근 수정 순") },
  { key: "created", label: t("만든 순") },
  { key: "title", label: t("제목 순") },
  { key: "duration", label: t("길이 순") },
];

export const defaultOrder = (sort: SortKey): SortOrder => (sort === "title" ? "asc" : "desc");

export const DEFAULT_SORT: { sort: SortKey; order: SortOrder } = { sort: "updated", order: "desc" };

export function readSortPrefs(s: { list_sort?: unknown; list_order?: unknown } | null | undefined): { sort: SortKey; order: SortOrder } {
  const sort = SORTS.find((x) => x.key === s?.list_sort)?.key ?? DEFAULT_SORT.sort;
  const order = s?.list_order === "asc" || s?.list_order === "desc" ? s.list_order : defaultOrder(sort);
  return { sort, order };
}

const ts = (iso: string | undefined | null): number => {
  const n = iso ? Date.parse(iso) : NaN;
  return Number.isFinite(n) ? n : 0;
};

export const updatedAt = (m: Pick<OrganisedNote, "created_at" | "updated_at">): string => m.updated_at || m.created_at;

function compareBy(sort: SortKey): (a: OrganisedNote, b: OrganisedNote) => number {
  const tail = (a: OrganisedNote, b: OrganisedNote) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  switch (sort) {
    case "title":
      return (a, b) => {
        return cmpCodePoints(foldKey(a.title || ""), foldKey(b.title || "")) || ts(a.created_at) - ts(b.created_at) || tail(a, b);
      };
    case "created":
      return (a, b) => ts(a.created_at) - ts(b.created_at) || tail(a, b);
    case "updated":
      return (a, b) => ts(updatedAt(a)) - ts(updatedAt(b)) || tail(a, b);
    default:
      return (a, b) => a.duration_sec - b.duration_sec || ts(a.created_at) - ts(b.created_at) || tail(a, b);
  }
}

export function sortNotes<T extends OrganisedNote>(notes: readonly T[], sort: SortKey, order: SortOrder): T[] {
  const cmp = compareBy(sort);
  const sign = order === "desc" ? -1 : 1;
  return [...notes].sort((a, b) => sign * cmp(a, b));
}

export interface TreeNode {
  folder: Folder;
  depth: number;
  children: TreeNode[];
  count: number;
}

const byOrder = (a: Folder, b: Folder) => a.order - b.order || cmpCodePoints(foldKey(a.name), foldKey(b.name)) || cmpCodePoints(a.id, b.id);

export const folderOf = (m: Pick<OrganisedNote, "folder">, known: ReadonlySet<string>): string | null => (m.folder && known.has(m.folder) ? m.folder : null);

export function buildFolderTree(folders: readonly Folder[], notes: readonly Pick<OrganisedNote, "folder">[]): TreeNode[] {
  const ids = new Set(folders.map((f) => f.id));
  const own = new Map<string, number>();
  for (const n of notes) {
    const f = folderOf(n, ids);
    if (f) own.set(f, (own.get(f) ?? 0) + 1);
  }
  const kids = new Map<string | null, Folder[]>();
  for (const f of folders) {
    const p = f.parent && ids.has(f.parent) && f.parent !== f.id ? f.parent : null;
    kids.set(p, [...(kids.get(p) ?? []), f]);
  }
  const seen = new Set<string>();
  const build = (parent: string | null, depth: number): TreeNode[] =>
    [...(kids.get(parent) ?? [])]
      .sort(byOrder)
      .filter((f) => !seen.has(f.id) && seen.add(f.id))
      .map((folder) => {
        const children = build(folder.id, depth + 1);
        return { folder, depth, children, count: (own.get(folder.id) ?? 0) + children.reduce((n, c) => n + c.count, 0) };
      });
  return build(null, 1);
}

export function visibleRows(tree: readonly TreeNode[], expanded: ReadonlySet<string>): TreeNode[] {
  return tree.flatMap((n) => [n, ...(expanded.has(n.folder.id) ? visibleRows(n.children, expanded) : [])]);
}

export function subtreeIds(folders: readonly Folder[], id: string): Set<string> {
  const out = new Set([id]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const f of folders) {
      if (f.parent && out.has(f.parent) && !out.has(f.id)) {
        out.add(f.id);
        grew = true;
      }
    }
  }
  return out;
}

export function depthOf(folders: readonly Folder[], id: string | null): number {
  const by = new Map(folders.map((f) => [f.id, f]));
  let n = 0;
  for (let cur = id ? by.get(id) : undefined; cur && n <= folders.length; cur = cur.parent ? by.get(cur.parent) : undefined) n++;
  return n;
}

export function folderPath(folders: readonly Folder[], id: string | null): string {
  const by = new Map(folders.map((f) => [f.id, f]));
  const names: string[] = [];
  for (let cur = id ? by.get(id) : undefined; cur && names.length <= folders.length; cur = cur.parent ? by.get(cur.parent) : undefined) names.unshift(cur.name);
  return names.join(" / ");
}

export function checkFolderName(raw: string, siblings: readonly Folder[], self?: string): { ok: true; name: string } | { ok: false; error: string } {
  const name = visible(raw.normalize("NFC").split(/\s+/).filter(Boolean).join(" ").replace(/[\u0000-\u001f\u007f-\u009f]/g, ""));
  if (!name) return { ok: false, error: FOLDER_EMPTY };
  if (name.toLowerCase() === "none") return { ok: false, error: FOLDER_RESERVED };
  if (name.includes("/")) return { ok: false, error: FOLDER_SLASH };
  if ([...name].length > MAX_FOLDER_NAME) return { ok: false, error: FOLDER_LONG };
  if (siblings.some((f) => f.id !== self && foldKey(f.name) === foldKey(name))) return { ok: false, error: FOLDER_DUP };
  return { ok: true, name };
}

export const canNest = (folders: readonly Folder[], parent: string | null): boolean => depthOf(folders, parent) + 1 <= MAX_DEPTH;

export const siblingsOf = (folders: readonly Folder[], parent: string | null): Folder[] => folders.filter((f) => (f.parent ?? null) === parent);

export function dropOutcome(note: Pick<OrganisedNote, "folder"> | undefined, target: string | null, known: ReadonlySet<string>): { move: boolean; folder: string | null } {
  if (!note) return { move: false, folder: null };
  if (target !== null && !known.has(target)) return { move: false, folder: null };
  return { move: folderOf(note, known) !== target, folder: target };
}

export const normalizeTag = (raw: string): string =>
  visible(
    raw
      .normalize("NFC")
      .split(/\s+/)
      .filter(Boolean)
      .join(" ")
      .replace(/[\u0000-\u001f\u007f-\u009f]/g, ""),
  )
    .replace(/^#+/, "")
    .trim();

export const splitTags = (raw: string): string[] => raw.split(/[,\n，]/).map(normalizeTag).filter(Boolean);

export function addTags(current: readonly string[], raw: string): { tags: string[]; error: string | null } {
  const have = new Set(current.map(foldKey));
  const next = [...current];
  for (const t of splitTags(raw)) {
    if ([...t].length > MAX_TAG) return { tags: [...current], error: TAG_LONG };
    if (have.has(foldKey(t))) continue;
    have.add(foldKey(t));
    next.push(t);
  }
  return next.length > MAX_TAGS ? { tags: [...current], error: TAGS_MANY } : { tags: next, error: null };
}

export const removeTag = (tags: readonly string[], tag: string): string[] => tags.filter((t) => foldKey(t) !== foldKey(tag));

export interface TagCount {
  tag: string;
  count: number;
}

export function collectTags(notes: readonly Pick<OrganisedNote, "tags">[]): TagCount[] {
  const groups = new Map<string, { forms: Map<string, number>; count: number }>();
  for (const n of notes) {
    const here = new Map<string, string>();
    for (const x of n.tags ?? []) if (!here.has(foldKey(x))) here.set(foldKey(x), x.normalize("NFC"));
    for (const [k, t] of here) {
      const g = groups.get(k) ?? { forms: new Map(), count: 0 };
      g.count++;
      g.forms.set(t, (g.forms.get(t) ?? 0) + 1);
      groups.set(k, g);
    }
  }
  return [...groups.entries()]
    .map(([k, g]) => ({ k, tag: [...g.forms.entries()].sort((a, b) => b[1] - a[1])[0][0], count: g.count }))
    .sort((a, b) => b.count - a.count || (a.k < b.k ? -1 : a.k > b.k ? 1 : 0))
    .map(({ tag, count }) => ({ tag, count }));
}

export function suggestTags(all: readonly TagCount[], current: readonly string[], input: string, limit = 6): string[] {
  const q = foldKey(normalizeTag(input));
  const have = new Set(current.map(foldKey));
  const hits = all.filter((t) => !have.has(foldKey(t.tag)) && (!q || foldKey(t.tag).includes(q)));
  const starts = hits.filter((t) => foldKey(t.tag).startsWith(q));
  return [...starts, ...hits.filter((t) => !starts.includes(t))].slice(0, limit).map((t) => t.tag);
}

export interface NoteFilter {
  query: string;
  tags: readonly string[];
  folder: string | "none" | null;
}

export const NO_FILTER: NoteFilter = { query: "", tags: [], folder: null };
export const isFiltered = (f: NoteFilter): boolean => f.query.trim() !== "" || f.tags.length > 0 || f.folder !== null;

export function filterNotes<T extends OrganisedNote>(notes: readonly T[], f: NoteFilter, folders: readonly Folder[]): T[] {
  const q = foldKey(f.query.trim());
  const want = f.tags.map(foldKey);
  const known = new Set(folders.map((x) => x.id));
  const scope = f.folder && f.folder !== "none" ? subtreeIds(folders, f.folder) : null;
  return notes.filter((n) => {
    if (q && !foldKey(n.title || "").includes(q)) return false;
    if (want.length) {
      const have = new Set((n.tags ?? []).map(foldKey));
      if (!want.every((t) => have.has(t))) return false;
    }
    if (f.folder === "none") return folderOf(n, known) === null;
    if (scope) {
      const at = folderOf(n, known);
      return at !== null && scope.has(at);
    }
    return true;
  });
}

export interface ListGroup<T> {
  day: string | null;
  items: T[];
}

export function groupForList<T extends OrganisedNote>(sorted: readonly T[], sort: SortKey): ListGroup<T>[] {
  if (sort === "title" || sort === "duration") return sorted.length ? [{ day: null, items: [...sorted] }] : [];
  const groups: ListGroup<T>[] = [];
  for (const item of sorted) {
    const day = (sort === "updated" ? updatedAt(item) : item.created_at).slice(0, 10) || t("날짜 없음");
    const last = groups[groups.length - 1];
    if (last?.day === day) last.items.push(item);
    else groups.push({ day, items: [item] });
  }
  return groups;
}

export function applyMeta<T extends OrganisedNote>(notes: readonly T[], id: string, patch: MetaPatch): T[] {
  return notes.map((n) => (n.id === id ? { ...n, ...patch } : n));
}

export function touchNote<T extends OrganisedNote>(notes: readonly T[], id: string, updatedAt: string | undefined): readonly T[] {
  if (!updatedAt || !notes.some((n) => n.id === id && n.updated_at !== updatedAt)) return notes;
  return notes.map((n) => (n.id === id ? { ...n, updated_at: updatedAt } : n));
}

export const metaOf = (n: Pick<OrganisedNote, "favorite" | "tags" | "folder"> | undefined): NoteMeta => ({ favorite: n?.favorite === true, tags: n?.tags ?? [], folder: n?.folder ?? null });

export interface SidebarFold {
  favorites: boolean;
  folders: boolean;
  tags: boolean;
  open: string[];
  months: Record<string, boolean>;
}

export const DEFAULT_FOLD: SidebarFold = { favorites: true, folders: true, tags: true, open: [], months: {} };

export function parseFold(raw: string | null): SidebarFold {
  try {
    const v = JSON.parse(raw ?? "null") as Partial<SidebarFold> | null;
    if (!v || typeof v !== "object") return DEFAULT_FOLD;
    const bool = (x: unknown, d: boolean) => (typeof x === "boolean" ? x : d);
    return {
      favorites: bool(v.favorites, true),
      folders: bool(v.folders, true),
      tags: bool(v.tags, true),
      open: Array.isArray(v.open) ? v.open.filter((x): x is string => typeof x === "string") : [],
      months: v.months && typeof v.months === "object" && !Array.isArray(v.months) ? Object.fromEntries(Object.entries(v.months).filter(([, x]) => typeof x === "boolean")) : {},
    };
  } catch {
    return DEFAULT_FOLD;
  }
}

export interface MonthGroup<T> {
  key: string;
  days: ListGroup<T>[];
  count: number;
}

export function groupByMonth<T>(groups: readonly ListGroup<T>[]): MonthGroup<T>[] {
  const months: MonthGroup<T>[] = [];
  for (const g of groups) {
    if (g.day === null) continue;
    const key = g.day.slice(0, 7);
    const last = months[months.length - 1];
    if (last?.key === key) {
      last.days.push(g);
      last.count += g.items.length;
    } else months.push({ key, days: [g], count: g.items.length });
  }
  return months;
}

export function monthIsOpen(fold: SidebarFold, key: string, now: Date = new Date()): boolean {
  if (key in fold.months) return fold.months[key];
  const prev = new Date(now.getFullYear(), now.getMonth() - 1, 1);
  return key >= `${prev.getFullYear()}-${String(prev.getMonth() + 1).padStart(2, "0")}`;
}
