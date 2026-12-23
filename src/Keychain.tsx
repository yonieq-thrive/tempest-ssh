import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef, useState } from "react";
import { api, score, vault, type Key, type Server } from "./api";
import { Icon, IconButton, Modal } from "./ui";

const expired = (k: Key) => !!k.certUntil && new Date(k.certUntil).getTime() < Date.now();
const day = (k: Key) => new Date(k.certUntil).toLocaleDateString("id-ID", { day: "numeric", month: "long", year: "numeric" });

export function KeychainPage({ keys, servers, onAdd, onApply, onEdit, onDelete, onNotice, onClose }: {
  keys: Key[]; servers: Server[]; onAdd: () => void; onApply: (k: Key) => void; onEdit: (k: Key) => void; onDelete: (k: Key) => void; onNotice: (s: string) => void; onClose: () => void;
}) {
  const copy = (text: string, done: string) => writeText(text).then(() => onNotice(done)).catch(e => onNotice(String(e)));
  return (
    <section className="keychain" aria-label="Keychain">
      <header>
        <div><h1>Keychain</h1><p>Simpan key sekali, lalu pakai di banyak server.</p></div>
        {keys.length > 0 && <button className="primary" onClick={onAdd}><Icon n="plus" />Tambah key</button>}
        <IconButton n="x" label="Tutup Keychain" onClick={onClose} />
      </header>
      {!keys.length && <div className="empty">
        <h1>Belum ada key</h1>
        <p>Tempel isi file .pem, pilih filenya, atau buat key baru.<br />Isinya disimpan terenkripsi di {vault} laptop.</p>
        <div><button className="primary" onClick={onAdd}><Icon n="plus" />Tambah key</button></div>
      </div>}
      <div className="keys">
        {keys.map(k => {
          const used = servers.filter(s => s.auth === "key" && s.keyId === k.id);
          return (
            <article key={k.id} className="key" aria-label={k.name}>
              <div className="top">
                <span className="badge"><Icon n="key" size={20} /></span>
                <span className="who"><b title={k.name}>{k.name}</b><small>{k.kind}{k.encrypted && ", pakai passphrase"}{k.generated && ", dibuat di sini"}</small></span>
                <IconButton n="edit" label="Ubah label dan certificate" onClick={() => onEdit(k)} />
                <IconButton n="trash" label="Hapus key" onClick={() => onDelete(k)} />
              </div>
              <code title={k.fingerprint}>{k.fingerprint}</code>
              {k.certificate && <div className={"cert" + (expired(k) ? " old" : "")}><Icon n="cert" size={15} />{!k.certUntil ? "Certificate berlaku selamanya" : `Certificate ${expired(k) ? "kedaluwarsa sejak" : "berlaku sampai"} ${day(k)}`}</div>}
              <div className="used">
                {used.slice(0, 5).map(s => <span key={s.id} className={s.production ? "prod" : ""}>{s.name}</span>)}
                {used.length > 5 && <span>+{used.length - 5} lagi</span>}
                {!used.length && <small className="dim">Belum dipakai server mana pun</small>}
              </div>
              <div className="do">
                <button onClick={() => onApply(k)}><Icon n="server" />Pakai di server</button>
                <button title="Untuk ditempel ke ~/.ssh/authorized_keys di server" onClick={() => copy(k.public, "Public key disalin. Tempel sebagai baris baru di ~/.ssh/authorized_keys pada server.")}><Icon n="copy" />Public key</button>
              </div>
            </article>
          );
        })}
      </div>
    </section>
  );
}

const FILL = "TEMPEL ISI KEY DI SINI";
const formats = [["RSA PRIVATE KEY", "RSA (.pem)"], ["OPENSSH PRIVATE KEY", "OpenSSH"], ["EC PRIVATE KEY", "EC"], ["PRIVATE KEY", "PKCS#8"]] as const;
const template = (label: string, body = FILL) => `-----BEGIN ${label}-----\n${body}\n-----END ${label}-----`;
const labelOf = (text: string) => /-----BEGIN ([A-Z0-9 ]+)-----/.exec(text)?.[1];

