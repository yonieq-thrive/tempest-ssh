import { Channel, invoke } from "@tauri-apps/api/core";

export interface Server {
  id: string; name: string; group: string; host: string; port: number; user: string;
  auth: "password" | "key"; keyId: string; keyPath: string; tags: string[]; note: string;
  production: boolean; favorite: boolean; lastUsed: number;
}
export interface Key { id: string; name: string; kind: string; fingerprint: string; public: string; encrypted: boolean; generated: boolean; created: number; certificate: string; certUntil: string }
export type KeySource = { from: "text"; text: string } | { from: "new" };
export interface Entry { name: string; dir: boolean; link: boolean; size: number; modified: number; hidden: boolean }
export interface Transfer {
  id: string; session: string; upload: boolean; name: string; done: number; total: number;
  state: "queued" | "running" | "done" | "failed" | "canceled"; error: string;
}
export interface Prompt { session: string; id: string; kind: "hostkey" | "password" | "passphrase" | "other"; text: string; retry: boolean }
export type TempestEvent =
  | { type: "ready"; session: string }
  | { type: "closed"; session: string; code: number; connected: boolean }
  | ({ type: "prompt" } & Prompt)
  | ({ type: "transfer" } & Transfer);

export interface BackupInfo { encrypted: boolean; app: string; exportedAt: number }
export interface Exported { path: string; servers: number; keys: number; warnings: string[] }
export interface PreviewItem { id: string; status: "new" | "same" | "conflict"; name: string; detail: string; group: string; production: boolean; oldName: string; diffs: { field: string; old: string; new: string }[] }
export interface Preview { servers: PreviewItem[]; keys: PreviewItem[]; settings: unknown; warnings: string[] }
export interface Progress { done: number; total: number; label: string }
export interface Summary { added: number; replaced: number; kept: number; same: number }

export const blank: Server = { id: "", name: "", group: "", host: "", port: 22, user: "", auth: "password", keyId: "", keyPath: "", tags: [], note: "", production: false, favorite: false, lastUsed: 0 };

export const api = {
  checkSsh: () => invoke<string | null>("check_ssh"),
  servers: () => invoke<Server[]>("servers"),
  save: (items: { server: Server; password: string | null }[]) => invoke<void>("save_servers", { items }),
  remove: (id: string) => invoke<void>("delete_server", { id }),
  savePassword: (id: string, password: string) => invoke<void>("save_password", { id, password }),
  keys: () => invoke<Key[]>("keys"),
  addKey: (name: string, source: KeySource, certificate: string, passphrase: string) => invoke<Key>("add_key", { name, source, certificate, passphrase }),
  readKeyFile: (path: string) => invoke<{ name: string; key: string; certificate: string }>("read_key_file", { path }),
  updateKey: (id: string, name: string, certificate: string) => invoke<void>("update_key", { id, name, certificate }),
  applyKey: (id: string, servers: string[]) => invoke<void>("apply_key", { id, servers }),
  deleteKey: (id: string) => invoke<void>("delete_key", { id }),
  fixKey: (path: string) => invoke<void>("fix_key_permission", { path }),
  answer: (id: string, value: string | null) => invoke<void>("answer_prompt", { id, value }),
  close: (id: string) => invoke<void>("close_session", { id }),
  localHome: () => invoke<string>("local_home"),
  listLocal: (path: string) => invoke<Entry[]>("list_local", { path }),
  remoteHome: (session: string) => invoke<string>("remote_home", { session }),
  listRemote: (session: string, path: string) => invoke<Entry[]>("list_remote", { session, path }),
  mkdir: (session: string, path: string) => invoke<void>("mkdir_remote", { session, path }),
  rename: (session: string, from: string, to: string) => invoke<void>("rename_remote", { session, from, to }),
  deleteRemote: (session: string, path: string) => invoke<void>("delete_remote", { session, path }),
  transfer: (id: string, session: string, upload: boolean, from: string, toDir: string) => invoke<void>("transfer", { id, session, upload, from, toDir }),
  exportBackup: (path: string, password: string | null, settings: unknown) => invoke<Exported>("export_backup", { path, password, settings }),
  inspectBackup: (path: string) => invoke<BackupInfo>("inspect_backup", { path }),
  openBackup: (path: string, password: string) => invoke<Preview>("open_backup", { path, password }),
  applyBackup: (replace: string[], onProgress: (p: Progress) => void) => { const progress = new Channel<Progress>(); progress.onmessage = onProgress; return invoke<Summary>("apply_backup", { replace, progress }); },
  discardBackup: () => invoke<void>("discard_backup"),
  cancelTransfer: (id: string) => invoke<void>("cancel_transfer", { id }),
};

