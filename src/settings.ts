export interface Settings {
  fontSize: number; cursor: "block" | "bar" | "underline"; blink: boolean; scrollback: number;
  copyOnSelect: boolean; showHidden: boolean; defaultUser: string; defaultPort: number;
}
export const defaults: Settings = { fontSize: 14, cursor: "block", blink: true, scrollback: 10000, copyOnSelect: false, showHidden: true, defaultUser: "", defaultPort: 22 };

const KEY = "settings";
const clamp = (n: unknown, min: number, max: number, or: number) => Number.isFinite(Number(n)) && n !== "" ? Math.min(max, Math.max(min, Math.round(Number(n)))) : or;
export const clean = (s: Settings): Settings => ({
  ...s, fontSize: clamp(s.fontSize, 9, 32, defaults.fontSize), scrollback: clamp(s.scrollback, 500, 100000, defaults.scrollback),
  defaultPort: clamp(s.defaultPort, 1, 65535, 22), defaultUser: s.defaultUser.trim(),
});
export function loadSettings(): Settings {
  try { return clean({ ...defaults, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") }); } catch { return defaults; }
}
export const storeSettings = (s: Settings) => localStorage.setItem(KEY, JSON.stringify(s));
