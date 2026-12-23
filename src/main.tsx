import { createRoot } from "react-dom/client";
import "@xterm/xterm/css/xterm.css";
import "./styles.css";
import App from "./App";
document.addEventListener("contextmenu", e => e.preventDefault());
createRoot(document.getElementById("root")!).render(<App />);