export const windows = navigator.userAgent.includes("Windows");

/** Aturan path untuk satu sisi. Server selalu memakai "/". Laptop Windows memakai "\\" dan drive,
 *  dengan "" sebagai daftar drive. */
export interface Paths { root: string; join: (dir: string, name: string) => string; parent: (p: string) => string; base: (p: string) => string }
const posix: Paths = {
  root: "/",
  join: (dir, name) => dir.replace(/\/+$/, "") + "/" + name,
  parent: p => p.replace(/\/+$/, "").replace(/\/[^/]*$/, "") || "/",
  base: p => p.replace(/\/+$/, "").split("/").pop() ?? "",
};
const win: Paths = {
  root: "",
  // "" + "C:" = "C:\\", "C:\\" + "x" = "C:\\x"
  join: (dir, name) => dir ? dir.replace(/[\\/]+$/, "") + "\\" + name : name + "\\",
  parent: p => {
    const t = p.replace(/[\\/]+$/, "");
    if (/^[a-z]:$/i.test(t)) return "";
    const i = Math.max(t.lastIndexOf("\\"), t.lastIndexOf("/"));
    if (i < 0) return "";
    const up = t.slice(0, i);
    return /^[a-z]:$/i.test(up) ? up + "\\" : up;
  },
  base: p => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "",
};
export const remotePaths = posix;
/** Tempat password dan key disimpan, untuk teks di tampilan. */
export const vault = windows ? "penyimpanan rahasia Windows" : "keyring";
export const knownHosts = windows ? "%USERPROFILE%\\.ssh\\known_hosts" : "~/.ssh/known_hosts";
export const localPaths = windows ? win : posix;
export const size = (n: number) => {
  if (n < 1024) return n + " B";
  const u = ["KB", "MB", "GB", "TB"]; let i = -1;
  do { n /= 1024; i++; } while (n >= 1024 && i < 3);
  return n.toFixed(n < 10 ? 1 : 0) + " " + u[i];
};

/** Membaca "ssh -i key.pem user@host -p 22", "user@host:22", atau host saja. */
export function parseSsh(text: string): Partial<Server> | null {
  const words = (text.trim().match(/"[^"]*"|'[^']*'|\S+/g) ?? []).map(w => w.replace(/^(["'])(.*)\1$/, "$2"));
  if (words[0] === "ssh") words.shift();
  const out: Partial<Server> = {};
  let target = "";
  for (let i = 0; i < words.length; i++) {
    const w = words[i];
    const opt = /^-([pil])(.*)$/.exec(w);
    if (opt) {
      const v = opt[2] || words[++i] || "";
      if (opt[1] === "p") out.port = Number(v) || 22;
      if (opt[1] === "i") { out.keyPath = v; out.keyId = ""; out.auth = "key"; }
      if (opt[1] === "l") out.user = v;
    } else if (/^-[oJLRDFEbcmSWw]$/.test(w)) i++;
    else if (!w.startsWith("-") && !target) target = w;
  }
  const m = /^(?:ssh:\/\/)?(?:([^@\s]+)@)?([^@\s:/]+)(?::(\d+))?\/?$/.exec(target);
  if (!m) return null;
  if (m[1]) out.user = m[1];
  if (m[3]) out.port = Number(m[3]);
  return { ...out, host: m[2] };
}

/** Skor pencarian: semua kata harus cocok. Awalan nama paling diutamakan. */
export function score(s: Server, query: string): number {
  const name = s.name.toLowerCase();
  const all = [name, s.group, s.host, s.user, ...s.tags, s.production ? "production prod" : ""].join(" ").toLowerCase();
  let n = 0;
  for (const w of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    if (!all.includes(w)) return -1;
    n += name.startsWith(w) ? 5 : name.includes(w) ? 3 : 1;
  }
  return n + (s.favorite ? 2 : 0);
}
