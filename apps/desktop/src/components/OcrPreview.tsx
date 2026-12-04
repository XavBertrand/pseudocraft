import { useId, useState } from "react";
import type { OcrPreviewPage, OcrRotation } from "../types/workspace";

const pageLabels: Record<NonNullable<OcrPreviewPage["pageKind"]>, string> = {
  native: "Texte natif",
  scanned: "Page scannée",
  mixed: "Texte natif et image",
  indeterminate: "Type indéterminé",
};

const noticeLabels: Readonly<Record<string, string>> = {
  pdfium_raster_review: "Lecture de l’image de la page avec PDFium. Le texte natif et la couverture ne sont pas vérifiés.",
  raster_reduced_resolution: "Page rendue à résolution réduite. Vérifiez la lisibilité des petits caractères.",
  render_unavailable: "L’image d’origine n’a pas pu être affichée.",
  raster_budget: "La page dépasse les limites de lecture de l’aperçu.",
  recognition_unavailable: "Le moteur n’a pas pu lire cette page.",
  empty_transcript: "Le moteur n’a renvoyé aucun texte.",
  empty_raster_transcript: "Aucun texte n’a été lu dans la zone d’image.",
  unreadable_lines: "Certaines zones repérées n’ont pas pu être lues.",
  mixed_raster_only: "Aucune lecture combinée vérifiée du texte natif et de l’image n’est disponible.",
  rotation_uncertain: "L’orientation n’a pas pu être déterminée avec assez de confiance.",
  native_unverified: "Le texte natif n’a pas pu être vérifié.",
  page_not_admitted: "Ce type de page n’est pas pris en charge par l’aperçu.",
};

const layoutLabels = {
  lines: null,
  columns: "Colonnes repérées : vérifiez l’ordre de lecture.",
  tableCandidate: "Tableau possible : l’association des valeurs aux cellules n’est pas vérifiée.",
  ambiguous: "Mise en page ambiguë : vérifiez l’ordre de lecture et les regroupements.",
};

function rotationMessage(orientation: NonNullable<OcrPreviewPage["orientation"]>) {
  if (orientation.status === "manual") return `Rotation manuelle appliquée à la lecture : ${orientation.applied}°.`;
  if (orientation.status === "uncertain") return "Orientation incertaine : aucune rotation appliquée à la lecture.";
  if (orientation.status === "unavailable") return "Détection automatique de l’orientation indisponible.";
  return orientation.applied === 0
    ? "Aucune rotation appliquée à la lecture."
    : `Rotation automatique appliquée à la lecture : ${orientation.applied}°.`;
}

const handwrittenMarker = "[ZONE MANUSCRITE NON TRANSCRITE]";
type RotationOption = "auto" | OcrRotation;
const rotationOptions: ReadonlyArray<[RotationOption, string]> = [
  ["auto", "Automatique"],
  [0, "0° (sans rotation)"],
  [90, "90° vers la gauche"],
  [180, "180°"],
  [270, "90° vers la droite (270°)"],
];

