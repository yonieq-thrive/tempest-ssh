import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, blank, localPaths, vault, remotePaths, score, size, type Key, type Prompt, type Server, type TempestEvent, type Transfer } from "./api";
import { ExportDialog, ImportDialog } from "./Backup";
import { PromptDialog, ServerForm, SettingsDialog } from "./Dialogs";
import Files from "./Files";
import { ApplyDialog, KeyDialog, KeychainPage } from "./Keychain";
import { loadSettings, storeSettings } from "./settings";
import { Arrived } from "./Slime";
import { Connecting, Ended, readEnding, type Closed } from "./Status";
import Terminal from "./Terminal";
import { Icon, IconButton, Modal } from "./ui";

interface Tab { key: string; session: string; server: Server; state: "connecting" | "ready" | "closed"; files: boolean; closed?: Closed; since?: number; fixKey?: string }
interface Question { title: string; text?: string; label?: string; value?: string; ok: string; done: (v: string | null) => void }

export default function App() {
  const [servers, setServers] = useState<Server[]>([]);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState("");
  const [query, setQuery] = useState("");
  const [folded, setFolded] = useState<Set<string>>(new Set());
  const [editing, setEditing] = useState<Server | null>(null);
  const [settings, setSettings] = useState(loadSettings);
  const [setting, setSetting] = useState(false);
  const [backup, setBackup] = useState<"export" | "import" | null>(null);
  const [keys, setKeys] = useState<Key[]>([]);
  const [keychain, setKeychain] = useState(false);
  const [keyForm, setKeyForm] = useState<Key | "new" | null>(null);
  const [applying, setApplying] = useState<Key | null>(null);
  const [slim, setSlim] = useState(() => localStorage.getItem("slim") === "1");
  const [palette, setPalette] = useState(false);
  const [prompts, setPrompts] = useState<Prompt[]>([]);
  const [question, setQuestion] = useState<Question | null>(null);
  const [transfers, setTransfers] = useState<Transfer[]>([]);
  const [notice, setNotice] = useState("");
  // ssh yang tidak bisa dipakai (misalnya OpenSSH Windows terlalu lama) ditampilkan terus sampai aplikasi dibuka ulang.
  const [sshProblem, setSshProblem] = useState<string | null>(null);
  const screens = useRef(new Map<string, () => string>());
  const unsaved = useRef(new Map<string, Map<string, string>>());
  const tabsRef = useRef(tabs); tabsRef.current = tabs;
  const canceled = useRef(new Set<string>());

  const reload = useCallback(() => Promise.all([api.servers().then(setServers), api.keys().then(setKeys)]).catch(e => setNotice(String(e))), []);
  useEffect(() => { if (!notice) return; const t = setTimeout(() => setNotice(""), 12000); return () => clearTimeout(t); }, [notice]);
  useEffect(() => localStorage.setItem("slim", slim ? "1" : "0"), [slim]);
  const patchTab = (session: string, p: Partial<Tab>) => setTabs(t => t.map(x => x.session === session ? { ...x, ...p } : x));

  useEffect(() => {
    reload();
    api.checkSsh().then(setSshProblem).catch(() => {});
    const un = listen<TempestEvent>("tempest", ({ payload: e }) => {
      if (e.type === "prompt") setPrompts(p => [...p, e]);
      else if (e.type === "transfer") setTransfers(t => t.map(x => x.id === e.id ? e : x));
      else {
        setPrompts(p => p.filter(x => x.session !== e.session));
        const pw = unsaved.current.get(e.session); unsaved.current.delete(e.session);
        if (e.type === "ready") {
          patchTab(e.session, { state: "ready", since: Date.now() }); reload();
          pw?.forEach((v, id) => api.savePassword(id, v).catch(x => setNotice(String(x))));
        } else {
          const since = tabsRef.current.find(t => t.session === e.session)?.since;
          patchTab(e.session, { state: "closed", closed: readEnding(screens.current.get(e.session)?.() ?? "", e.connected, e.code, since) });
        }
      }
    });
    return () => { un.then(f => f()); };
  }, []);

  const show = useCallback((key: string) => { setActive(key); setKeychain(false); }, []);
  const connect = useCallback((s: Server, fresh = false) => {
    setPalette(false);
    const old = tabsRef.current.find(t => t.server.id === s.id);
    if (old && !fresh) return show(old.key);
    const id = crypto.randomUUID();
    setTabs(t => [...t, { key: id, session: id, server: s, state: "connecting", files: false }]);
    show(id);
  }, []);
  const reconnect = (t: Tab) => setTabs(all => all.map(x => x.key === t.key ? { ...x, session: crypto.randomUUID(), server: servers.find(s => s.id === t.server.id) ?? t.server, state: "connecting", closed: undefined, since: undefined, fixKey: undefined } : x));
  const closeTab = useCallback((key: string) => {
    const all = tabsRef.current, i = all.findIndex(t => t.key === key);
    setTabs(all.filter(t => t.key !== key));
    setActive(a => a === key ? (all[i + 1] ?? all[i - 1])?.key ?? "" : a);
  }, []);

  const confirm = useCallback((title: string, text: string, ok: string) => new Promise<boolean>(r => setQuestion({ title, text, ok, done: v => r(v !== null) })), []);
  const ask = useCallback((title: string, label: string, value: string) => new Promise<string | null>(r => setQuestion({ title, label, value, ok: "Simpan", done: r })), []);

  const send = useCallback(async (session: string, upload: boolean, from: string[], toDir: string) => {
    const jobs = from.map(f => ({ f, id: crypto.randomUUID() }));
    setTransfers(t => [...jobs.map(j => ({ id: j.id, session, upload, name: (upload ? localPaths : remotePaths).base(j.f), done: 0, total: 0, state: "queued" as const, error: "" })), ...t]);
    for (const j of jobs) {
      if (canceled.current.delete(j.id)) continue;
      await api.transfer(j.id, session, upload, j.f, toDir).catch(e => setTransfers(t => t.map(x => x.id === j.id ? { ...x, state: "failed", error: String(e) } : x)));
    }
  }, []);
  const cancel = (t: Transfer) => {
    if (t.state === "queued") { canceled.current.add(t.id); setTransfers(a => a.map(x => x.id === t.id ? { ...x, state: "canceled" } : x)); } else api.cancelTransfer(t.id);
  };

  const addServer = () => setEditing({ ...blank, user: settings.defaultUser, port: settings.defaultPort });
  const remove = async (s: Server) => {
    if (!await confirm("Hapus dari daftar?", `${s.name} (${s.user}@${s.host})\n\nPassword yang tersimpan ikut dihapus. Servernya sendiri tidak terpengaruh.`, "Hapus")) return;
    await api.remove(s.id).catch(e => setNotice(String(e))); setEditing(null); reload();
  };

  const deleteKey = async (k: Key) => {
    const n = servers.filter(s => s.keyId === k.id).length;
    if (!await confirm("Hapus key ini?", `${k.name} (${k.kind})\n\n${n ? `${n} server yang memakainya kembali login pakai password. ` : ""}Private key-nya dihapus permanen dari ${vault}, jadi pastikan ada salinannya kalau masih dibutuhkan.`, "Hapus")) return;
    await api.deleteKey(k.id).catch(e => setNotice(String(e))); reload();
  };

  const current = keychain ? undefined : tabs.find(t => t.key === active);
  // Kalau panel File terbuka, drop ditangani oleh panel itu sendiri.
  const dropHint = current && !current.files ? current.state === "ready" : false;
  useEffect(() => {
    if (!dropHint) return;
    const un = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === "drop") { toggleFiles(active); setNotice("Panel File sudah dibuka. Jatuhkan lagi filenya ke folder tujuan di panel server."); }
    });
    return () => { un.then(f => f()); };
  }, [dropHint, active]);

  const toggleFiles = (key: string) => setTabs(t => t.map(x => x.key === key && x.state === "ready" ? { ...x, files: !x.files } : x));
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const k = e.key.toLowerCase(), inTerm = (e.target as Element).closest?.(".term");
      if (!e.ctrlKey || document.querySelector("dialog[open]")) return;
      // Ctrl+K biasa dibiarkan di terminal, karena dipakai bash dan nano.
      if (k === "k" && (e.shiftKey || !inTerm)) setPalette(true);
      else if (e.shiftKey && k === "b") setSlim(v => !v);
      else if (e.shiftKey && k === "w" && current) closeTab(active);
      else if (e.shiftKey && k === "f" && current) toggleFiles(active);
      else if (k === "tab" && tabsRef.current.length) {
        const t = tabsRef.current, i = t.findIndex(x => x.key === active);
        show(t[(i + (e.shiftKey ? t.length - 1 : 1)) % t.length].key);
      } else return;
      e.preventDefault();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [active, closeTab, current]);

  const groups = useMemo(() => {
    const m = new Map<string, Server[]>();
    const hit = servers.filter(s => score(s, query) >= 0).sort((a, b) => a.name.localeCompare(b.name));
    const fav = hit.filter(s => s.favorite);
    if (fav.length) m.set("Favorit", fav);
    for (const s of [...hit].sort((a, b) => (a.group || "\uffff").localeCompare(b.group || "\uffff"))) { const g = s.group || "Tanpa grup"; m.set(g, [...(m.get(g) ?? []), s]); }
    return [...m];
  }, [servers, query]);
  const live = new Set(tabs.filter(t => t.state === "ready").map(t => t.server.id));
  const prompt = prompts[0];

  return (
    <div className={"app" + (slim ? " slim" : "")}>
      {slim ? <aside className="rail">
        <IconButton n="sidebar" label="Lebarkan sidebar (Ctrl+Shift+B)" onClick={() => setSlim(false)} />
        <IconButton n="search" label="Cari server (Ctrl+Shift+K)" onClick={() => setPalette(true)} />
        <IconButton n="key" label="Keychain" on={keychain} onClick={() => setKeychain(true)} />
        <nav>
          {[...servers].sort((a, b) => Number(b.favorite) - Number(a.favorite) || (a.group || "\uffff").localeCompare(b.group || "\uffff") || a.name.localeCompare(b.name)).map(s => (
            <button key={s.id} className={"mini" + (current?.server.id === s.id ? " current" : "") + (s.production ? " prod" : "")} aria-label={s.name} title={`${s.name}\n${s.user}@${s.host}${s.group ? "\n" + s.group : ""}`} onClick={e => connect(s, e.ctrlKey)}>
              {initials(s.name)}{live.has(s.id) && <i className="dot live" />}
            </button>
          ))}
        </nav>
        {(notice || sshProblem) && <IconButton n="alert" on label={sshProblem ?? notice} onClick={() => setSlim(false)} />}
        <IconButton n="plus" label="Tambah server" onClick={addServer} />
        <IconButton n="settings" label="Setting" onClick={() => setSetting(true)} />
      </aside> : <aside>
        <div className="find"><Icon n="search" /><input value={query} placeholder="Cari server" aria-label="Cari server" onChange={e => setQuery(e.target.value)} onKeyDown={e => { if (e.key === "Enter" && groups[0]) connect(groups[0][1][0]); if (e.key === "Escape") setQuery(""); }} /><IconButton n="sidebar" label="Ciutkan sidebar (Ctrl+Shift+B)" onClick={() => setSlim(true)} /></div>
        <button className={"menu" + (keychain ? " on" : "")} aria-pressed={keychain} onClick={() => setKeychain(true)}><Icon n="key" />Keychain{keys.length > 0 && <span>{keys.length}</span>}</button>
        <nav>
          {groups.map(([g, list]) => (
            <div key={g}>
              <button className={"group" + (folded.has(g) && !query ? "" : " open")} aria-expanded={!folded.has(g)} onClick={() => setFolded(f => { const n = new Set(f); n.has(g) ? n.delete(g) : n.add(g); return n; })}><Icon n="chev" size={12} />{g}<span>{list.length}</span></button>
              {(query || !folded.has(g)) && list.map(s => (
                <div key={s.id} role="button" tabIndex={0} className={"server" + (current?.server.id === s.id ? " current" : "")} title={[`${s.user}@${s.host}:${s.port}`, s.note, "Ctrl+klik untuk tab baru"].filter(Boolean).join("\n")}
                  onClick={e => connect(s, e.ctrlKey)} onKeyDown={e => { if (e.key === "Enter" && e.target === e.currentTarget) connect(s); }}>
                  <i className={"dot" + (live.has(s.id) ? " live" : "") + (s.production ? " prod" : "")} />
                  <span className="who"><b>{s.name}</b><small>{s.user}@{s.host}</small></span>
                  <span className="acts">
                    <IconButton n="star" on={s.favorite} label={s.favorite ? "Lepas dari favorit" : "Jadikan favorit"} onClick={() => api.save([{ server: { ...s, favorite: !s.favorite }, password: null }]).then(reload)} />
                    <IconButton n="edit" label="Ubah" onClick={() => setEditing(s)} />
                  </span>
                </div>
              ))}
            </div>
          ))}
          {query && !groups.length && <p className="hint">Tidak ada server yang cocok</p>}
        </nav>
        {sshProblem && <div className="notice" role="alert">{sshProblem}</div>}
        {notice && <div className="notice" role="alert">{notice}<IconButton n="x" label="Tutup" onClick={() => setNotice("")} /></div>}
        <div className="foot"><button onClick={addServer}><Icon n="plus" />Server</button><button onClick={() => setSetting(true)}><Icon n="settings" />Setting</button></div>
      </aside>}

      <main className={current?.server.production ? "production" : ""}>
        {tabs.length > 0 && <div className="tabs" role="tablist">
          {tabs.map(t => (
            <div key={t.key} role="tab" aria-selected={t === current} className={"tab" + (t === current ? " on" : "") + (t.server.production ? " prod" : "")} onClick={() => show(t.key)} onAuxClick={e => { if (e.button === 1) closeTab(t.key); }}>
              <i className={"dot " + (t.state === "ready" ? "live" : t.state)} />{t.server.name}{t.server.production && <em className="prod">PROD</em>}<IconButton n="x" label="Tutup tab" onClick={() => closeTab(t.key)} />
            </div>
          ))}
          <IconButton n="plus" label="Cari server (Ctrl+Shift+K)" onClick={() => setPalette(true)} />
          <span className="grow" />
          {current && <button className={"filesbtn" + (current.files ? " on" : "")} disabled={current.state !== "ready"} title="Ctrl+Shift+F" onClick={() => toggleFiles(current.key)}><Icon n="files" />File</button>}
        </div>}

        {tabs.map(t => (
          <div key={t.key} className="view" hidden={t !== current}>
            <div className="screen">
              <Terminal key={t.session} session={t.session} serverId={t.server.id} active={t === current} screens={screens.current} settings={settings}
                onError={e => { const k = /KEY_PERMISSION:(.*)/.exec(e)?.[1]; patchTab(t.session, { state: "closed", fixKey: k, closed: { kind: k ? "denied" : "failed", text: k ? `File key ${k} bisa dibaca user lain, jadi SSH akan menolaknya.` : e } }); }} />
              {t.state === "connecting" && <Connecting key={t.session} server={t.server} waiting={prompt?.session === t.session} onCancel={() => closeTab(t.key)} />}
              {t.state === "ready" && <Arrived key={"in" + t.session} />}
              {t.state === "closed" && t.closed && <Ended key={t.session} server={t.server} closed={t.closed} fix={!!t.fixKey} onReconnect={() => reconnect(t)} onClose={() => closeTab(t.key)} onEdit={() => setEditing(servers.find(s => s.id === t.server.id) ?? null)}
                onFix={() => api.fixKey(t.fixKey!).then(() => reconnect(t)).catch(e => patchTab(t.session, { closed: { kind: "failed", text: String(e) } }))} />}
            </div>
            {t.files && t.state === "ready" && <Files showHidden={settings.showHidden} session={t.session} serverName={t.server.name} production={t.server.production} active={t === current} confirm={confirm} ask={ask} send={(u, f, d) => send(t.session, u, f, d)} />}
          </div>
        ))}

        {keychain && <KeychainPage keys={keys} servers={servers} onAdd={() => setKeyForm("new")} onApply={setApplying} onEdit={setKeyForm} onDelete={deleteKey} onNotice={setNotice} onClose={() => setKeychain(false)} />}
        {!keychain && !tabs.length && <div className="empty">
          <h1>{servers.length ? "Mau masuk ke server mana?" : "Belum ada server"}</h1>
          {sshProblem && <p className="problem" role="alert">{sshProblem}</p>}
          <p>{servers.length ? "Pilih di samping, atau tekan Ctrl+K lalu ketik namanya." : "Tambahkan server pertama lewat form, atau tempel perintah ssh-nya."}</p>
          <div>{servers.length ? <button className="primary" onClick={() => setPalette(true)}><Icon n="search" />Cari server</button> : <button className="primary" onClick={addServer}><Icon n="plus" />Tambah server</button>}</div>
        </div>}

        {transfers.length > 0 && <div className="transfers" aria-label="Transfer file">
          {transfers.slice(0, 30).map(t => (
            <div key={t.id} className={"transfer " + t.state}>
              <Icon n={t.upload ? "up" : "down"} /><span className="name" title={t.error || t.name}>{t.name}</span>
              <progress max={t.total || 1} value={t.state === "done" ? t.total || 1 : t.done} />
              <span className="dim">{t.state === "running" ? `${size(t.done)} / ${size(t.total)}` : t.state === "queued" ? "Antre" : t.state === "done" ? `Selesai, ${size(t.total)}` : t.state === "canceled" ? "Dibatalkan" : t.error}</span>
              {(t.state === "running" || t.state === "queued") && <IconButton n="x" label="Batalkan" onClick={() => cancel(t)} />}
            </div>
          ))}
          {transfers.every(t => t.state !== "running" && t.state !== "queued") && <button className="clear" onClick={() => setTransfers([])}>Bersihkan</button>}
        </div>}
      </main>

      {palette && <Palette servers={servers} onClose={() => setPalette(false)} onPick={connect} />}
      {editing && <ServerForm key={editing.id} initial={editing} servers={servers} keys={keys} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); reload(); }} onDelete={remove} />}
      {keyForm && <KeyDialog initial={keyForm === "new" ? undefined : keyForm} onClose={() => setKeyForm(null)} onSaved={k => { setKeyForm(null); if (k) setApplying(k); reload(); }} />}
      {applying && <ApplyDialog key={applying.id} target={applying} keys={keys} servers={servers} onClose={() => setApplying(null)} onSaved={n => { setApplying(null); setNotice(n ? `Key dipakai di ${n} server. Berlaku saat konek berikutnya.` : "Key ini tidak dipakai server mana pun."); reload(); }} />}
      {setting && <SettingsDialog initial={settings} onClose={() => setSetting(false)} onSave={s => { storeSettings(s); setSettings(s); setSetting(false); }} onBackup={k => { setSetting(false); setBackup(k); }} />}
      {backup === "export" && <ExportDialog settings={settings} onClose={() => setBackup(null)} />}
      {backup === "import" && <ImportDialog settings={settings} onClose={() => setBackup(null)} onDone={s => { if (s) { storeSettings(s); setSettings(s); } reload(); }} />}
      {prompt && <PromptDialog key={prompt.id} prompt={prompt} server={tabs.find(t => t.session === prompt.session)?.server} onAnswer={(v, save) => {
        const s = tabs.find(t => t.session === prompt.session)?.server;
        if (s && (prompt.kind === "password" || prompt.kind === "passphrase")) {
          const id = prompt.kind === "password" ? s.id : s.keyId ? `key:${s.keyId}:passphrase` : `${s.id}:passphrase`;
          const m = unsaved.current.get(prompt.session) ?? new Map<string, string>();
          if (save && v !== null) m.set(id, v); else m.delete(id);
          unsaved.current.set(prompt.session, m);
        }
        setPrompts(p => p.slice(1)); api.answer(prompt.id, v);
      }} />}
      {question && <Ask q={question} onDone={v => { setQuestion(null); question.done(v); }} />}
    </div>
  );
}

