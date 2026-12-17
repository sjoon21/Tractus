import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { Notify } from "./App";
import { api, errDetail, errText, type MeetingInfo } from "./api";
import { editQueue } from "./editQueue";
import { t } from "./i18n";
import {
  applyMeta,
  buildFolderTree,
  collectTags,
  defaultOrder,
  DEFAULT_SORT,
  folderPath,
  foldKey,
  metaOf,
  NO_FILTER,
  readSortPrefs,
  type Folder,
  type MetaPatch,
  type NoteFilter,
  type NoteMeta,
  type SortKey,
  type SortOrder,
  type TagCount,
  type TreeNode,
} from "./organize";
import { EDIT_BLOCKED } from "./remove";

export interface OrganizeValue {
  folders: Folder[];
  tree: TreeNode[];
  tags: TagCount[];
  filter: NoteFilter;
  toggleTag: (tag: string) => void;
  selectFolder: (id: string | "none" | null) => void;
  clearFilters: () => void;
  sort: SortKey;
  order: SortOrder;
  setSort: (k: SortKey) => void;
  toggleOrder: () => void;
  metaOf: (id: string) => NoteMeta;
  setFavorite: (id: string, on: boolean) => Promise<boolean>;
  setTags: (id: string, tags: string[]) => Promise<boolean>;
  moveNote: (id: string, folder: string | null) => Promise<boolean>;
  createFolder: (name: string, parent: string | null) => Promise<Folder | null>;
  renameFolder: (id: string, name: string) => Promise<boolean>;
  moveFolder: (id: string, parent: string | null) => Promise<boolean>;
  deleteFolder: (id: string) => Promise<boolean>;
  tagFocus: { id: string; nonce: number } | null;
  requestTagFocus: (id: string) => void;
}

export const OrganizeContext = createContext<OrganizeValue | null>(null);

export function useOrganize(): OrganizeValue {
  const v = useContext(OrganizeContext);
  if (!v) throw new Error("OrganizeContext is missing");
  return v;
}

interface Args {
  meetings: MeetingInfo[];
  setMeetings: Dispatch<SetStateAction<MeetingInfo[]>>;
  folders: Folder[];
  setFolders: Dispatch<SetStateAction<Folder[]>>;
  refresh: () => Promise<void>;
  notify: Notify;
}

