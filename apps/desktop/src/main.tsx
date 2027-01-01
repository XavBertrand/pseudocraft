import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./style.css";
import "./desk.css";
import { loadTheme } from "./lib/theme";

void loadTheme();

createRoot(document.getElementById("root")!).render(<App />);
