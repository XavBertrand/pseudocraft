import { useState } from "react";
import { textes, type Language } from "../lib/textes";
import { chooseTheme, readTheme, themes } from "../lib/theme";

export function ThemeChoice({ language = "fr" }: { language?: Language }) {
  const [current, setCurrent] = useState(readTheme);
  const labels = textes[language];
  return <div className="theme-choice">
    <span id="theme-label">{labels.appearance}</span>
    <div className="segments" role="group" aria-labelledby="theme-label">
      {themes.map((theme) => <button key={theme} type="button" aria-pressed={current === theme}
        onClick={() => { chooseTheme(theme); setCurrent(theme); }}>{labels.themes[theme]}</button>)}
    </div>
  </div>;
}