export function OcrPreview({ page, busy, onPage, onRotation, onClose }: {
  page: OcrPreviewPage;
  busy: boolean;
  onPage?: (page: number) => void;
  onRotation?: (rotation?: OcrRotation) => void;
  onClose: () => void;
}) {
  const rotationId = useId();
  const correctionId = useId();
  const [selected, setSelected] = useState<{ page: OcrPreviewPage; line: number } | null>(null);
  const [choice, setChoice] = useState<{ page: OcrPreviewPage; rotation: RotationOption } | null>(null);
  const [corrections, setCorrections] = useState<{ page: OcrPreviewPage; lines: Map<number, string> } | null>(null);
  const [handwritten, setHandwritten] = useState<{ page: OcrPreviewPage; lines: Set<number>; unlocated: boolean } | null>(null);
  const localHandwritten = handwritten?.page === page ? handwritten : null;
  if (handwritten && !localHandwritten) setHandwritten(null);
  const selectedLine = selected?.page === page ? selected.line : null;
  const bounds = selectedLine === null ? null : page.lines[selectedLine]?.bounds;
  const currentCorrections = corrections?.page === page ? corrections.lines : undefined;
  if (corrections && !currentCorrections) setCorrections(null);
  const editableLine = selectedLine !== null && page.structure?.lines[selectedLine]?.source === "ocr"
    ? page.lines[selectedLine] : null;
  const selectedAsHandwritten = selectedLine !== null && localHandwritten?.lines.has(selectedLine);
  const updateHandwritten = (line: number | null) => {
    setHandwritten((current) => {
      const prior = current?.page === page ? current : null;
      const lines = new Set(prior?.lines);
      const unlocated = line === null ? !(prior?.unlocated ?? false) : (prior?.unlocated ?? false);
      if (line !== null) {
        if (lines.has(line)) lines.delete(line);
        else lines.add(line);
      }
      return lines.size || unlocated ? { page, lines, unlocated } : null;
    });
  };
  const pendingRotation = choice?.page === page ? choice.rotation
    : page.orientation?.status === "manual" ? page.orientation.applied : "auto";
  const showsOrientation = page.image && page.orientation &&
    (page.pageKind !== "native" || page.notices?.includes("native_unverified"));
  const canRotate = onRotation && showsOrientation;
  const notices = [...new Set((page.notices ?? []).filter((code) =>
    code !== "rotation_uncertain" || page.orientation?.status !== "uncertain"
  ).map((code) =>
    Object.hasOwn(noticeLabels, code) ? noticeLabels[code] : "Une limite de lecture a été signalée sur cette page."
  ))];

  return <section className="ocr-preview" aria-label="Aperçu OCR local" aria-busy={busy}>
    <h3>Aperçu OCR local</h3>
    <p>Le texte peut être incomplet ou erroné, même si la lecture paraît correcte.
      Comparez-le à la page d’origine. Aucun export ni pseudonymisation n’est disponible depuis cet aperçu.</p>
    <div className="ocr-toolbar">
      <button type="button" className="button" disabled={busy || !onPage || page.page === 0} onClick={() => onPage?.(page.page - 1)}>Page précédente</button>
      <span role="status">Page {page.page + 1} sur {page.pageCount}</span>
      <button type="button" className="button" disabled={busy || !onPage || page.page + 1 >= page.pageCount} onClick={() => onPage?.(page.page + 1)}>Page suivante</button>
      <button type="button" className="button" disabled={busy} onClick={onClose}>Fermer l’aperçu OCR</button>
    </div>
    <div aria-live="polite">
      {page.pageKind && <p>Type de page : {pageLabels[page.pageKind] ?? pageLabels.indeterminate}.</p>}
      {page.coverage === "not_processed" ? <p><strong>Page non traitée.</strong> L’aperçu ne fournit pas de transcription exploitable.</p>
        : page.coverage === "needs_review" && <p><strong>Lecture à vérifier.</strong> Des lignes ou des données sensibles peuvent manquer.</p>}
      {page.structure?.layout && layoutLabels[page.structure.layout] && <p>{layoutLabels[page.structure.layout]}</p>}
      {page.structure?.notices?.includes("analysisLimit") && <p>L’analyse de la mise en page a atteint une limite.</p>}
      {page.structure?.notices?.includes("invalidGeometry") && <p>Certaines zones n’ont pas pu être localisées.</p>}
      {showsOrientation && page.orientation && <p>{rotationMessage(page.orientation)}</p>}
      {notices.length > 0 && <ul aria-label="Limites de lecture">{notices.map((notice) => <li key={notice}>{notice}</li>)}</ul>}
    </div>
    {canRotate && <div className="ocr-toolbar ocr-rotation">
      <label htmlFor={rotationId}>Rotation de lecture</label>
      <select id={rotationId} value={String(pendingRotation)} disabled={busy} aria-describedby={rotationId + "-help"}
        onChange={(event) => {
          const option = rotationOptions.find(([value]) => String(value) === event.target.value);
          if (option) setChoice({ page, rotation: option[0] });
        }}>
        {rotationOptions.map(([value, name]) => <option key={value} value={String(value)}>{name}</option>)}
      </select>
      <button type="button" className="button" disabled={busy}
        onClick={() => {
          setCorrections(null);
          setHandwritten(null);
          onRotation(pendingRotation === "auto" ? undefined : pendingRotation);
        }}>Relancer la lecture</button>
    </div>}
    {canRotate && <p id={rotationId + "-help"}>La rotation modifie la lecture, pas l’image affichée.</p>}
    <div className="ocr-columns">
      <div className="ocr-image">
        {page.image ? <>
          <img src={"data:image/png;base64," + page.image} alt={`Vue d’origine de la page ${page.page + 1}`} />
          {bounds && <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
            <rect x={bounds[0]} y={bounds[1]} width={bounds[2] - bounds[0]} height={bounds[3] - bounds[1]}
              fill="none" stroke="#ad4223" strokeWidth="2" vectorEffect="non-scaling-stroke" />
          </svg>}
        </> : <p>Aucune image disponible pour cette page.</p>}
      </div>
      <div className="ocr-lines" aria-label="Lignes reconnues">
        {page.lines.length === 0 && page.coverage !== "not_processed" &&
          <p role="status">Aucune ligne repérée. Cela ne veut pas dire que la page est vide.</p>}
        {page.lines.map(({ text }, i) => {
          const source = page.structure?.lines[i]?.source;
          return <button key={i} type="button" className="button"
            disabled={busy} aria-pressed={i === selectedLine}
            onClick={() => setSelected(i === selectedLine ? null : { page, line: i })}>
            {localHandwritten?.lines.has(i) ? handwrittenMarker : (text.trim() || "Zone repérée, lecture impossible")}
            {source && <>{" "}<small className="ocr-line-source">{source === "native" ? "Texte natif" : "Lu par OCR"}</small></>}
          </button>;
        })}
      </div>
    </div>
    {editableLine && selectedLine !== null && <div className="ocr-local-correction">
      <button type="button" className="button" disabled={busy}
        onClick={() => updateHandwritten(selectedLine)}>
        {selectedAsHandwritten ? "Rétablir la lecture OCR" : "Marquer cette zone comme manuscrite"}
      </button>
      {selectedAsHandwritten ? <p role="status">Zone manuscrite non transcrite. L’original reste visible pour vérification.</p> : <>
      <label htmlFor={correctionId}>Correction temporaire de la ligne OCR</label>
      <p>Texte lu : {editableLine.text.trim() || "aucun texte reconnu"}</p>
      <textarea id={correctionId} aria-describedby={correctionId + "-help"} rows={2}
        disabled={busy} autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
        value={currentCorrections?.get(selectedLine) ?? editableLine.text}
        onChange={(event) => {
          const value = event.target.value;
          setCorrections((current) => {
            const lines = new Map(current?.page === page ? current.lines : undefined);
            if (value === editableLine.text) lines.delete(selectedLine);
            else lines.set(selectedLine, value);
            return lines.size ? { page, lines } : null;
          });
        }} />
      <p id={correctionId + "-help"}>Ce brouillon reste dans cet aperçu. Il est effacé quand vous changez de page,
        relancez la lecture ou fermez l’aperçu. Il n’est ni enregistré ni exporté.</p>
      </>}
    </div>}
    {page.image && page.pageKind !== "native" && page.coverage !== "not_processed" &&
      <div className="ocr-local-correction">
        <button type="button" className="button" disabled={busy}
          onClick={() => updateHandwritten(null)}>
          {localHandwritten?.unlocated ? "Retirer le signalement de la page" : "Signaler du manuscrit non repéré"}
        </button>
        {localHandwritten?.unlocated && <p role="status">{handwrittenMarker} Page {page.page + 1}, emplacement à vérifier.</p>}
        {localHandwritten && <p>Les signalements sont temporaires. Rien n’est modifié, enregistré ou exporté.</p>}
      </div>}
  </section>;
}
