import { useEffect, useState } from "react";
import type { Server } from "./api";
import { Icon, type IconName } from "./ui";

export type Ending = "ended" | "lost" | "denied" | "unreachable" | "changed" | "failed";
export interface Closed { kind: Ending; text: string; detail?: string; lasted?: number }

const looks: Record<Ending, { title: string; icon: IconName; tone: "calm" | "warn" | "bad" }> = {
  ended: { title: "Sesi berakhir", icon: "check", tone: "calm" },
  lost: { title: "Koneksi terputus", icon: "unplug", tone: "warn" },
  denied: { title: "Login ditolak", icon: "key", tone: "bad" },
  unreachable: { title: "Server tidak terjangkau", icon: "unplug", tone: "warn" },
  changed: { title: "Identitas server berubah", icon: "alert", tone: "bad" },
  failed: { title: "Gagal tersambung", icon: "alert", tone: "bad" },
};

const span = (ms: number) => {
  const m = Math.floor(ms / 60000);
  return m < 1 ? `${Math.max(1, Math.round(ms / 1000))} detik` : m < 60 ? `${m} menit` : `${Math.floor(m / 60)} jam ${m % 60} menit`;
};

/** Membaca sebab sesi tertutup dari tulisan terakhir ssh di layar. */
export function readEnding(screen: string, connected: boolean, code: number, since?: number): Closed {
  const lasted = connected && since ? Date.now() - since : undefined;
  if (connected) {
    if (code !== 255) return { kind: "ended", text: "Server menutup sesi ini dengan normal.", lasted };
    return { kind: "lost", text: "Jaringan atau VPN mungkin sempat putus. Program yang tadi berjalan di terminal ini bisa ikut berhenti.", lasted };
  }
  const detail = screen.split("\n").map(l => l.trim()).filter(l => l && !/^(Warning: Permanently added|@+$)/.test(l)).at(-1)?.slice(0, 240);
  if (/HOST IDENTIFICATION HAS CHANGED/.test(screen)) return { kind: "changed", text: "Bisa karena server diinstal ulang, bisa juga koneksi disadap. Pastikan dulu ke admin sebelum menghapus kunci lamanya dari ~/.ssh/known_hosts." };
  if (/Permission denied|Too many authentication/i.test(screen)) return { kind: "denied", text: "Cek user, password, atau key yang dipakai server ini.", detail };
  if (/timed out|refused|No route|unreachable|resolve hostname|Connection (closed|reset)/i.test(screen)) return { kind: "unreachable", text: "VPN sudah menyala belum? Cek juga host dan port-nya.", detail };
  return { kind: "failed", text: "Sambungan dibatalkan atau gagal.", detail };
}

export function Connecting({ server, waiting, onCancel }: { server: Server; waiting: boolean; onCancel: () => void }) {
  const [sec, setSec] = useState(0);
  useEffect(() => { const t = setInterval(() => setSec(s => s + 1), 1000); return () => clearInterval(t); }, []);
  return (
    <div className={"status connecting" + (waiting ? " waiting" : "")} role="status">
      <div className="link" aria-hidden>
        <span className="node"><Icon n="laptop" size={26} /></span>
        <span className="wire"><i /><i /><i /></span>
        <span className="node far"><Icon n="server" size={26} /></span>
      </div>
      <h1>{waiting ? "Menunggu jawaban" : "Menyambungkan"}</h1>
      <p className="to"><b>{server.name}</b>{server.production && <em className="prod">PROD</em>}<code>{server.user}@{server.host}:{server.port}</code></p>
      <p className="tip">{waiting ? "Isi dialog yang muncul untuk melanjutkan." : sec >= 6 ? `Sudah ${sec} detik. VPN sudah menyala belum?` : "Membuka jalur terenkripsi"}</p>
      <button onClick={onCancel}>Batalkan</button>
    </div>
  );
}

export function Ended({ server, closed, fix, onReconnect, onFix, onEdit, onClose }: {
  server: Server; closed: Closed; fix: boolean; onReconnect: () => void; onFix: () => void; onEdit: () => void; onClose: () => void;
}) {
  // Sesi yang sempat jalan punya output yang mungkin masih mau dibaca.
  const [peek, setPeek] = useState(false);
  const { title, icon, tone } = looks[closed.kind];
  const ran = closed.kind === "ended" || closed.kind === "lost";
  const main = fix ? <button className="primary" onClick={onFix}>Perbaiki izin dan sambungkan</button> : <button className="primary" onClick={onReconnect}><Icon n="refresh" />Sambungkan lagi</button>;
  if (peek) return (
    <div className={"peek " + tone} role="status"><Icon n={icon} /><b>{title}</b><span className="grow" />{main}<button onClick={onClose}>Tutup</button></div>
  );
  return (
    <div className={`status ended ${tone}` + (ran ? " over" : "")} role="status">
      <div className="card">
        <span className="mark"><Icon n={icon} size={28} /></span>
        <h1>{title}</h1>
        <p className="to"><b>{server.name}</b>{server.production && <em className="prod">PROD</em>}<code>{server.user}@{server.host}:{server.port}</code></p>
        <p className="tip">{closed.text}{closed.lasted !== undefined && ` Tersambung selama ${span(closed.lasted)}.`}</p>
        {closed.detail && <pre>{closed.detail}</pre>}
        <div className="do">{main}{!ran && !fix && <button onClick={onEdit}><Icon n="edit" />Ubah server</button>}{ran && <button onClick={() => setPeek(true)}>Lihat terminal</button>}<button onClick={onClose}>Tutup</button></div>
      </div>
    </div>
  );
}
