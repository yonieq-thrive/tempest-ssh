import { useEffect, useState, type ReactNode } from "react";
import { Icon, type IconName } from "./ui";

export type Face = "calm" | "look" | "happy" | "sad" | "pain" | "confused" | "wary" | "sleepy" | "eat";

const eye = (x: number, ry = 25) => <ellipse cx={x} cy={286} rx={17} ry={ry} />;
const faces: Record<Face, ReactNode> = {
  calm: <><g className="fill">{eye(205)}{eye(307)}</g><path d="M236 332Q256 348 276 332" /></>,
  look: <g className="glance"><g className="fill">{eye(205)}{eye(307)}</g><path d="M242 338H270" /></g>,
  happy: <><path d="M178 298Q205 256 232 298M280 298Q307 256 334 298" /><path className="fill" d="M224 322H288Q284 372 256 372T224 322Z" /></>,
  sad: <><g className="fill">{eye(205, 22)}{eye(307, 22)}</g><path d="M174 252L222 232M338 252L290 232M228 356Q256 326 284 356" /></>,
  pain: <path d="M180 260L226 286L180 312M332 260L286 286L332 312M220 350q12 -16 24 0t24 0t24 0" />,
  confused: <g className="glance"><g className="fill">{eye(205, 31)}{eye(307, 17)}</g><path d="M284 248L336 232M236 348L282 336" /></g>,
  wary: <><g className="fill">{eye(205, 15)}{eye(307, 15)}</g><path d="M172 250L228 268M340 250L284 268M232 340H280" /></>,
  sleepy: <path d="M180 284Q205 304 230 284M282 284Q307 304 332 284M246 336H266" />,
  eat: <><g className="fill">{eye(205)}{eye(307)}</g><ellipse className="fill mouth" cx={256} cy={344} rx={34} ry={30} /></>,
};

/** Slime dari ikon aplikasi. Koordinatnya sama dengan src-tauri/icons/icon.svg. */
export const Slime = ({ face, then, className = "" }: { face: Face; then?: Face; className?: string }) => (
  <span className={"slime " + className}><span className="squash">
    <svg viewBox="70 114 372 304" aria-hidden>
      <defs><linearGradient id="slime" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#8fd0ff" /><stop offset="1" stopColor="#3f6fe0" /></linearGradient></defs>
      <path d="M78 344C78 214 158 122 256 122S434 214 434 344C434 398 396 410 256 410S78 398 78 344Z" fill="url(#slime)" />
      <path d="M142 236C158 198 184 174 214 164" fill="none" stroke="#fff" strokeOpacity=".6" strokeWidth="20" strokeLinecap="round" />
      <g className={"face" + (then ? " first" : "")}>{faces[face]}</g>{then && <g className="face second">{faces[then]}</g>}
    </svg>
  </span></span>
);

const Node = ({ n, className = "" }: { n: IconName; className?: string }) => <span className={"node " + className}><Icon n={n} size={26} /></span>;
const marks = (list: string[], className: string) => <span className={className}>{list.map((x, i) => <i key={i}>{x}</i>)}</span>;

export type SceneKind = "travel" | "wait" | "lost" | "wall" | "door" | "wary" | "sleep" | "eat" | "twins" | "sad" | "happy";
const scenes: Record<SceneKind, ReactNode> = {
  travel: <><Node n="laptop" /><Slime face="calm" /><Node n="server" className="far" /></>,
  wait: <><Node n="laptop" /><Slime face="look" /><Node n="server" className="far" /></>,
  lost: <><Slime face="confused" />{marks(["?", "?", "?"], "marks")}</>,
  wall: <><Slime face="calm" then="pain" />{marks(["✦", "✦", "✦"], "stars")}<span className="wall"><i /><i /><i /><i /><i /><i /></span></>,
  door: <><Slime face="calm" then="pain" /><span className="door"><Icon n="lock" size={28} /></span></>,
  wary: <><Slime face="wary" />{marks(["!"], "marks")}<Node n="server" className="odd" /></>,
  sleep: <><Slime face="sleepy" />{marks(["z", "z", "z"], "marks")}</>,
  eat: <><Slime face="eat" /><span className="food"><Icon n="server" size={20} /><Icon n="key" size={20} /><Icon n="file" size={20} /></span></>,
  twins: <><Slime face="wary" className="one" /><Slime face="wary" className="two" /></>,
  sad: <><span className="puddle" /><Slime face="sad" />{marks(["", "", ""], "tears")}</>,
  happy: <><Slime face="happy" />{marks(["✦", "✦", "✦", "✦"], "sparks")}</>,
};
export const Scene = ({ kind }: { kind: SceneKind }) => <div className={"scene " + kind} aria-hidden>{scenes[kind]}</div>;

/** Slime melompat masuk ke server. Hanya hiasan: terminal di bawahnya sudah bisa dipakai. */
export function Arrived() {
  const [on, setOn] = useState(() => !matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => { const t = setTimeout(() => setOn(false), 650); return () => clearTimeout(t); }, []);
  return on ? <div className="arrived" aria-hidden><div className="scene enter"><Slime face="happy" /><Node n="server" /></div></div> : null;
}
