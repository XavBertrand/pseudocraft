import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./style.css";
import "./desk.css";
import { applyTheme, readTheme } from "./lib/theme";

applyTheme(readTheme());

createRoot(document.getElementById("root")!).render(<App />);
