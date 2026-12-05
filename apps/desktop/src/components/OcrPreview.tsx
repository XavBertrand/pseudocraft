import { useEffect, useId, useRef, useState } from "react";
import type { OcrApprovalPage, OcrPreviewPage, OcrRotation } from "../types/workspace";

const pageLabels: Record<NonNullable<OcrPreviewPage["pageKind"]>, string> = {
  native: "Texte natif", scanned: "Page scannée", mixed: "Texte natif et image", indeterminate: "Type indéterminé",
};
const rotationOptions: ReadonlyArray<["auto" | OcrRotation, string]> = [
  ["auto", "Automatique"], [0, "0° (sans rotation)"], [90, "90° vers la gauche"],
  [180, "180°"], [270, "90° vers la droite (270°)"],
];
const handwrittenMarker = "[ZONE MANUSCRITE NON TRANSCRITE]";
const unreadableMarker = "[PASSAGE ILLISIBLE NON TRANSCRIT]";
const pageOmittedMarker = "[PAGE NON TRANSCRITE]";

type PageDraft = Omit<OcrApprovalPage, "resolution"> & {
  resolution?: OcrApprovalPage["resolution"];
};

function usefulWarnings(page: OcrPreviewPage) {
  const has = (code: string) => page.notices?.includes(code);
  const structure = page.structure?.notices ?? [];
  const warnings: string[] = [];
  if (!page.image) warnings.push("L’original ne peut pas être affiché. Cette page ne peut pas être confirmée comme transcrite.");
  else if (page.coverage === "not_processed" || !page.lines.some(({ text }) => text.trim())) {
    warnings.push("Aucun texte exploitable n’a été lu. Vérifiez la page et complétez le texte à la main.");
  } else if (has("unreadable_lines") || has("empty_raster_transcript") || has("recognition_unavailable")
    || has("raster_budget") || has("page_not_admitted") || structure.includes("unreadableRegion")) {
    warnings.push("Des passages n’ont pas été lus. Complétez-les ou signalez-les dans le texte.");
  }
  if (page.image && (has("mixed_raster_only") || has("native_unverified"))) {
    warnings.push("Comparez aussi le texte imprimé à l’original, y compris le texte présent dans les images.");
  }
  if (page.orientation?.status === "uncertain" || has("rotation_uncertain")) {
    warnings.push("Vérifiez le sens de lecture. Si besoin, tournez la page et relancez la lecture.");
  }
  if ((page.structure?.layout && page.structure.layout !== "lines") || structure.includes("ambiguousLayout")) {
    warnings.push("Vérifiez l’ordre des colonnes et à quelle ligne appartiennent les valeurs des tableaux.");
  }
  if (page.image && (has("raster_reduced_resolution") || structure.includes("analysisLimit") || structure.includes("invalidGeometry"))) {
    warnings.push("Certains détails peuvent manquer. Comparez les petits caractères à l’original.");
  }
  return warnings;
}

