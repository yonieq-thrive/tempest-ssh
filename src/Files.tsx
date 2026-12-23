import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, localPaths, remotePaths, size, windows, type Entry, type Paths } from "./api";
import { Icon, IconButton, type IconName } from "./ui";

type Side = "local" | "remote";
const paths = (side: Side): Paths => side === "local" ? localPaths : remotePaths;
interface PaneState { path: string; items: Entry[]; error: string; loading: boolean; picked: Set<string> }
const empty: PaneState = { path: "", items: [], error: "", loading: true, picked: new Set() };

export interface FilesProps {
  showHidden: boolean; session: string; serverName: string; production: boolean; active: boolean;
  /** Mengirim berkas satu per satu; selesai setelah semuanya beres. */
  send: (upload: boolean, from: string[], toDir: string) => Promise<void>;
  confirm: (title: string, text: string, ok: string) => Promise<boolean>;
  ask: (title: string, label: string, value: string) => Promise<string | null>;
}

const when = (t: number) => t ? new Date(t * 1000).toLocaleString("id-ID", { day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" }) : "";

export default function Files({ showHidden, session, serverName, production, active, send, confirm, ask }: FilesProps) {
  const [panes, setPanes] = useState<Record<Side, PaneState>>({ local: empty, remote: empty });
  const [drop, setDrop] = useState<{ side: Side; folder: string | null } | null>(null);
  const [ghost, setGhost] = useState<{ x: number; y: number; text: string } | null>(null);
  const state = useRef(panes); state.current = panes;
  const turn = useRef({ local: 0, remote: 0 });

  const shown = (items: Entry[]) => showHidden ? items : items.filter(i => !i.hidden);
  // Yang tidak terlihat tidak boleh ikut terpilih, supaya tidak terhapus tanpa sadar.
  useEffect(() => { if (!showHidden) setPanes(s => ({ local: { ...s.local, picked: new Set() }, remote: { ...s.remote, picked: new Set() } })); }, [showHidden]);
  const patch = (side: Side, p: Partial<PaneState>) => setPanes(s => ({ ...s, [side]: { ...s[side], ...p } }));
  const list = (side: Side, path: string) => side === "local" ? api.listLocal(path) : api.listRemote(session, path);
  const go = useCallback(async (side: Side, path: string) => {
    const n = ++turn.current[side];
    patch(side, { loading: true, error: "" });
    try {
      const items = await list(side, path);
      if (n === turn.current[side]) patch(side, { path, items, loading: false, picked: new Set() });
    } catch (e) { if (n === turn.current[side]) patch(side, { loading: false, error: String(e) }); }
  }, [session]);

  useEffect(() => {
    api.localHome().then(h => go("local", h));
    api.remoteHome(session).then(h => go("remote", h)).catch(e => patch("remote", { loading: false, error: String(e) }));
  }, [session]);

  const move = useCallback(async (to: Side, from: string[], folder: string | null) => {
    const target = state.current[to];
    if (!target.path || !from.length) return;
    const dir = folder ? paths(to).join(target.path, folder) : target.path;
    try {
      const there = folder ? await list(to, dir) : target.items;
      // Windows tidak membedakan huruf besar-kecil, jadi "A.txt" menimpa "a.txt".
      const same = from.map(paths(to === "remote" ? "local" : "remote").base).filter(n => there.some(e => to === "local" && windows ? e.name.toLowerCase() === n.toLowerCase() : e.name === n));
      if (same.length && !await confirm("Timpa file yang sudah ada?", `${to === "remote" ? serverName : "Laptop"}: ${dir}\n\n${same.slice(0, 8).join("\n")}${same.length > 8 ? `\n…dan ${same.length - 8} lainnya` : ""}`, "Timpa")) return;
      await send(to === "remote", from, dir);
    } catch (e) { patch(to, { error: String(e) }); return; }
    if (state.current[to].path === target.path) go(to, target.path);
  }, [send, confirm, go, serverName]);

  const locate = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y);
    const side = el?.closest<HTMLElement>("[data-side]")?.dataset.side as Side | undefined;
    return side ? { side, folder: el!.closest<HTMLElement>("[data-folder]")?.dataset.folder ?? null } : null;
  };

  // Berkas yang dijatuhkan dari file manager (Dolphin, Windows Explorer).
  useEffect(() => {
    if (!active) return;
    const un = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "leave") return setDrop(null);
      const at = locate(p.position.x / devicePixelRatio, p.position.y / devicePixelRatio);
      const hit = at?.side === "remote" ? at : null;
      if (p.type === "drop") { setDrop(null); if (hit) move("remote", p.paths, hit.folder); } else setDrop(hit);
    });
    return () => { un.then(f => f()); };
  }, [active, move]);

  // Seret antar panel. Memakai pointer karena drag HTML5 bentrok dengan drop dari luar jendela.
  const startDrag = (side: Side, name: string, e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const { path, picked } = state.current[side];
    if (!path) return; // daftar drive
    const names = picked.has(name) ? [...picked] : [name];
    const x0 = e.clientX, y0 = e.clientY; let on = false;
    const hit = (ev: PointerEvent) => { const a = locate(ev.clientX, ev.clientY); return a && a.side !== side ? a : null; };
    const onMove = (ev: PointerEvent) => {
      if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 6) return;
      on = true;
      setGhost({ x: ev.clientX, y: ev.clientY, text: names.length > 1 ? `${names.length} item` : names[0] });
      setDrop(hit(ev));
    };
    const stop = () => {
      removeEventListener("pointermove", onMove); removeEventListener("pointerup", onUp); removeEventListener("keydown", onKey); removeEventListener("pointercancel", stop);
      setGhost(null); setDrop(null);
    };
    const onUp = (ev: PointerEvent) => { const a = on ? hit(ev) : null; stop(); if (a) move(a.side, names.map(n => paths(side).join(path, n)), a.folder); };
    const onKey = (ev: KeyboardEvent) => { if (ev.key === "Escape") stop(); };
    addEventListener("pointermove", onMove); addEventListener("pointerup", onUp); addEventListener("keydown", onKey); addEventListener("pointercancel", stop);
  };

  const pick = (side: Side, name: string, e: React.MouseEvent) => {
    const { picked } = state.current[side], items = shown(state.current[side].items);
    let next = new Set([name]);
    if (e.ctrlKey) { next = new Set(picked); next.has(name) ? next.delete(name) : next.add(name); }
    else if (e.shiftKey && picked.size) {
      const at = (n: string) => items.findIndex(i => i.name === n);
      const [a, b] = [at([...picked][0]), at(name)].sort((p, q) => p - q);
      next = new Set(items.slice(a, b + 1).map(i => i.name));
    }
    patch(side, { picked: next });
  };

  const guard = async (f: () => Promise<void>) => { try { await f(); go("remote", state.current.remote.path); } catch (e) { patch("remote", { error: String(e) }); } };
  const remotePath = (n: string) => remotePaths.join(state.current.remote.path, n);
  const mkdir = async () => { const n = await ask("Folder baru", "Nama folder", ""); if (n) guard(() => api.mkdir(session, remotePath(n))); };
  const rename = async () => { const [o] = panes.remote.picked; const n = await ask("Ganti nama", "Nama baru", o); if (n && n !== o) guard(() => api.rename(session, remotePath(o), remotePath(n))); };
  const remove = async () => {
    const names = [...panes.remote.picked];
    if (await confirm(production ? "Hapus dari server PRODUCTION?" : "Hapus dari server?", `${serverName}: ${panes.remote.path}\n\n${names.slice(0, 8).join("\n")}${names.length > 8 ? `\n…dan ${names.length - 8} lainnya` : ""}\n\nFolder dihapus beserta isinya dan tidak bisa dikembalikan.`, "Hapus"))
      guard(async () => { for (const n of names) await api.deleteRemote(session, remotePath(n)); });
  };

  const pane = (side: Side) => {
    const p = panes[side], other: Side = side === "local" ? "remote" : "local", over = drop?.side === side, P = paths(side);
    return (
      <section className={"pane" + (over && !drop!.folder ? " over" : "")} data-side={side} aria-label={side === "local" ? "File di laptop" : "File di server"}>
        <header>
          <b>{side === "local" ? "Laptop" : serverName}</b>
          <IconButton n="up" label="Naik satu folder" disabled={p.path === P.root || !p.path} onClick={() => go(side, P.parent(p.path))} />
          <input key={p.path} defaultValue={p.path} aria-label="Lokasi folder" placeholder={P.root ? undefined : "Semua drive"} spellCheck={false} onKeyDown={e => { if (e.key === "Enter") go(side, e.currentTarget.value.trim() || P.root); }} />
          <IconButton n="refresh" label="Muat ulang" onClick={() => go(side, p.path)} />
          {side === "remote" && <>
            <IconButton n="plus" label="Folder baru" onClick={mkdir} />
            <IconButton n="edit" label="Ganti nama" disabled={p.picked.size !== 1} onClick={rename} />
            <IconButton n="trash" label="Hapus" disabled={!p.picked.size} onClick={remove} />
          </>}
          <button className="move" disabled={!p.picked.size || !p.path || !panes[other].path} onClick={() => move(other, [...p.picked].map(n => P.join(p.path, n)), null)}>{side === "local" ? "Unggah" : "Unduh"}</button>
        </header>
        {p.error && <div className="error" role="alert">{p.error}</div>}
        <div className={"rows" + (p.loading ? " loading" : "")} onClick={e => { if (e.target === e.currentTarget) patch(side, { picked: new Set() }); }}>
          {shown(p.items).map(i => (
            <div key={i.name} className={"row" + (p.picked.has(i.name) ? " picked" : "") + (over && drop!.folder === i.name ? " into" : "")} data-folder={i.dir ? i.name : undefined}
              onPointerDown={e => startDrag(side, i.name, e)} onClick={e => pick(side, i.name, e)} onDoubleClick={() => i.dir && go(side, P.join(p.path, i.name))}>
              <span className={i.dir ? "dir" : "dim"}><Icon n={(i.dir ? "folder" : "file") as IconName} /></span>
              <span className="name" title={i.name}>{i.name}</span>
              <span className="dim">{i.dir ? "" : size(i.size)}</span>
              <span className="dim date">{when(i.modified)}</span>
            </div>
          ))}
          {!p.loading && !p.error && !shown(p.items).length && <p className="hint">{p.items.length ? "Hanya berisi file tersembunyi" : "Folder ini kosong"}</p>}
        </div>
      </section>
    );
  };
  return <div className="files">{pane("local")}{pane("remote")}{ghost && <div className="ghost" style={{ left: ghost.x + 12, top: ghost.y + 8 }}>{ghost.text}</div>}</div>;
}
