import { Fragment, useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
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

const tatrIssues: Record<string, string> = {
  overlappingRegions: "Plusieurs régions se chevauchent.",
  invalidCrop: "Impossible de recadrer la région.",
  structureUnavailable: "Le modèle n’a pas pu lire la structure.",
  invalidGrid: "Lignes, colonnes ou fusions incohérentes.",
  textCrossesCells: "Des lignes de texte traversent plusieurs cellules.",
  unreadableText: "Une ligne de texte est illisible.",
  uncoveredRows: "Le texte ne couvre pas toutes les lignes du tableau.",
  unverifiedBorders: "Certaines bordures détectées ne concordent pas avec l’image.",
  unverifiedEmptyCell: "Une cellule sans texte attribué contient des marques visibles.",
  unverifiedQuantities: "Certaines quantités restent à vérifier dans le PDF original.",
  unverifiedPositionedText: "Le texte positionné ne confirme pas la séparation des cellules.",
  noCellText: "Aucun texte n’a pu être attribué à cette proposition.",
};

function tableReviewLabel(result: NonNullable<OcrPreviewPage["tableReview"]>) {
  switch (result.status) {
    case "notNeeded": return "Non sollicité";
    case "geometry": return "Non sollicité : grille géométrique retenue";
    case "unsupportedOrientation": return "Non sollicité pour cette orientation";
    case "modelMissing": return "Modèle local absent";
    case "modelInvalid": return "Modèle local invalide ou non chargeable";
    case "noTable": return `Exécuté (${result.attempts} essai(s)) : aucune grille exploitable`;
    case "inferenceFailed": return `Échec du moteur (${result.attempts} essai(s))`;
    case "unverifiedCells": return `Grille proposée (${result.rows} × ${result.columns}), associations non vérifiées`;
    case "reconstructed": return `Grille proposée (${result.rows} × ${result.columns}) : ${result.assigned} cellules renseignées, dont ${result.native} avec texte natif`;
  }
}

const tableAttemptRegions: Record<string, string> = {
  contentBand: "zone de contenu", textExtent: "zone de texte", fullPage: "page entière",
  predictedTable: "recadrage du tableau proposé",
  alignedRows: "rangées aux colonnes récurrentes",
};

const tableAttemptReasons: Record<string, string> = {
  imageUnavailable: "image indisponible",
  runtimeFailure: "échec de l’inférence",
  invalidOutput: "sortie du modèle invalide",
  noCellTokens: "le modèle ne propose aucune cellule",
  unexpectedTableToken: "séquence de structure inattendue",
  truncatedStructure: "structure interrompue avant sa fermeture",
  gridLimit: "grille au-delà des limites prises en charge (32 lignes, 12 colonnes)",
  tableTooSmall: "grille trop petite pour être vérifiée (moins de 3 lignes ou 2 colonnes)",
  incompleteRows: "rangées de largeurs incompatibles après prise en compte des fusions",
  invalidSpan: "fusion mal formée, superposée ou au-delà de la dernière rangée",
  missingMergedBox: "boîte manquante pour une cellule fusionnée",
  missingRowBox: "pas de boîte indépendante pour établir la position d’une rangée",
  missingColumnBox: "pas de boîte indépendante pour établir la position d’une colonne",
  weakTokens: "structure proposée avec une confiance insuffisante",
  invalidCellBoxes: "coordonnées de cellules absentes ou incompatibles",
  rowOrder: "ordre des lignes incohérent",
  columnOrder: "colonnes ou fusions incompatibles avec les positions",
  independentColumns: "la page ressemble à des colonnes indépendantes",
  unreadableRegion: "passage illisible dans le tableau",
  multipleOwners: "plusieurs fragments revendiquent la même cellule",
  conflictingText: "désaccord entre texte PDF et OCR",
  unmatchedText: "texte non rattaché à une cellule sans ambiguïté",
  insufficientSupport: "pas assez de cellules corroborées",
};

const ocrFailures = [
  ["ocr_detection_budget", "Limite atteinte pendant la détection des zones de texte."],
  ["ocr_recognition_budget", "Limite atteinte pendant la reconnaissance des lignes."],
  ["ocr_model_unavailable", "Modèle OCR indisponible."],
  ["ocr_execution_failed", "Erreur pendant la lecture automatique."],
  ["recognition_unavailable", "La lecture automatique n’a pas abouti."],
] as const;

function ocrFailure(page: OcrPreviewPage) {
  return ocrFailures.find(([code]) => page.notices?.includes(code));
}

function usefulWarnings(page: OcrPreviewPage) {
  const has = (code: string) => page.notices?.includes(code);
  const structure = page.structure?.notices ?? [];
  const warnings: string[] = [];
  const failure = ocrFailure(page);
  const hasText = page.lines.some(({ text }) => text.trim());
  if (!page.image) warnings.push("L’original ne peut pas être affiché. Laissez cette page de côté pour continuer.");
  else if (failure) {
    const [code] = failure;
    if (code === "ocr_detection_budget" || code === "ocr_recognition_budget") {
      warnings.push("La lecture automatique a atteint sa limite sur cette page. Vérifiez le texte et complétez-le avant de continuer.");
    } else if (code === "ocr_model_unavailable") {
      warnings.push("Le modèle de lecture n’est pas disponible. Vérifiez les modèles locaux avant de réessayer.");
    } else {
      warnings.push("La lecture automatique a échoué. Vérifiez l’original et complétez le texte avant de continuer.");
    }
    if (has("ocr_partial_result")) warnings.push("Le texte affiché ne couvre qu’une partie de la page.");
  } else if (has("unreadable_lines") || structure.includes("unreadableRegion") || has("ocr_partial_result")
    || (has("empty_raster_transcript") && hasText)) {
    warnings.push(hasText
      ? "Des passages n’ont pas été lus. Complétez-les ou signalez-les dans le texte."
      : "Des zones ont été détectées, mais leur texte n’a pas pu être lu. Vérifiez l’original.");
  } else if (page.coverage === "not_processed" || !hasText) {
    warnings.push("Aucun texte exploitable n’a été lu. Vérifiez la page et complétez le texte à la main.");
  }
  if (page.image && (has("mixed_raster_only") || has("native_unverified"))) {
    warnings.push("Comparez aussi le texte imprimé à l’original, y compris le texte présent dans les images.");
  }
  if (structure.includes("conflictingSources")) {
    warnings.push("La lecture automatique et le texte du PDF ne concordent pas partout. Comparez les passages concernés à l’original.");
  }
  if (page.orientation?.status === "uncertain" || has("rotation_uncertain")) {
    warnings.push("Vérifiez le sens de lecture. Si besoin, tournez la page et relancez la lecture.");
  }
  if ((page.structure?.layout && page.structure.layout !== "lines") || structure.includes("ambiguousLayout")) {
    warnings.push("Vérifiez l’ordre des colonnes et à quelle ligne appartiennent les valeurs des tableaux.");
  }
  if (page.tableReview?.status === "unverifiedCells") {
    warnings.push("Le tableau n’a pas pu être reconstitué de façon fiable. Son texte reste disponible sans grille.");
  }
  if (page.image && (has("raster_reduced_resolution") || structure.includes("analysisLimit") || structure.includes("invalidGeometry"))) {
    warnings.push("Certains détails peuvent manquer. Comparez les petits caractères à l’original.");
  }
  return warnings;
}

export function OcrPreview({ page, busy, preparing, onPage, onRotation, onContinue, onClose }: {
  page: OcrPreviewPage;
  busy: boolean;
  preparing: boolean;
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
  const [drafts, setDrafts] = useState<Record<number, OcrApprovalPage>>({});
  const [tab, setTab] = useState<"comparison" | "options">("comparison");
  const tabsId = useId();
  const [showZones, setShowZones] = useState(false);
  const [choice, setChoice] = useState<{ pageVersion: number; rotation: "auto" | OcrRotation } | null>(null);
  const [rerunConfirmed, setRerunConfirmed] = useState<number | null>(null);
  const [omitConfirmed, setOmitConfirmed] = useState<number | null>(null);
  const [closeConfirmed, setCloseConfirmed] = useState(false);

  const lines = page.lines.map(({ text }) => text.trim() ? text : unreadableMarker);
  if (!lines.includes(unreadableMarker) && (page.notices?.includes("unreadable_lines")
      || page.structure?.notices?.includes("unreadableRegion"))) lines.push(unreadableMarker);
  const initialText = page.pageKind === "native" && page.structure?.coverage === "verifiedNative"
    ? page.structure.text ?? lines.join("\n") : lines.join("\n");
  const cached = drafts[page.page];
  const draft = cached?.pageVersion === page.pageVersion ? cached : undefined;
  const text = draft?.text ?? initialText;
  const resolution = draft?.resolution;
  const update = (nextText: string, nextResolution: OcrApprovalPage["resolution"] = "transcribed") =>
    setDrafts((all) => {
      const updated = { ...all };
      if (nextText === initialText && nextResolution !== "omitted") delete updated[page.page];
      else updated[page.page] = { page: page.page, pageVersion: page.pageVersion, text: nextText, resolution: nextResolution };
      return updated;
    });
  const overrides = Object.values(drafts);
  const omissions = overrides.filter((entry) => entry.resolution === "omitted").length;
  const invalid = overrides.some((entry) => entry.resolution === "transcribed" && !entry.text.trim());
  const failure = ocrFailure(page);
  const needsTranscription = Boolean(failure || page.notices?.includes("ocr_partial_result"));
  const ready = !invalid && omissions !== page.pageCount &&
    (resolution === "omitted" || Boolean(page.image && (draft ? text.trim()
      : !needsTranscription && page.lines.some(({ text }) => text.trim()))));
  const tabKeys = ["comparison", "options"] as const;
  const selectTab = (next: typeof tabKeys[number]) => setTab(next);
  const keyboardTab = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "Home" ? "comparison" : event.key === "End" ? "options"
      : tab === "comparison" ? "options" : "comparison";
    selectTab(next);
    document.getElementById(`${tabsId}-${next}`)?.focus();
  };
  const warnings = usefulWarnings(page);
  const zones = page.lines.filter(({ text, bounds: [left, top, right, bottom] }) =>
    !text.trim() && [left, top, right, bottom].every((n) => Number.isFinite(n) && n >= 0 && n <= 1)
    && left < right && top < bottom);
  const rotation = choice?.pageVersion === page.pageVersion ? choice.rotation
    : page.orientation?.status === "manual" ? page.orientation.applied : "auto";
  const canRotate = onRotation && page.image && page.orientation &&
    (page.pageKind !== "native" || page.notices?.includes("native_unverified"));
  const tables = page.tableHints ?? [];
  const changed = Boolean(draft);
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
    selectTab("comparison");
    requestAnimationFrame(() => field.focus());
  }

  return <section className="ocr-preview" aria-label="Vérifier le texte du document" aria-busy={busy}>
    <header className="ocr-header">
      <div>
        <p className="eyebrow">01 / Préparer le document</p>
        <h3 ref={title} tabIndex={-1}>Vérifier le texte du document</h3>
        <p>{needsTranscription
          ? "Vérifiez l’original et transcrivez les passages manquants, ou écartez la page. L’original ne change pas."
          : "Vous pouvez comparer et corriger le texte, ou utiliser directement la lecture proposée. L’original ne change pas."}</p>
      </div>
      <button type="button" className="button" disabled={busy} onClick={() => {
        if (Object.keys(drafts).length && !closeConfirmed) setCloseConfirmed(true);
        else onClose();
      }}>{closeConfirmed ? "Quitter et perdre les corrections" : "Fermer la vérification"}</button>
    </header>

    <div className="ocr-command-bar">
      <div className="work-nav ocr-tabs" role="tablist" aria-label="Vue du document">
        {tabKeys.map((key) => <button key={key} type="button" role="tab" id={`${tabsId}-${key}`}
          aria-controls={`${tabsId}-${key}-panel`} aria-selected={tab === key} tabIndex={tab === key ? 0 : -1}
          onClick={() => selectTab(key)} onKeyDown={keyboardTab}>
          {key === "comparison" ? "Comparaison" : "Détails et options"}
        </button>)}
      </div>
      {onContinue && <button type="button" className="button primary" disabled={busy || !ready}
        onClick={() => onContinue(overrides.map((entry) => entry.resolution === "omitted" ? { ...entry, text: "" } : entry))}>
        {preparing ? "Préparation du document…" : "Pseudonymiser le document"}
      </button>}
    </div>

    {preparing && <p role="status"><progress aria-label="Préparation du document" /> Lecture des pages restantes et détection des informations à remplacer.</p>}
    <nav className="ocr-toolbar ocr-pagination" aria-label="Pages du document">
      <button type="button" className="button" disabled={busy || !onPage || page.page === 0} onClick={() => revisit(page.page - 1)}>Page précédente</button>
      <label htmlFor={pageId} className="sr-only">Choisir une page</label>
      <select id={pageId} value={page.page} disabled={busy || !onPage || page.pageCount < 2}
        onChange={(event) => revisit(Number(event.currentTarget.value))}>
        {Array.from({ length: page.pageCount }, (_, index) => {
          const status = index === page.page ? resolution : drafts[index]?.resolution;
          return <option key={index} value={index}>
            Page {index + 1}{status === "omitted" ? " · écartée" : status === "transcribed" ? " · corrigée" : ""}
          </option>;
        })}
      </select>
      <button type="button" className="button" disabled={busy || !onPage || page.page + 1 >= page.pageCount} onClick={() => revisit(page.page + 1)}>Page suivante</button>
      <div className="ocr-page-status" role="status">
        Page {page.page + 1} sur {page.pageCount}
        {omissions > 0 && ` · ${omissions} écartée${omissions > 1 ? "s" : ""}`}
      </div>
    </nav>

    {warnings.length > 0 && <aside className="ocr-warnings" aria-label="Points à vérifier sur cette page">
      <strong>Points à vérifier</strong>
      <ul>{warnings.map((warning) => <li key={warning}>{warning}</li>)}</ul>
    </aside>}

    {invalid && <p className="feedback error" role="status">Une correction a laissé une page vide. Complétez cette page ou laissez-la explicitement de côté.</p>}
    <div role="tabpanel" id={`${tabsId}-comparison-panel`} aria-labelledby={`${tabsId}-comparison`} hidden={tab !== "comparison"}>
    <div className="ocr-columns">
      <div className="ocr-pane">
        <h4>Document original</h4>
        <div className="ocr-image-scroll"><div className="ocr-image">
          {page.image ? <>
            <img src={"data:image/png;base64," + page.image} alt={`Vue d’origine de la page ${page.page + 1}`} />
            {showZones && zones.length > 0 && <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
              {zones.map(({ bounds: [x, y, x1, y1] }, i) => <rect key={i} x={x} y={y} width={x1 - x} height={y1 - y}
                fill="rgba(169, 80, 29, .17)" stroke="#ad4223" strokeWidth="2" vectorEffect="non-scaling-stroke" />)}
            </svg>}
          </> : <p>Aucune image disponible pour cette page.</p>}
        </div></div>
        {page.image && zones.length > 0 && <button type="button" className="text-button" aria-pressed={showZones} onClick={() => setShowZones(!showZones)}>
          {showZones ? "Masquer les zones à vérifier" : `Afficher les zones à vérifier (${zones.length})`}
        </button>}
      </div>
      <div className="ocr-pane ocr-text-pane">
        <h4><label htmlFor={editorId}>Texte reconnu</label></h4>
        <textarea id={editorId} ref={editor} rows={16} disabled={busy || !onContinue || !canTranscribe || resolution === "omitted"}
          value={resolution === "omitted" ? pageOmittedMarker : text}
          autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
          placeholder="Saisissez le texte que vous voyez dans l’original."
          onChange={(event) => update(event.currentTarget.value)} />
      </div>
    </div>
    </div>
    <div role="tabpanel" id={`${tabsId}-options-panel`} aria-labelledby={`${tabsId}-options`} hidden={tab !== "options"} className="ocr-options">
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
      {onContinue && canTranscribe && resolution !== "omitted" && <>
        <div className="ocr-marker-tools">
          <button type="button" className="text-button" disabled={busy} onClick={() => markPassage(handwrittenMarker)}>Signaler un passage manuscrit non transcrit</button>
          <button type="button" className="text-button" disabled={busy} onClick={() => markPassage(unreadableMarker)}>Signaler un passage illisible</button>
        </div>
        <small>Dans Comparaison, sélectionnez le passage à remplacer, ou placez le curseur où insérer le signalement.</small>
      </>}
      {onContinue && (resolution === "omitted" ? <>
        <p role="status">Page laissée de côté. Le document final indiquera qu’elle n’a pas été transcrite.</p>
        <button type="button" className="button" disabled={busy} onClick={() => update(text)}>Reprendre cette page</button>
      </> : <details className="ocr-disclosure">
        <summary>Laisser cette page de côté</summary>
        <p>Son texte et son image ne seront pas exportés. Seul un signalement sera conservé.</p>
        <button type="button" className="button" disabled={busy} onClick={() => {
          if (omitConfirmed !== page.pageVersion) { setOmitConfirmed(page.pageVersion); return; }
          update(text, "omitted");
          setOmitConfirmed(null);
        }}>{omitConfirmed === page.pageVersion ? "Confirmer l’omission de cette page" : "Omettre cette page du résultat"}</button>
      </details>)}
    {resolution !== "omitted" && text === initialText && tables.map((table, tableIndex) => (
      <details className="ocr-disclosure" key={tableIndex}>
        <summary>{tables.length === 1 ? "Aperçu du tableau" : `Aperçu du tableau ${tableIndex + 1}`}</summary>
        {table.method === "tatrCandidate" ? (
          <p>Proposition expérimentale Table Transformer, non vérifiée. Elle n’est pas utilisée pour l’export.</p>
        ) : (
          <p>Structure proposée, à comparer avec l’original. Seule une structure vérifiée peut être reprise dans l’export.</p>
        )}
        <div style={{ overflowX: "auto" }}>
          <table aria-label={tables.length === 1 ? "Proposition de structure du tableau" : `Proposition de structure du tableau ${tableIndex + 1}`}>
            <tbody>{(table.cells ?? table.rows.map((row) => row.map((line) => page.lines[line]?.text ?? null))).map((row, i) => <tr key={i}>
              {row.map((line, j) => <td key={j} rowSpan={table.spans?.[i]?.[j]?.[0]}
                colSpan={table.spans?.[i]?.[j]?.[1]} style={{ border: "1px solid currentColor", padding: "0.35rem", whiteSpace: "pre-line" }}>
                {line ?? "Non renseignée"}
              </td>)}
            </tr>)}</tbody>
          </table>
        </div>
      </details>
    ))}
    <details className="ocr-disclosure ocr-diagnostics">
      <summary>Diagnostic de lecture</summary>
      <dl>
        {page.pageKind && <><dt>Type de page</dt><dd>{pageLabels[page.pageKind]}</dd></>}
        {page.coverage && <><dt>Couverture</dt><dd>{page.coverage}</dd></>}
        {failure && <><dt>Arrêt de la lecture OCR</dt><dd>{failure[1]}</dd></>}
        {page.notices?.includes("ocr_partial_result") && <><dt>Transcription</dt><dd>Partielle : le texte affiché ne couvre pas toute la page.</dd></>}
        {!failure && (page.notices?.includes("empty_raster_transcript") || page.notices?.includes("empty_transcript"))
          && <><dt>Lecture OCR</dt><dd>Aucun texte exploitable dans la zone analysée.</dd></>}
        {!page.notices?.includes("ocr_partial_result")
          && (page.notices?.includes("unreadable_lines") || page.structure?.notices?.includes("unreadableRegion"))
          && <><dt>Transcription</dt><dd>Certaines zones détectées n’ont pas pu être lues.</dd></>}
        {page.orientation && <><dt>Rotation appliquée</dt><dd>{page.orientation.applied}° ({page.orientation.status})</dd></>}
        {page.orientation?.confidence != null && <><dt>Confiance de l’orientation</dt><dd>{page.orientation.confidence}</dd></>}
        {page.tatr && <><dt>{page.tatr.status === "nativeQuantities" ? "Quantités du PDF natif" : "Table Transformer"}</dt><dd>{page.tatr.status === "nativeQuantities" ? `${page.tatr.quantityRows} quantité(s) sur ${page.tatr.quantityExpected} rattachée(s) aux articles dans ${page.tatr.corroborated} tableau(x).`
          : page.tatr.status === "modelsUnavailable" ? "Modèles locaux absents ou non vérifiés"
          : page.tatr.status === "inferenceUnavailable" ? "Reconnaissance indisponible"
          : page.tatr.status === "budget" ? "Trop de régions à examiner"
          : `${page.tatr.detected} région(s), ${page.tatr.proposals} proposition(s), ${page.tatr.corroborated} grille(s) corroborée(s)`}
          {page.tatr.issues?.length ? <ul>{page.tatr.issues.map((issue) =>
            <li key={issue}>{tatrIssues[issue] ?? "Vérification incomplète."}</li>
          )}</ul> : null}
          {Boolean(page.tatr.adjustedGrids) && <p>{page.tatr.adjustedGrids} grille(s) recalée(s) sur les traits visibles.</p>}
          {Boolean(page.tatr.rectangularGrids) && <p>{page.tatr.rectangularGrids} grille(s) reconstruite(s) à partir des contours jointifs.</p>}
          {Boolean(page.tatr.bandedGrids) && <p>{page.tatr.bandedGrids} grille(s) reconstruite(s) à partir de rangées séparées.</p>}
          {Boolean(page.tatr.contrastGrids) && <p>{page.tatr.contrastGrids} grille(s) confirmée(s) par les contours visibles et le texte positionné.</p>}
          {Boolean(page.tatr.nativeGrids) && <p>{page.tatr.nativeGrids} grille(s) remplie(s) à partir du texte natif plutôt que de l’OCR pleine page.</p>}
          {Boolean(page.tatr.splitLines) && <p>{page.tatr.splitLines} ligne(s) relue(s) et répartie(s) dans les cellules sans changer les mots.</p>}
          {Boolean(page.tatr.previewOcrCells) && <p>{page.tatr.previewOcrCells} cellule(s) relue(s) pour l’aperçu uniquement.</p>}
        </dd></>}
        {page.tableReview && <><dt>SLANet+</dt><dd>{tableReviewLabel(page.tableReview)}</dd>
          {page.tableReview.details?.filter((attempt) => attempt !== null).map((attempt, i) => <Fragment key={i}>
            <dt>Essai {i + 1} : {tableAttemptRegions[attempt.region]}</dt>
            <dd>{attempt.sourcePixels.join(" × ")} px avant traitement
              {attempt.paddedPixels[0] > 0 && <> ; {attempt.fittedPixels.join(" × ")} px utiles dans l’entrée {attempt.paddedPixels.join(" × ")} px</>}
              {attempt.predictedCells !== null && <> ; {attempt.predictedCells} cellules prédites, {attempt.usableBoxes ?? "?"} boîtes valides</>}
              {Boolean(attempt.predictedSpans) && <> ; {attempt.predictedSpans} fusions proposées</>}
              {" ; "}{attempt.reason ? tableAttemptReasons[attempt.reason] ?? "rejet non classé" : "grille retenue"}</dd>
          </Fragment>)}
          {page.tableReview.recropSkipped && <><dt>Recadrage du tableau</dt><dd>{{
            noReliableExtent: "Pas assez de boîtes valides pour localiser la zone.",
            notUsefulSize: "La zone proposée est trop petite ou trop proche de la page entière.",
            alreadyTried: "Une zone équivalente a déjà été essayée.",
          }[page.tableReview.recropSkipped]}</dd></>}
          {page.tableReview.guided && <><dt>Lecture du tableau</dt><dd>Guidée par les cellules</dd></>}
          {Boolean(page.tableReview.cellReads) && <><dt>Lectures OCR dans les cellules</dt><dd>{page.tableReview.cellReads}</dd></>}
          {page.tableReview.rechecks > 0 && <><dt>Relectures OCR ciblées</dt><dd>{page.tableReview.rechecks}</dd></>}
        </>}
        {page.structure?.layout && <><dt>Mise en page</dt><dd>{page.structure.layout}</dd></>}
        {page.notices && page.notices.length > 0 && <><dt>Alertes de lecture</dt><dd>{page.notices.join(", ")}</dd></>}
        {page.structure?.notices && page.structure.notices.length > 0 && <><dt>Alertes de mise en page</dt><dd>{page.structure.notices.join(", ")}</dd></>}
      </dl>
    </details>
    </div>
  </section>;
}
