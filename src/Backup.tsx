import { open, save } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, localPaths, type BackupInfo, type Exported, type Preview, type PreviewItem, type Progress, type Summary } from "./api";
import { readSettings, type Settings } from "./settings";
import { Scene } from "./Slime";
import { Icon, Modal } from "./ui";

const filters = [{ name: "Data Tempest SSH", extensions: ["json"] }];
const MIN = 10;

export function ExportDialog({ settings, onClose }: { settings: Settings; onClose: () => void }) {
  const [full, setFull] = useState(true);
  const [pw, setPw] = useState("");
  const [again, setAgain] = useState("");
  const [seen, setSeen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState<Exported | null>(null);

  const go = async () => {
    if (full && [...pw].length < MIN) return setError(`Password ekspor minimal ${MIN} karakter.`);
    if (full && pw !== again) return setError("Kedua password belum sama.");
    setError(""); setBusy(true);
    try {
      const d = new Date(), two = (n: number) => String(n).padStart(2, "0");
      const path = await save({ title: "Simpan data Tempest SSH", defaultPath: `tempest-ssh-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}.json`, filters });
      if (path) setDone(await api.exportBackup(path, full ? pw : null, settings));
    } catch (e) { setError(String(e)); }
    setBusy(false);
  };

  if (done) return (
    <Modal title="Ekspor selesai" onClose={onClose} onSubmit={onClose} footer={<><span className="grow" /><button className="primary" autoFocus>Selesai</button></>}>
      <div className="say"><Scene kind="happy" /><h3>{done.servers} server{full ? ` dan ${done.keys} key` : ""} tersimpan</h3><code>{done.path}</code></div>
      {done.warnings.map(w => <p key={w} className="warnbox">{w}</p>)}
      <p className="dim">{full ? "Di komputer tujuan, buka Setting, pilih Impor, lalu masukkan password ekspor tadi. Kalau password-nya lupa, file ini tidak bisa dibuka lagi." : "File ini tidak berisi password dan private key, tapi alamat server dan nama user bisa dibaca siapa saja."}</p>
    </Modal>
  );
  return (
    <Modal title="Ekspor data" onClose={onClose} onSubmit={go} footer={<><span className="grow" /><button type="button" onClick={onClose}>Batal</button><button className="primary" disabled={busy}>{busy ? "Menyimpan…" : "Pilih lokasi dan simpan"}</button></>}>
      <div className="choices" role="radiogroup" aria-label="Isi ekspor">
        <label className={"choice" + (full ? " on" : "")}><input type="radio" name="isi" checked={full} onChange={() => setFull(true)} /><span><b>Semua data</b><small>Server, password, Keychain, dan setting. Seluruh isinya dikunci dengan password.</small></span></label>
        <label className={"choice" + (full ? "" : " on")}><input type="radio" name="isi" checked={!full} onChange={() => setFull(false)} /><span><b>Tanpa data rahasia</b><small>Hanya daftar server dan setting. Password dan private key tidak ikut.</small></span></label>
      </div>
      {full && <>
        <label>Password ekspor<input type={seen ? "text" : "password"} autoFocus autoComplete="new-password" value={pw} onChange={e => setPw(e.target.value)} /></label>
        <label>Ulangi password<input type={seen ? "text" : "password"} autoComplete="new-password" value={again} onChange={e => setAgain(e.target.value)} /></label>
        <label className="check"><input type="checkbox" checked={seen} onChange={e => setSeen(e.target.checked)} />Tampilkan password</label>
        <p className="dim">Pakai kalimat yang panjang, minimal {MIN} karakter. File ini bisa membuka semua server, jadi jangan pakai password yang gampang ditebak.</p>
      </>}
      {error && <div className="error" role="alert">{error}</div>}
    </Modal>
  );
}

type Step = "pick" | "password" | "reading" | "review" | "writing" | "done" | "bad";
const at = (sec: number) => new Date(sec * 1000).toLocaleDateString("id-ID", { day: "numeric", month: "long", year: "numeric" });
const pause = (ms: number) => new Promise(r => setTimeout(r, ms));

export function ImportDialog({ settings, onClose, onDone }: { settings: Settings; onClose: () => void; onDone: (s: Settings | null) => void }) {
  const [step, setStep] = useState<Step>("pick");
  const [path, setPath] = useState("");
  const [info, setInfo] = useState<BackupInfo | null>(null);
  const [pw, setPw] = useState("");
  const [error, setError] = useState("");
  const [view, setView] = useState<Preview | null>(null);
  const [replace, setReplace] = useState<Set<string>>(new Set());
  const [useSettings, setUseSettings] = useState(false);
  const [progress, setProgress] = useState<Progress>({ done: 0, total: 0, label: "" });
  const [sum, setSum] = useState<Summary | null>(null);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; api.discardBackup(); }; }, []);

  const incoming = useMemo(() => view && readSettings(view.settings), [view]);
  const settingsDiffer = !!incoming && JSON.stringify(incoming) !== JSON.stringify(settings);
  const fail = (e: unknown) => { setError(String(e)); setStep("bad"); };

  const pick = async () => {
    try {
      const p = await open({ title: "Pilih file ekspor", filters, multiple: false });
      if (typeof p !== "string") return;
      setPath(p); setPw(""); setError("");
      const i = await api.inspectBackup(p); setInfo(i);
      if (i.encrypted) setStep("password"); else await read(p, "");
    } catch (e) { fail(e); }
  };
  const read = async (p: string, password: string) => {
    setError(""); setStep("reading");
    try {
      // Jeda pendek supaya layar tidak cuma berkedip kalau filenya kecil.
      const [v] = await Promise.all([api.openBackup(p, password), pause(700)]);
      if (!alive.current) return void api.discardBackup();
      setView(v); setPw(""); setReplace(new Set()); setUseSettings(false); setStep("review");
    } catch (e) {
      if (String(e) === "PASSWORD") { setError("Password ekspor salah, atau file ini pernah diubah."); setStep("password"); } else fail(e);
    }
  };
  const write = async () => {
    setProgress({ done: 0, total: 0, label: "" }); setStep("writing");
    try {
      const [s] = await Promise.all([api.applyBackup([...replace], setProgress), pause(1300)]);
      setSum(s); setStep("done"); onDone(useSettings ? incoming : null);
    } catch (e) { fail(e); }
  };

  const all = view ? [...view.servers, ...view.keys] : [];
  const twins = all.filter(i => i.status === "conflict"), fresh = all.filter(i => i.status === "new"), same = all.filter(i => i.status === "same").length;
  const choose = (id: string, yes: boolean) => setReplace(o => { const n = new Set(o); if (yes) n.add(id); else n.delete(id); return n; });
  const nothing = !fresh.length && !replace.size && !useSettings;
  const cancel = <button type="button" onClick={onClose}>Batal</button>;

  if (step === "pick") return (
    <Modal title="Impor data" onClose={onClose} onSubmit={pick} footer={<><span className="grow" />{cancel}<button className="primary" autoFocus>Pilih file</button></>}>
      <div className="say"><Scene kind="lost" /><h3>File mana yang mau dibaca?</h3><p className="dim">Pilih file .json hasil ekspor dari Tempest SSH di komputer lain. Isinya diperiksa dulu, dan belum ada yang berubah sebelum kamu setujui.</p></div>
    </Modal>
  );
  if (step === "password") return (
    <Modal title="File ini terkunci" onClose={onClose} onSubmit={() => pw && read(path, pw)} footer={<><button type="button" onClick={pick}>Pilih file lain</button><span className="grow" />{cancel}<button className="primary" disabled={!pw}>Buka</button></>}>
      <div className="say small"><Scene kind="door" key={error} /></div>
      <p><b>{localPaths.base(path)}</b>{info && info.exportedAt > 0 && <span className="dim">, diekspor {at(info.exportedAt)}</span>}</p>
      {error && <div className="error" role="alert">{error}</div>}
      <label>Password ekspor<input type="password" autoFocus autoComplete="off" value={pw} onChange={e => setPw(e.target.value)} /></label>
    </Modal>
  );
  if (step === "reading" || step === "writing") {
    const real = step === "writing" && progress.total > 0;
    return (
      <Modal title={step === "reading" ? "Memeriksa file" : "Mengimpor data"} onClose={() => { if (step === "reading") onClose(); }} footer={<><span className="grow" />{step === "reading" ? cancel : <button type="button" disabled>Tunggu sebentar</button>}</>}>
        <div className="say" role="status"><Scene kind="eat" /><h3>{step === "reading" ? "Membuka dan mencocokkan isinya" : real ? `${progress.done} dari ${progress.total}` : "Menyimpan"}</h3>
          <progress className="bar" {...(real ? { max: progress.total, value: progress.done } : {})} /><p className="dim name">{(real && progress.label) || " "}</p></div>
      </Modal>
    );
  }
  if (step === "bad") return (
    <Modal title="Impor tidak bisa dilanjutkan" onClose={onClose} onSubmit={pick} footer={<><span className="grow" /><button type="button" onClick={onClose}>Tutup</button><button className="primary" autoFocus>Pilih file lain</button></>}>
      <div className="say" role="alert"><Scene kind="sad" /><h3>{error}</h3><p className="dim">{path && <><b>{localPaths.base(path)}</b><br /></>}Data di aplikasi ini tetap seperti sebelumnya.</p></div>
    </Modal>
  );
  if (step === "done" && sum) return (
    <Modal title="Impor selesai" onClose={onClose} onSubmit={onClose} footer={<><span className="grow" /><button className="primary" autoFocus>Selesai</button></>}>
      <div className="say"><Scene kind="happy" /><h3>Datanya sudah masuk</h3>
        <p className="counts">{([["baru", sum.added], ["diganti", sum.replaced], ["dipertahankan", sum.kept], ["sudah sama", sum.same]] as const).filter(x => x[1]).map(([t, n]) => <span key={t}><b>{n}</b> {t}</span>)}{useSettings && <span>Setting diganti</span>}</p></div>
      {view?.warnings.map(w => <p key={w} className="warnbox">{w}</p>)}
    </Modal>
  );
  return (
    <Modal wide title={twins.length ? `${twins.length} data sudah ada di sini` : "Siap diimpor"} onClose={onClose} onSubmit={write}
      footer={<><button type="button" onClick={pick}>Pilih file lain</button><span className="grow" />{cancel}<button className="primary" disabled={nothing}>{nothing ? "Tidak ada yang berubah" : "Impor"}</button></>}>
      <div className="say small"><Scene kind={twins.length ? "twins" : "happy"} />
        <p className="counts">{fresh.length > 0 && <span><b>{fresh.length}</b> baru</span>}{twins.length > 0 && <span className="hot"><b>{twins.length}</b> dobel</span>}{same > 0 && <span><b>{same}</b> sudah sama</span>}</p></div>
      {view?.warnings.map(w => <p key={w} className="warnbox">{w}</p>)}
      {twins.length > 0 && <>
        <div className="bulk"><span className="grow">Host, port, dan user-nya sama, atau key-nya sama. Mau dipakai yang mana?</span>
          <button type="button" onClick={() => setReplace(new Set())}>Pertahankan semua</button><button type="button" onClick={() => setReplace(new Set(twins.map(i => i.id)))}>Ganti semua</button></div>
        <div className="twinlist">{twins.map(i => <Twin key={i.id} item={i} isKey={!!view?.keys.includes(i)} on={replace.has(i.id)} onPick={v => choose(i.id, v)} />)}</div>
      </>}
      {settingsDiffer && <label className="check"><input type="checkbox" checked={useSettings} onChange={e => setUseSettings(e.target.checked)} />Pakai juga setting dari file ini (font, kursor, dan lainnya)</label>}
      {fresh.length > 0 && <details className="fresh"><summary>Lihat {fresh.length} data baru</summary><ul>{fresh.map(i => <li key={i.id}><Icon n={view?.keys.includes(i) ? "key" : "server"} size={14} /><b>{i.name}</b>{i.production && <em className="prod">PROD</em>}<code>{i.detail}</code></li>)}</ul></details>}
    </Modal>
  );
}

function Twin({ item, isKey, on, onPick }: { item: PreviewItem; isKey: boolean; on: boolean; onPick: (replace: boolean) => void }) {
  return (
    <fieldset className={"twin" + (on ? " on" : "")}>
      <legend><Icon n={isKey ? "key" : "server"} size={15} /><b>{item.oldName}</b>{item.production && <em className="prod">PROD</em>}<code>{item.detail}</code></legend>
      <dl>{item.diffs.map(d => <div key={d.field}><dt>{d.field}</dt><dd><span className={on ? "off" : ""}>{d.old || "kosong"}</span><Icon n="chev" size={12} /><span className={on ? "" : "off"}>{d.new || "kosong"}</span></dd></div>)}</dl>
      <div className="flip"><label><input type="radio" name={"t" + item.id} checked={!on} onChange={() => onPick(false)} />Pertahankan</label><label><input type="radio" name={"t" + item.id} checked={on} onChange={() => onPick(true)} />Ganti</label></div>
    </fieldset>
  );
}
