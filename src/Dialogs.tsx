import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api, parseSsh, vault, windows, type Key, type Prompt, type Server } from "./api";
import { clean, defaults, type Settings } from "./settings";
import { Icon, Modal } from "./ui";

export function ServerForm({ initial, servers, keys, onClose, onSaved, onDelete }: { initial: Server; servers: Server[]; keys: Key[]; onClose: () => void; onSaved: () => void; onDelete: (s: Server) => void }) {
  const [s, setS] = useState(initial);
  const [password, setPassword] = useState("");
  const [tags, setTags] = useState(initial.tags.join(", "));
  const [error, setError] = useState("");
  const [useFile, setUseFile] = useState(!!initial.keyPath || !keys.length);
  const isNew = !initial.id;
  const set = (p: Partial<Server>) => setS(o => ({ ...o, ...p }));
  const groups = [...new Set(servers.map(x => x.group).filter(Boolean))].sort();

  const paste = (text: string) => { if (/^\s*ssh\s|@/.test(text)) { const p = parseSsh(text); if (p) { set(p); if (p.keyPath) setUseFile(true); return true; } } return false; };
  // Server baru di grup yang sama biasanya memakai login yang sama.
  const setGroup = (group: string) => {
    const like = isNew && s.user === initial.user ? servers.filter(x => x.group === group).at(-1) : undefined;
    set({ group, ...(like && { user: like.user, port: like.port, auth: like.auth, keyId: like.keyId, keyPath: like.keyPath, production: like.production }) });
    if (like?.auth === "key") setUseFile(!like.keyId);
  };
  const save = async () => {
    try {
      await api.save([{ server: { ...s, keyId: useFile ? "" : s.keyId, keyPath: useFile ? s.keyPath : "", name: s.name.trim() || s.host, group: s.group.trim(), host: s.host.trim(), user: s.user.trim(), tags: tags.split(",").map(t => t.trim()).filter(Boolean) }, password: password || null }]);
      onSaved();
    } catch (e) { setError(String(e)); }
  };
  const browse = async () => { const f = await open({ title: "Pilih file key" }); if (typeof f === "string") set({ keyPath: f }); };

  return (
    <Modal title={isNew ? "Tambah server" : "Ubah server"} onClose={onClose} onSubmit={save} footer={<>
      {!isNew && <button type="button" className="danger" onClick={() => onDelete(initial)}>Hapus</button>}<span className="grow" />
      <button type="button" onClick={onClose}>Batal</button><button className="primary">Simpan</button></>}>
      <label>Host atau perintah SSH
        <input autoFocus required value={s.host} placeholder="10.0.0.5 atau tempel: ssh deploy@10.0.0.5 -p 2222" onPaste={e => { if (paste(e.clipboardData.getData("text"))) e.preventDefault(); }} onChange={e => set({ host: e.target.value })} onBlur={() => paste(s.host)} /></label>
      <div className="cols">
        <label>Nama<input value={s.name} placeholder={s.host || "api-prod"} onChange={e => set({ name: e.target.value })} /></label>
        <label>Grup<input list="groups" value={s.group} placeholder="Toko Online" onChange={e => setGroup(e.target.value)} /><datalist id="groups">{groups.map(g => <option key={g} value={g} />)}</datalist></label>
      </div>
      <div className="cols">
        <label>User<input required value={s.user} onChange={e => set({ user: e.target.value })} /></label>
        <label className="short">Port<input type="number" min={1} max={65535} required value={s.port} onChange={e => set({ port: Number(e.target.value) })} /></label>
      </div>
      <div className="seg" role="radiogroup" aria-label="Cara login">
        {(["password", "key"] as const).map(a => <button type="button" role="radio" aria-checked={s.auth === a} key={a} className={s.auth === a ? "on" : ""} onClick={() => set({ auth: a })}>{a === "password" ? "Password" : "Key (.pem)"}</button>)}
      </div>
      {s.auth === "password"
        ? <label>Password<input type="password" autoComplete="off" value={password} placeholder={isNew ? "Boleh dikosongkan, nanti ditanya saat konek" : "Kosongkan kalau tidak diubah"} onChange={e => setPassword(e.target.value)} /></label>
        : <>
          {keys.length > 0 && <label>Key<select required value={useFile ? "file" : s.keyId} onChange={e => { const f = e.target.value === "file"; setUseFile(f); set({ keyId: f ? "" : e.target.value }); }}>
            <option value="" disabled>Pilih dari Keychain</option>{keys.map(k => <option key={k.id} value={k.id}>{k.name} ({k.kind})</option>)}<option value="file">File di laptop…</option></select></label>}
          {useFile && <label>File key<span className="with"><input required value={s.keyPath} placeholder={windows ? "~\\.ssh\\server.pem" : "~/.ssh/server.pem"} onChange={e => set({ keyPath: e.target.value })} /><button type="button" onClick={browse}>Pilih…</button></span></label>}</>}
      <label>Label, pisahkan dengan koma<input value={tags} placeholder="database, staging" onChange={e => setTags(e.target.value)} /></label>
      <label>Catatan<textarea rows={2} value={s.note} placeholder="Lokasi log, cara restart service, dan lainnya" onChange={e => set({ note: e.target.value })} /></label>
      <label className="check"><input type="checkbox" checked={s.production} onChange={e => set({ production: e.target.checked })} />Server production (tab diberi warna merah)</label>
      {error && <div className="error" role="alert">{error}</div>}
    </Modal>
  );
}

