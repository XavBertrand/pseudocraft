import { useState } from "react";
import type { OcrPreviewPage } from "../types/workspace";

export function OcrPreview({ page, busy, onPage, onClose }: {
  page: OcrPreviewPage;
  busy: boolean;
  onPage: (page: number) => void;
  onClose: () => void;
}) {
  const [selected, setSelected] = useState<number | null>(null);
  const bounds = selected === null ? null : page.lines[selected]?.bounds;
  return <section className="ocr-preview" aria-label="Aperçu OCR local" aria-busy={busy}>
    <h3>Aperçu OCR local</h3>
    <p>Le texte peut être incomplet ou erroné, même si la lecture paraît correcte.
      Comparez-le au scan. Aucun export ni pseudonymisation n’est disponible depuis cet aperçu.</p>
    <div className="ocr-toolbar">
      <button className="button" disabled={busy || page.page === 0} onClick={() => onPage(page.page - 1)}>Page précédente</button>
      <span role="status">Page {page.page + 1} sur {page.pageCount}</span>
      <button className="button" disabled={busy || page.page + 1 >= page.pageCount} onClick={() => onPage(page.page + 1)}>Page suivante</button>
      <button className="button" disabled={busy} onClick={onClose}>Fermer l’aperçu OCR</button>
    </div>
    <div className="ocr-columns">
      <div className="ocr-image">
        <img src={"data:image/png;base64," + page.image} alt={`Scan de la page ${page.page + 1}`} />
        {bounds && <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
          <rect x={bounds[0]} y={bounds[1]} width={bounds[2] - bounds[0]} height={bounds[3] - bounds[1]}
            fill="none" stroke="#ad4223" strokeWidth="2" vectorEffect="non-scaling-stroke" />
        </svg>}
      </div>
      <div className="ocr-lines" aria-label="Lignes reconnues">
        {page.lines.length === 0 && <p role="status">Aucune ligne repérée. Cela ne veut pas dire que la page est vide.</p>}
        {page.lines.map(({ text }, i) => <button key={i} type="button" className="button"
          disabled={busy} aria-pressed={i === selected} onClick={() => setSelected(i === selected ? null : i)}>
          {text.trim() || "Zone repérée, lecture impossible"}
        </button>)}
      </div>
    </div>
  </section>;
}