/** Tanpa `initial` berarti menambah key. Dengan `initial`, yang bisa diubah hanya label dan certificate. */
export function KeyDialog({ initial, onClose, onSaved }: { initial?: Key; onClose: () => void; onSaved: (added?: Key) => void }) {
  const [fresh, setFresh] = useState(false);
  const [name, setName] = useState(initial?.name ?? "");
  const [text, setText] = useState(() => template(formats[0][0]));
  const [cert, setCert] = useState(initial?.certificate ?? "");
  const [passphrase, setPassphrase] = useState("");
  const [locked, setLocked] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState(false);
  const [loaded, setLoaded] = useState<string[]>([]);
  const area = useRef<HTMLTextAreaElement>(null);
  const label = labelOf(text), manual = !initial && !fresh;

  const selectFill = () => { const a = area.current, i = a?.value.indexOf(FILL) ?? -1; if (a && i >= 0) a.setSelectionRange(i, i + FILL.length); };
  const setFormat = (l: string) => {
    setText(template(l, text.replace(/-----(BEGIN|END) [A-Z0-9 ]+-----/g, "").trim() || FILL));
    setTimeout(() => { area.current?.focus(); selectFill(); });
  };
  const load = async (paths: string[]) => {
    setError("");
    const got: string[] = [], bad: string[] = [];
    for (const p of paths) {
      try {
        const f = await api.readKeyFile(p);
        if (f.key && initial) { bad.push(`${f.name}: private key tidak bisa diganti. Tambahkan sebagai key baru.`); continue; }
        if (f.key) { setText(f.key.trim()); setLocked(false); setName(n => n || f.name.replace(/\.(pem|key)$/i, "")); got.push(`${f.name} (private key)`); }
        if (f.certificate) { setCert(f.certificate); got.push(f.key ? "certificate di sebelahnya" : `${f.name} (certificate)`); }
      } catch (e) { bad.push(String(e)); }
    }
    setLoaded(got); if (bad.length) setError(bad.join("\n"));
  };
  const loadRef = useRef(load); loadRef.current = load;
  useEffect(() => {
    if (fresh) return;
    const un = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "enter") setOver(p.paths.length > 0);
      else if (p.type === "leave") setOver(false);
      else if (p.type === "drop") { setOver(false); if (p.paths.length) loadRef.current(p.paths); }
    });
    return () => { un.then(f => f()); };
  }, [fresh]);
  const browse = async () => { const f = await open({ title: "Pilih private key atau certificate", multiple: true }); if (f) load(f); };

  const save = async () => {
    if (manual && text.includes(FILL)) return setError(`Private key wajib diisi. Ganti tulisan "${FILL}", atau jatuhkan filenya di bawah.`);
    setBusy(true); setError("");
    try {
      if (initial) { await api.updateKey(initial.id, name, cert); onSaved(); }
      else onSaved(await api.addKey(name, fresh ? { from: "new" } : { from: "text", text }, fresh ? "" : cert, locked ? passphrase : ""));
    } catch (e) { if (e === "PASSPHRASE") setLocked(true); else setError(String(e)); }
    setBusy(false);
  };
  return (
    <Modal wide title={initial ? "Ubah key" : "Tambah key"} onClose={onClose} onSubmit={save} footer={<>
      {!initial && <button type="button" className="link-btn" onClick={() => { setFresh(f => !f); setLocked(false); setError(""); }}>{fresh ? "Pakai key yang sudah ada" : "Belum punya key? Buat baru"}</button>}
      <span className="grow" /><button type="button" onClick={onClose}>Batal</button><button className="primary" disabled={busy}>{busy ? "Memeriksa…" : fresh ? "Buat key" : "Simpan"}</button></>}>
      <label><span>Label<Must /></span><input autoFocus required value={name} placeholder="Key server Toko Online" onChange={e => setName(e.target.value)} /></label>
      {fresh && <p className="dim">Membuat pasangan key ED25519 baru. Setelah itu, salin public key-nya ke <b>~/.ssh/authorized_keys</b> di tiap server sebelum dipakai login.</p>}
      {manual && <div className="field">
        <div className="chips" role="group" aria-label="Template"><label htmlFor="pem">Private key<Must /></label><span className="grow" /><span className="dim">Template</span>
          {formats.map(([l, t]) => <button type="button" key={l} aria-pressed={label === l} className={label === l ? "on" : ""} onClick={() => setFormat(l)}>{t}</button>)}
        </div>
        <textarea id="pem" ref={area} className="pem" rows={6} spellCheck={false} autoComplete="off" value={text} onFocus={selectFill}
          onPaste={e => { const t = e.clipboardData.getData("text"); if (t.includes("-----BEGIN")) { e.preventDefault(); setText(t.trim()); setLocked(false); setError(""); } }}
          onChange={e => { setText(e.target.value); setLocked(false); }} />
      </div>}
      {locked && <label><span>Passphrase, karena key ini terkunci<Must /></span><input type="password" autoFocus required autoComplete="off" value={passphrase} onChange={e => setPassphrase(e.target.value)} /></label>}
      {!fresh && <>
        <label>Certificate (opsional)<textarea className="pem" rows={2} spellCheck={false} autoComplete="off" value={cert} placeholder="ssh-ed25519-cert-v01@openssh.com AAAA…" onChange={e => setCert(e.target.value)} /></label>
        <button type="button" className={"drop" + (over ? " over" : "") + (loaded.length ? " got" : "")} onClick={browse}>
          <span className="tile"><Icon n={loaded.length && !over ? "check" : "drop"} size={22} /></span>
          <span><b>{over ? "Lepaskan di sini" : loaded.length ? `Terisi dari ${loaded.join(" dan ")}` : initial ? "Tarik file certificate ke sini" : "Tarik file key ke sini"}</b>
            <small>{loaded.length && !over ? "Tarik file lain untuk mengganti" : initial ? "atau klik untuk memilih file" : "Private key dan certificate bisa sekaligus, atau klik untuk memilih file"}</small></span>
        </button>
      </>}
      {error && <div className="error pre" role="alert">{error}</div>}
    </Modal>
  );
}
const Must = () => <em className="must" title="Wajib diisi">*</em>;

