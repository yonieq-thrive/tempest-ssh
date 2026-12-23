import { useEffect, useRef, type ReactNode } from "react";

const paths = {
  plus: "M12 5v14M5 12h14", x: "M6 6l12 12M18 6L6 18", up: "M12 19V5M6 11l6-6 6 6", down: "M12 5v14M6 13l6 6 6-6",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4", star: "M12 4l2.5 5.2 5.5.7-4 3.9 1 5.6-5-2.8-5 2.8 1-5.6-4-3.9 5.5-.7z",
  edit: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3", folder: "M3 7a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
  file: "M7 3h7l4 4v14H7zM14 3v4h4", refresh: "M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6", trash: "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4", chev: "M9 6l6 6-6 6", files: "M4 5h7v14H4zM13 5h7v14h-7z", key: "M8 11a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9zM11.2 12.3L20 3.5M15.5 8l3.5 3.5",
  cert: "M12 3a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM8.5 14L7 21l5-2.5L17 21l-1.5-7", drop: "M12 4v10M8 10.5l4 4 4-4M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3",
  laptop: "M5 5h14v10H5zM2.5 19h19", check: "M5 12.5l4.5 4.5L19 7.5", alert: "M12 4l9 16H3zM12 10v4.5M12 17.2v.1", unplug: "M9 3v4M15 3v4M7 7h10v3a5 5 0 0 1-10 0zM12 15v2M12 20v1", sidebar: "M4 5h16v14H4zM9.5 5v14",
  lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3M12 14.5v2.5",
  server: "M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01", copy: "M9 9h11v11H9zM15 9V4H4v11h5",
} as const;
export type IconName = keyof typeof paths;
export const Icon = ({ n, size = 16, fill }: { n: IconName; size?: number; fill?: boolean }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill={fill ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden><path d={paths[n]} /></svg>
);
export const IconButton = ({ n, label, onClick, on, disabled }: { n: IconName; label: string; onClick: () => void; on?: boolean; disabled?: boolean }) => (
  <button type="button" className={"icon" + (on ? " on" : "")} title={label} aria-label={label} disabled={disabled} onClick={e => { e.stopPropagation(); onClick(); }}><Icon n={n} fill={n === "star" && on} /></button>
);

export function Modal({ title, wide, onClose, onSubmit, children, footer }: { title: string; wide?: boolean; onClose: () => void; onSubmit?: () => void; children: ReactNode; footer: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current!; const back = document.activeElement as HTMLElement | null;
    d.showModal();
    return () => { d.close(); back?.focus?.(); };
  }, []);
  return (
    <dialog ref={ref} className={wide ? "wide" : ""} onCancel={e => { e.preventDefault(); onClose(); }}>
      <form onSubmit={e => { e.preventDefault(); onSubmit?.(); }}>
        <h2>{title}</h2>
        <div className="body">{children}</div>
        <footer>{footer}</footer>
      </form>
    </dialog>
  );
}