export function useOrganizeState({ meetings, setMeetings, folders, setFolders, refresh, notify }: Args): OrganizeValue {
  const [filter, setFilter] = useState<NoteFilter>(NO_FILTER);
  const [prefs, setPrefs] = useState<{ sort: SortKey; order: SortOrder }>(DEFAULT_SORT);
  const [tagFocus, setTagFocus] = useState<{ id: string; nonce: number } | null>(null);
  const meetingsRef = useRef(meetings);
  meetingsRef.current = meetings;
  const foldersRef = useRef(folders);
  foldersRef.current = folders;

  useEffect(() => {
    api.getSettings().then(
      (s) => setPrefs(readSortPrefs(s)),
      () => {},
    );
  }, []);
  const savePrefs = useCallback(
    (next: { sort: SortKey; order: SortOrder }) => {
      setPrefs(next);
      api.setListPrefs(next.sort, next.order).catch((e) => notify({ text: t("목록 순서를 저장하지 못했습니다: {error}", { error: errText(e) }), detail: errDetail(e), error: true }));
    },
    [notify],
  );
  const setSort = useCallback((k: SortKey) => savePrefs({ sort: k, order: defaultOrder(k) }), [savePrefs]);
  const toggleOrder = useCallback(() => savePrefs({ sort: prefs.sort, order: prefs.order === "asc" ? "desc" : "asc" }), [savePrefs, prefs]);

  const tree = useMemo(() => buildFolderTree(folders, meetings), [folders, meetings]);
  const tags = useMemo(() => collectTags(meetings), [meetings]);

  useEffect(() => {
    setFilter((f) => {
      const ids = new Set(folders.map((x) => x.id));
      const have = new Set(tags.map((t) => foldKey(t.tag)));
      const folder = f.folder && f.folder !== "none" && !ids.has(f.folder) ? null : f.folder;
      const keep = f.tags.filter((t) => have.has(foldKey(t)));
      return folder === f.folder && keep.length === f.tags.length ? f : { ...f, folder, tags: keep };
    });
  }, [folders, tags]);

  const toggleTag = useCallback(
    (tag: string) =>
      setFilter((f) => (f.tags.some((t) => foldKey(t) === foldKey(tag)) ? { ...f, tags: f.tags.filter((t) => foldKey(t) !== foldKey(tag)) } : { ...f, tags: [...f.tags, tag] })),
    [],
  );
  const selectFolder = useCallback((folder: string | "none" | null) => setFilter((f) => ({ ...f, folder: f.folder === folder ? null : folder })), []);
  const clearFilters = useCallback(() => setFilter(NO_FILTER), []);

  const patchNote = useCallback(
    async (id: string, patch: MetaPatch): Promise<boolean> => {
      if (editQueue.isBlocked(id)) {
        notify({ text: EDIT_BLOCKED, error: true });
        return false;
      }
      const before = metaOf(meetingsRef.current.find((m) => m.id === id));
      setMeetings((ms) => applyMeta(ms, id, patch));
      try {
        const stored = await editQueue.run(id, () => api.noteMeta(id, patch));
        if (stored === undefined) throw new Error(EDIT_BLOCKED);
        setMeetings((ms) => applyMeta(ms, id, stored));
        return true;
      } catch (e) {
        const undo = Object.fromEntries(Object.keys(patch).map((k) => [k, before[k as keyof NoteMeta]])) as MetaPatch;
        setMeetings((ms) => applyMeta(ms, id, undo));
        notify({ text: errText(e), detail: errDetail(e), error: true });
        return false;
      }
    },
    [setMeetings, notify],
  );
  const setFavorite = useCallback((id: string, favorite: boolean) => patchNote(id, { favorite }), [patchNote]);
  const setTags = useCallback((id: string, next: string[]) => patchNote(id, { tags: next }), [patchNote]);
  const moveNote = useCallback(
    async (id: string, folder: string | null) => {
      const ok = await patchNote(id, { folder });
      if (ok) {
        const title = meetingsRef.current.find((m) => m.id === id)?.title || t("제목 없음");
        notify({ text: folder ? t("‘{title}’ 노트를 ‘{folder}’ 폴더로 옮겼습니다", { title, folder: folderPath(foldersRef.current, folder) }) : t("‘{title}’ 노트를 폴더에서 뺐습니다", { title }) });
      }
      return ok;
    },
    [patchNote, notify],
  );

  const folderOp = useCallback(
    async (op: () => Promise<Folder[]>): Promise<Folder[] | null> => {
      try {
        const next = await op();
        setFolders(next);
        return next;
      } catch (e) {
        notify({ text: errText(e), detail: errDetail(e), error: true });
        return null;
      }
    },
    [setFolders, notify],
  );
  const createFolder = useCallback(
    async (name: string, parent: string | null) => {
      const before = new Set(foldersRef.current.map((f) => f.id));
      const next = await folderOp(() => api.foldersCreate(name, parent));
      return next?.find((f) => !before.has(f.id)) ?? null;
    },
    [folderOp],
  );
  const renameFolder = useCallback(async (id: string, name: string) => (await folderOp(() => api.foldersRename(id, name))) !== null, [folderOp]);
  const moveFolder = useCallback(async (id: string, parent: string | null) => (await folderOp(() => api.foldersMove(id, parent))) !== null, [folderOp]);
  const deleteFolder = useCallback(
    async (id: string) => {
      const next = await folderOp(() => api.foldersDelete(id));
      if (next) await refresh();
      return next !== null;
    },
    [folderOp, refresh],
  );
  const requestTagFocus = useCallback((id: string) => setTagFocus({ id, nonce: Date.now() }), []);

  const metaById = useCallback((id: string) => metaOf(meetingsRef.current.find((m) => m.id === id)), []);

  return useMemo(
    () => ({
      folders, tree, tags, filter, toggleTag, selectFolder, clearFilters,
      sort: prefs.sort, order: prefs.order, setSort, toggleOrder,
      metaOf: metaById, setFavorite, setTags, moveNote, createFolder, renameFolder, moveFolder, deleteFolder, tagFocus, requestTagFocus,
    }),
    [folders, tree, tags, filter, toggleTag, selectFolder, clearFilters, prefs, setSort, toggleOrder, metaById, setFavorite, setTags, moveNote, createFolder, renameFolder, moveFolder, deleteFolder, tagFocus, requestTagFocus],
  );
}