const initials = (name: string) => { const w = name.split(/[\s._-]+/).filter(Boolean); return ((w[0]?.[0] ?? "?") + (w.length > 1 ? w[w.length - 1][0] : w[0]?.[1] ?? "")).toUpperCase(); };

function Ask({ q, onDone }: { q: Question; onDone: (v: string | null) => void }) {
  const [v, setV] = useState(q.value ?? "");
  const bad = q.label !== undefined && (!v.trim() || v.includes("/"));
  return (
    <Modal title={q.title} onClose={() => onDone(null)} onSubmit={() => !bad && onDone(v.trim())} footer={<><span className="grow" /><button type="button" autoFocus={!q.label} onClick={() => onDone(null)}>Batal</button><button className={q.label ? "primary" : "danger"} disabled={bad}>{q.ok}</button></>}>
      {q.text && <p className="pre">{q.text}</p>}
      {q.label && <label>{q.label}<input autoFocus value={v} onChange={e => setV(e.target.value)} /></label>}
    </Modal>
  );
}

function Palette({ servers, onClose, onPick }: { servers: Server[]; onClose: () => void; onPick: (s: Server, fresh?: boolean) => void }) {
  const [q, setQ] = useState("");
  const [at, setAt] = useState(0);
  const hits = useMemo(() => servers.map(s => ({ s, n: score(s, q) })).filter(x => x.n >= 0).sort((a, b) => b.n - a.n || b.s.lastUsed - a.s.lastUsed || a.s.name.localeCompare(b.s.name)).slice(0, 9).map(x => x.s), [servers, q]);
  return (
    <div className="shade" onPointerDown={e => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="palette" role="dialog" aria-label="Cari server">
        <input autoFocus value={q} placeholder="Ketik nama, grup, IP, atau label" onChange={e => { setQ(e.target.value); setAt(0); }} onKeyDown={e => {
          if (e.key === "Escape") onClose();
          else if (e.key === "ArrowDown") setAt(a => Math.min(a + 1, hits.length - 1));
          else if (e.key === "ArrowUp") setAt(a => Math.max(a - 1, 0));
          else if (e.key === "Enter" && hits[at]) onPick(hits[at], e.ctrlKey);
          else return;
          e.preventDefault(); e.stopPropagation();
        }} />
        {hits.map((s, i) => <button key={s.id} className={i === at ? "on" : ""} onPointerMove={() => setAt(i)} onClick={e => onPick(s, e.ctrlKey)}><i className={"dot" + (s.production ? " prod" : "")} /><b>{s.name}</b>{s.production && <em className="prod">PROD</em>}<small>{s.user}@{s.host}</small><span>{s.group}</span></button>)}
        {!hits.length && <p className="hint">Tidak ada server yang cocok</p>}
      </div>
    </div>
  );
}