export function SettingsDialog({ initial, onClose, onSave, onBackup }: { initial: Settings; onClose: () => void; onSave: (s: Settings) => void; onBackup: (kind: "export" | "import") => void }) {
  const [s, setS] = useState(initial);
  const set = (p: Partial<Settings>) => setS(o => ({ ...o, ...p }));
  const dirty = JSON.stringify(s) !== JSON.stringify(initial);
  const check = (key: "blink" | "copyOnSelect" | "showHidden", text: string) => <label className="check"><input type="checkbox" checked={s[key]} onChange={e => set({ [key]: e.target.checked })} />{text}</label>;
  return (
    <Modal title="Setting" onClose={onClose} onSubmit={() => onSave(clean(s))} footer={<><button type="button" onClick={() => setS(defaults)}>Kembalikan bawaan</button><span className="grow" /><button type="button" onClick={onClose}>Batal</button><button className="primary">Simpan</button></>}>
      <h3>Terminal</h3>
      <div className="cols">
        <label>Ukuran font<input autoFocus type="number" min={9} max={32} required value={s.fontSize || ""} onChange={e => set({ fontSize: Number(e.target.value) })} /></label>
        <label>Bentuk kursor<select value={s.cursor} onChange={e => set({ cursor: e.target.value as Settings["cursor"] })}><option value="block">Blok</option><option value="bar">Garis tegak</option><option value="underline">Garis bawah</option></select></label>
        <label>Riwayat baris<input type="number" min={500} max={100000} step={500} required value={s.scrollback || ""} onChange={e => set({ scrollback: Number(e.target.value) })} /></label>
      </div>
      {check("blink", "Kursor berkedip")}
      {check("copyOnSelect", "Salin otomatis saat teks diseleksi")}
      <h3>Panel file</h3>
      {check("showHidden", "Tampilkan file tersembunyi (berawalan titik)")}
      <h3>Server baru</h3>
      <div className="cols">
        <label>User bawaan<input value={s.defaultUser} placeholder="root" onChange={e => set({ defaultUser: e.target.value })} /></label>
        <label className="short">Port bawaan<input type="number" min={1} max={65535} required value={s.defaultPort || ""} onChange={e => set({ defaultPort: Number(e.target.value) })} /></label>
      </div>
      <h3>Pindahkan data</h3>
      <div className="move-data">
        <button type="button" disabled={dirty} onClick={() => onBackup("export")}><Icon n="up" />Ekspor</button>
        <button type="button" disabled={dirty} onClick={() => onBackup("import")}><Icon n="down" />Impor</button>
        <span className="dim">{dirty ? "Simpan dulu perubahan setting di atas." : "Semua server, Keychain, dan setting dalam satu file."}</span>
      </div>
    </Modal>
  );
}

export function PromptDialog({ prompt, server, onAnswer }: { prompt: Prompt; server?: Server; onAnswer: (value: string | null, save: boolean) => void }) {
  const [value, setValue] = useState("");
  const [save, setSave] = useState(true);
  const cancel = () => onAnswer(null, false);
  if (prompt.kind === "hostkey") return (
    <Modal title="Server ini belum dikenal" onClose={cancel} onSubmit={() => onAnswer("yes", false)} footer={<><span className="grow" /><button type="button" autoFocus onClick={cancel}>Batal</button><button className="primary">Percaya dan sambungkan</button></>}>
      <p>Ini wajar saat pertama kali konek ke <b>{server?.name}</b>. Kalau sebelumnya sudah pernah, cocokkan dulu sidik jarinya.</p>
      <pre>{prompt.text.replace(/\nAre you sure[\s\S]*/, "").trim()}</pre>
    </Modal>
  );
  const phrase = prompt.kind === "passphrase", pw = phrase || prompt.kind === "password";
  return (
    <Modal title={phrase ? "Key ini terkunci" : pw ? `Password ${server?.name ?? ""}` : "Server meminta jawaban"} onClose={cancel} onSubmit={() => onAnswer(value, pw && save)} footer={<><span className="grow" /><button type="button" onClick={cancel}>Batal</button><button className="primary">Sambungkan</button></>}>
      {prompt.retry && <div className="error" role="alert">{phrase ? "Passphrase sebelumnya salah atau belum tersimpan." : "Password sebelumnya ditolak server atau belum tersimpan."} Masukkan yang benar.</div>}
      <label>{phrase ? `Passphrase key untuk ${server?.name ?? "server ini"}` : prompt.text.trim()}<input type="password" autoComplete="off" autoFocus value={value} onChange={e => setValue(e.target.value)} /></label>
      {pw && <label className="check"><input type="checkbox" checked={save} onChange={e => setSave(e.target.checked)} />Simpan di {vault} setelah berhasil masuk</label>}
    </Modal>
  );
}