export function ApplyDialog({ target, keys, servers, onClose, onSaved }: { target: Key; keys: Key[]; servers: Server[]; onClose: () => void; onSaved: (n: number) => void }) {
  const before = new Set(servers.filter(s => s.auth === "key" && s.keyId === target.id).map(s => s.id));
  const [on, setOn] = useState(before);
  const [q, setQ] = useState("");
  const [error, setError] = useState("");
  const shown = servers.filter(s => score(s, q) >= 0).sort((a, b) => a.name.localeCompare(b.name));
  const groups = [...new Set(shown.map(s => s.group))].sort((a, b) => (a || "\uffff").localeCompare(b || "\uffff"));
  const flip = (list: Server[], v: boolean) => setOn(o => { const n = new Set(o); for (const s of list) v ? n.add(s.id) : n.delete(s.id); return n; });
  const off = [...before].filter(id => !on.has(id)).length;
  const login = (s: Server) => s.auth === "password" ? "Password" : s.keyId ? keys.find(k => k.id === s.keyId)?.name ?? "Key" : "File key";
  const save = () => api.applyKey(target.id, [...on]).then(() => onSaved(on.size)).catch(e => setError(String(e)));
  return (
    <Modal title={`Pakai "${target.name}" di server`} onClose={onClose} onSubmit={save} footer={<><span className="dim">{on.size} server dipilih</span><span className="grow" /><button type="button" onClick={onClose}>{servers.length ? "Batal" : "Tutup"}</button>{servers.length > 0 && <button className="primary">Terapkan</button>}</>}>
      {servers.length ? <input autoFocus value={q} placeholder="Cari server" aria-label="Cari server untuk key ini" onChange={e => setQ(e.target.value)} onKeyDown={e => { if (e.key === "Enter") e.preventDefault(); }} /> : <p className="dim">Belum ada server. Key ini sudah tersimpan dan bisa dipilih nanti saat menambah server.</p>}
      {servers.length > 0 && <div className="pick">
        {groups.map(g => {
          const list = shown.filter(s => s.group === g), n = list.filter(s => on.has(s.id)).length;
          return <div key={g}>
            <label className="check all"><input type="checkbox" checked={n === list.length} ref={e => { if (e) e.indeterminate = n > 0 && n < list.length; }} onChange={e => flip(list, e.target.checked)} /><b>{g || "Tanpa grup"}</b><small>{n}/{list.length}</small></label>
            {list.map(s => <label key={s.id} className="check"><input type="checkbox" checked={on.has(s.id)} onChange={e => flip([s], e.target.checked)} /><span className="name">{s.name}</span>{s.production && <em className="prod">PROD</em>}<small>{login(s)}</small></label>)}
          </div>;
        })}
        {!shown.length && <p className="hint">Tidak ada server yang cocok</p>}
      </div>}
      {off > 0 && <p className="dim">{off} server dilepas dari key ini dan kembali login pakai password.</p>}
      {target.generated && on.size > before.size && <p className="dim">Pastikan public key-nya sudah dipasang di server yang dipilih. Kalau belum, login akan ditolak.</p>}
      {error && <div className="error" role="alert">{error}</div>}
    </Modal>
  );
}
