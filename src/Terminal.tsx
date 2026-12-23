import { Channel, invoke } from "@tauri-apps/api/core";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import { useEffect, useRef } from "react";
import type { Settings } from "./settings";

const theme = {
  background: "#11151c", foreground: "#dfe6f0", cursor: "#8fb0ff", selectionBackground: "#3a4a6b",
  black: "#2a3240", red: "#f0716b", green: "#7fd29a", yellow: "#e9c46a", blue: "#7da2f5", magenta: "#c39af2", cyan: "#6fd0dc", white: "#d5dde8",
  brightBlack: "#66738a", brightRed: "#ff8f89", brightGreen: "#9be8b4", brightYellow: "#ffdc8a", brightBlue: "#a3bfff", brightMagenta: "#d9b8ff", brightCyan: "#93e6f0", brightWhite: "#ffffff",
};

const look = (s: Settings) => ({ fontSize: s.fontSize, scrollback: s.scrollback, cursorStyle: s.cursor, cursorBlink: s.blink });

interface Props { session: string; serverId: string; active: boolean; onError: (e: string) => void; screens: Map<string, () => string>; settings: Settings }

export default function Terminal({ session, serverId, active, onError, screens, settings }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const fitRef = useRef<() => void>(() => {});
  const termRef = useRef<Xterm>(null);
  const copyRef = useRef(settings.copyOnSelect); copyRef.current = settings.copyOnSelect;

  useEffect(() => {
    const term = new Xterm({ theme, fontFamily: '"JetBrains Mono", "Hack", "DejaVu Sans Mono", "Cascadia Mono", Consolas, monospace', ...look(settings) });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(box.current!);
    try { const gl = new WebglAddon(); gl.onContextLoss(() => gl.dispose()); term.loadAddon(gl); } catch { /* pakai renderer DOM */ }
    termRef.current = term;
    fitRef.current = () => { if (box.current?.offsetParent) fit.fit(); };
    fitRef.current();
    screens.set(session, () => {
      const b = term.buffer.active, out: string[] = [];
      for (let i = Math.max(0, b.length - 60); i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? "");
      return out.join("\n");
    });

    const output = new Channel<ArrayBuffer | number[]>();
    output.onmessage = m => {
      const bytes = new Uint8Array(m);
      term.write(bytes, () => { invoke("ack_session", { id: session, bytes: bytes.length }); });
    };
    const send = (data: string) => { invoke("write_session", { id: session, data }).catch(() => {}); };
    term.onData(send);
    const copySelection = () => { if (copyRef.current && term.hasSelection()) writeText(term.getSelection()).catch(() => {}); };
    box.current!.addEventListener("mouseup", () => setTimeout(copySelection));
    term.onResize(({ cols, rows }) => { invoke("resize_session", { id: session, cols, rows }).catch(() => {}); });
    term.attachCustomKeyEventHandler(e => {
      if (!e.ctrlKey || !e.shiftKey) return !(e.ctrlKey && e.key === "Tab");
      const k = e.key.toLowerCase();
      if (e.type === "keydown" && k === "c" && term.hasSelection()) writeText(term.getSelection());
      if (e.type === "keydown" && k === "v") readText().then(t => term.paste(t)).catch(() => {});
      if ("cv".includes(k)) e.preventDefault();
      return !"cvkwf".includes(k);
    });
    invoke("open_session", { id: session, serverId, cols: term.cols, rows: term.rows, output }).catch(e => onError(String(e)));

    const ro = new ResizeObserver(() => fitRef.current());
    ro.observe(box.current!);
    return () => { ro.disconnect(); screens.delete(session); invoke("close_session", { id: session }); term.dispose(); };
  }, [session]);

  useEffect(() => { if (termRef.current) { Object.assign(termRef.current.options, look(settings)); fitRef.current(); } }, [settings]);
  useEffect(() => { if (active) { fitRef.current(); termRef.current?.focus(); } }, [active, session]);
  return <div className="term" ref={box} />;
}