export function OcrPreview({ page, busy, onPage, onRotation, onContinue, onClose }: {
  page: OcrPreviewPage;
  busy: boolean;
  onPage?: (page: number) => void;
  onRotation?: (rotation: "auto" | OcrRotation) => Promise<boolean>;
  onContinue?: (pages: OcrApprovalPage[]) => void;
  onClose: () => void;
}) {
  const editorId = useId();
  const pageId = useId();
  const rotationId = useId();
  const editor = useRef<HTMLTextAreaElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => { title.current?.focus(); }, []);
  const [drafts, setDrafts] = useState<Record<number, PageDraft>>({});
  const [showZones, setShowZones] = useState(false);
  const [choice, setChoice] = useState<{ pageVersion: number; rotation: "auto" | OcrRotation } | null>(null);
  const [rerunConfirmed, setRerunConfirmed] = useState<number | null>(null);
  const [omitConfirmed, setOmitConfirmed] = useState<number | null>(null);
  const [closeConfirmed, setCloseConfirmed] = useState(false);

  const initialText = page.lines.map(({ text }) => text).join("\n");
  const cached = drafts[page.page];
  const draft = cached?.pageVersion === page.pageVersion ? cached : undefined;
  const text = draft?.text ?? initialText;
  const resolution = draft?.resolution;
  const update = (nextText: string, nextResolution?: OcrApprovalPage["resolution"]) =>
    setDrafts((all) => ({ ...all, [page.page]: { page: page.page, pageVersion: page.pageVersion, text: nextText, resolution: nextResolution } }));
  const verified = Object.values(drafts).filter((entry) =>
    entry.page >= 0 && entry.page < page.pageCount && (entry.page !== page.page || entry.pageVersion === page.pageVersion) && entry.resolution !== undefined);
  const allVerified = verified.length === page.pageCount && page.pageCount > 0;
  const omissionCount = verified.filter((entry) => entry.resolution === "omitted").length;
  const hasText = verified.some((entry) => entry.resolution === "transcribed" && entry.text.trim());
  const ready = allVerified && hasText;
  const warnings = usefulWarnings(page);
  const zones = page.lines.filter(({ text, bounds: [left, top, right, bottom] }) =>
    !text.trim() && [left, top, right, bottom].every((n) => Number.isFinite(n) && n >= 0 && n <= 1)
    && left < right && top < bottom);
  const rotation = choice?.pageVersion === page.pageVersion ? choice.rotation
    : page.orientation?.status === "manual" ? page.orientation.applied : "auto";
  const canRotate = onRotation && page.image && page.orientation &&
    (page.pageKind !== "native" || page.notices?.includes("native_unverified"));
  const changed = Boolean(draft && (draft.text !== initialText || draft.resolution));
  const canTranscribe = Boolean(page.image);
  const revisit = (to: number) => {
    setChoice(null);
    setRerunConfirmed(null);
    setOmitConfirmed(null);
    setCloseConfirmed(false);
    onPage?.(to);
  };

  function markPassage(label: string) {
    const field = editor.current;
    if (!field) return;
    const start = field.selectionStart;
    const end = field.selectionEnd;
    // Replace only what the person explicitly selected. For a caret-only
    // action, put a neutral marker on a new line without removing print.
    const marker = start === end
      ? (start && text[start - 1] !== "\n" ? "\n" : "") + label
        + (start < text.length && text[start] !== "\n" ? "\n" : "")
      : label;
    update(text.slice(0, start) + marker + text.slice(end));
    field.focus();
  }

  return <section className="ocr-preview" aria-label="Vérifier le texte du document" aria-busy={busy}>
    <header className="ocr-header">
      <div>
        <p className="eyebrow">01 / Préparer le document</p>
        <h3 ref={title} tabIndex={-1}>Vérifier le texte du document</h3>
        <p>Comparez les deux versions et corrigez le texte avant de passer à la pseudonymisation. L’original ne change pas.</p>
      </div>
      <button type="button" className="button" disabled={busy} onClick={() => {
        if (Object.keys(drafts).length && !closeConfirmed) setCloseConfirmed(true);
        else onClose();
      }}>{closeConfirmed ? "Quitter et perdre les corrections" : "Fermer la vérification"}</button>
    </header>

    <nav className="ocr-toolbar ocr-pagination" aria-label="Pages du document">
      <button type="button" className="button" disabled={busy || !onPage || page.page === 0} onClick={() => revisit(page.page - 1)}>Page précédente</button>
      <label htmlFor={pageId} className="sr-only">Choisir une page</label>
      <select id={pageId} value={page.page} disabled={busy || !onPage || page.pageCount < 2}
        onChange={(event) => revisit(Number(event.currentTarget.value))}>
        {Array.from({ length: page.pageCount }, (_, index) => {
          const status = index === page.page ? resolution : drafts[index]?.resolution;
          return <option key={index} value={index}>
            Page {index + 1}{status === "omitted" ? " · écartée" : status === "transcribed" ? " · vérifiée" : ""}
          </option>;
        })}
      </select>
      <button type="button" className="button" disabled={busy || !onPage || page.page + 1 >= page.pageCount} onClick={() => revisit(page.page + 1)}>Page suivante</button>
      <div className="ocr-page-status" role="status">
        Page {page.page + 1} sur {page.pageCount} · {verified.length - omissionCount}/{page.pageCount} vérifiées
        {omissionCount > 0 && ` · ${omissionCount} écartée${omissionCount > 1 ? "s" : ""}`}
      </div>
    </nav>

    {warnings.length > 0 && <aside className="ocr-warnings" aria-label="Points à vérifier sur cette page">
      <strong>Points à vérifier</strong>
      <ul>{warnings.map((warning) => <li key={warning}>{warning}</li>)}</ul>
    </aside>}

    <div className="ocr-columns">
      <div className="ocr-pane">
        <h4>Document original</h4>
        <div className="ocr-image">
          {page.image ? <>
            <img src={"data:image/png;base64," + page.image} alt={`Vue d’origine de la page ${page.page + 1}`} />
            {showZones && zones.length > 0 && <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
              {zones.map(({ bounds: [x, y, x1, y1] }, i) => <rect key={i} x={x} y={y} width={x1 - x} height={y1 - y}
                fill="rgba(169, 80, 29, .17)" stroke="#ad4223" strokeWidth="2" vectorEffect="non-scaling-stroke" />)}
            </svg>}
          </> : <p>Aucune image disponible pour cette page.</p>}
        </div>
        {page.image && zones.length > 0 && <button type="button" className="text-button" aria-pressed={showZones} onClick={() => setShowZones(!showZones)}>
          {showZones ? "Masquer les zones à vérifier" : `Afficher les zones à vérifier (${zones.length})`}
        </button>}
        {canRotate && <details className="ocr-disclosure">
          <summary>Tourner la page</summary>
          <div className="ocr-toolbar ocr-rotation">
            <label htmlFor={rotationId}>Rotation de lecture</label>
            <select id={rotationId} value={String(rotation)} disabled={busy}
              onChange={(event) => {
                const option = rotationOptions.find(([value]) => String(value) === event.currentTarget.value);
                if (option) setChoice({ pageVersion: page.pageVersion, rotation: option[0] });
                setRerunConfirmed(null);
              }}>
              {rotationOptions.map(([value, name]) => <option key={value} value={String(value)}>{name}</option>)}
            </select>
            <button type="button" className="button" disabled={busy} onClick={() => {
              if (changed && rerunConfirmed !== page.pageVersion) { setRerunConfirmed(page.pageVersion); return; }
              setRerunConfirmed(null);
              void onRotation(rotation).then((success) => {
                if (!success) return;
                setDrafts((all) => {
                  const rest = { ...all };
                  delete rest[page.page];
                  return rest;
                });
              });
            }}>{rerunConfirmed === page.pageVersion ? "Relire et perdre les corrections de cette page" : "Relancer la lecture"}</button>
          </div>
          <small>La rotation change la lecture, pas le fichier original.</small>
        </details>}
      </div>
      <div className="ocr-pane ocr-text-pane">
        <h4><label htmlFor={editorId}>Texte reconnu</label></h4>
        <textarea id={editorId} ref={editor} rows={16} disabled={busy || !onContinue || !canTranscribe || resolution === "omitted"}
          value={resolution === "omitted" ? pageOmittedMarker : text}
          autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
          placeholder="Saisissez le texte que vous voyez dans l’original."
          onChange={(event) => update(event.currentTarget.value)} />
        {onContinue && canTranscribe && resolution !== "omitted" && <>
          <div className="ocr-marker-tools">
            <button type="button" className="text-button" disabled={busy} onClick={() => markPassage(handwrittenMarker)}>Signaler un passage manuscrit non transcrit</button>
            {warnings.length > 0 && <button type="button" className="text-button" disabled={busy} onClick={() => markPassage(unreadableMarker)}>Signaler un passage illisible</button>}
          </div>
          <small>Sélectionnez un passage à remplacer, ou placez le curseur où insérer le signalement.</small>
        </>}
      </div>
    </div>

    {onContinue && <div className="ocr-review-actions">
      {resolution === "omitted" ? <>
        <p role="status">Page laissée de côté. Le document final indiquera qu’elle n’a pas été transcrite.</p>
        <button type="button" className="button" disabled={busy} onClick={() => update(text)}>Reprendre cette page</button>
      </> : <>
        {canTranscribe && <label className="ocr-attestation">
          <input type="checkbox" checked={resolution === "transcribed"} disabled={busy || !text.trim()}
            onChange={(event) => update(text, event.currentTarget.checked ? "transcribed" : undefined)} />
          <span>J’ai comparé cette page à l’original. Le texte est corrigé, et les passages non transcrits sont signalés.</span>
        </label>}
        {canTranscribe && !text.trim() && <small>Ajoutez le texte de la page ou signalez qu’elle n’est pas transcrite.</small>}
        <details className="ocr-disclosure">
          <summary>Laisser cette page de côté</summary>
          <p>Si la page ne peut pas être vérifiée, remplacez-la par un signalement. Son texte et son image ne seront pas exportés.</p>
          <button type="button" className="button" disabled={busy} onClick={() => {
            if (omitConfirmed !== page.pageVersion) { setOmitConfirmed(page.pageVersion); return; }
            update(text, "omitted");
            setOmitConfirmed(null);
          }}>{omitConfirmed === page.pageVersion ? "Confirmer l’omission de cette page" : "Omettre cette page du résultat"}</button>
        </details>
      </>}
      <button type="button" className="button primary" disabled={busy || !ready}
        onClick={() => onContinue(verified.sort((a, b) => a.page - b.page).map(({ page, pageVersion, text, resolution }) => ({
          page, pageVersion, text: resolution === "omitted" ? "" : text, resolution: resolution!,
        })))}>Continuer vers la pseudonymisation</button>
      {!allVerified && <small>Vérifiez chaque page ou signalez explicitement celles à laisser de côté.</small>}
      {allVerified && !hasText && <small>Il faut au moins une page avec du texte vérifié pour continuer.</small>}
    </div>}

    <details className="ocr-disclosure ocr-diagnostics">
      <summary>Diagnostic de lecture</summary>
      <dl>
        {page.pageKind && <><dt>Type de page</dt><dd>{pageLabels[page.pageKind]}</dd></>}
        {page.coverage && <><dt>Couverture</dt><dd>{page.coverage}</dd></>}
        {page.orientation && <><dt>Rotation appliquée</dt><dd>{page.orientation.applied}° ({page.orientation.status})</dd></>}
        {page.orientation?.confidence != null && <><dt>Confiance de l’orientation</dt><dd>{page.orientation.confidence}</dd></>}
        {page.structure?.layout && <><dt>Mise en page</dt><dd>{page.structure.layout}</dd></>}
        {page.notices && page.notices.length > 0 && <><dt>Alertes de lecture</dt><dd>{page.notices.join(", ")}</dd></>}
        {page.structure?.notices && page.structure.notices.length > 0 && <><dt>Alertes de mise en page</dt><dd>{page.structure.notices.join(", ")}</dd></>}
      </dl>
    </details>
  </section>;
}
