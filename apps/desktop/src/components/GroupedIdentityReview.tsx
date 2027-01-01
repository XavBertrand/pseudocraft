import { useEffect, useRef, useState } from "react";
import "./GroupedIdentityReview.css";
import type { GroupedReview, ManualSpan, SuggestedReviewAlias } from "../types/workspace";

type Range = Pick<ManualSpan, "start" | "end">;
type Visible = { before: string; mention: string; after: string };
export type InlineProposalActions = {
  disabled: boolean;
  canUse(span: Range, kind: GroupedReview["kind"]): boolean;
  eligibleMembers?: GroupedReview["members"];
  context(span: Range): Visible;
  focus(span: Range): void;
  prepare(group: number, spans: Range[], detached: boolean, expectedAlias?: string): Promise<SuggestedReviewAlias>;
  confirmCandidate?(group: number, spans: Range[]): Promise<void>;
  confirmDraftIdentity?(group: number, spans: Range[]): Promise<void>;
  draftIdentityLabel?(group: GroupedReview): string | undefined;
  candidateLabel?(member: GroupedReview["members"][number]): string | undefined;
  proposalRevision?: string;
  english: boolean;
};
type Props = InlineProposalActions & { groups: GroupedReview[]; undo?(): void };

const key = (span: Range) => span.start + ":" + span.end;
const messages: Record<string, [string, string]> = {
  DocumentaryVariantOnly: ["Variante documentée : vérifier séparément", "Documented variant: review separately"],
  MixedOrIneligibleMember: ["Occurrence hors périmètre ou plage mixte", "Ineligible member or mixed interval"],
  ConflictingLegalForms: ["Formes juridiques contradictoires", "Conflicting legal forms"],
  DistinctDirectlyBoundVerifiedSiren: ["SIREN distincts et directement rattachés", "Distinct directly attached SIREN codes"],
  DocumentaryDistinctness: ["Distinction explicite dans le texte", "Explicit distinction in source"],
  ExistingExactActivePeer: ["Dénomination déjà active", "Denomination is already active"],
  NonExactNativeRange: ["Bornes natives incertaines", "Uncertain native bounds"],
  BoundaryOrProtection: ["Bornes ou protection concurrente", "Boundary or competing protection"],
  OverlappingReview: ["Plages de revue superposées", "Overlapping review spans"],
  CompetingDecision: ["Décision d’identité concurrente", "Competing identity decision"],
  UnresolvedFamilyRole: ["Relation familiale non résolue", "Unresolved family relation"],
  ConflictingFamilyRole: ["Rôles familiaux incompatibles dans ce contexte", "Conflicting family roles in this context"],
  ConflictingCivilTitles: ["Civilités contradictoires", "Conflicting honorifics"],
  ExplicitCoordination: ["Coordination explicite de mentions", "Explicit mention coordination"],
  CompetingSurnameOwners: ["Plusieurs noms complets portent ce patronyme", "Multiple full names share this surname"],
  ActivePeerSameGraphy: ["Une mention identique est déjà active", "A matching spelling is already active"],
  TooFewEligible: ["Pas assez de mentions éligibles", "Not enough eligible mentions"],
};

export function GroupedIdentityReview(props: Props) {
  const { groups, disabled, english, undo } = props;
  const [open, setOpen] = useState<number>();
  const tr = (fr: string, en: string) => english ? en : fr;
  return <section data-grouped-review aria-label={tr("Identités candidates", "Identity candidates")}>
    <h3>{tr("Identités candidates", "Identity candidates")}</h3>
    <p>{tr("Une graphie commune ne prouve pas une identité. Vérifiez les contextes avant de confirmer.",
      "A common spelling does not prove identity. Check the contexts before confirming.")}</p>
    {undo && <button type="button" className="button" data-group-undo disabled={disabled}
      onClick={undo}>{tr("Annuler la dernière modification", "Undo last edit")}</button>}
    {groups.map(group => <Candidate key={group.id} group={group} {...props} open={open === group.id}
      onToggle={() => setOpen(open === group.id ? undefined : group.id)} />)}
  </section>;
}

export function InlineIdentityProposal(props: InlineProposalActions & { group: GroupedReview }) {
  const [open, setOpen] = useState(false);
  return <Candidate {...props} open={open} onToggle={() => setOpen(current => !current)} inline />;
}

function Candidate({ group, disabled, canUse, eligibleMembers, context, focus, prepare, confirmCandidate, confirmDraftIdentity, draftIdentityLabel, candidateLabel, english, open, onToggle, inline }:
  InlineProposalActions & { group: GroupedReview; open: boolean; onToggle(): void; inline?: boolean }) {
  const [excluded, setExcluded] = useState<string[]>([]);
  const [included, setIncluded] = useState<string[]>([]);
  const [alias, setAlias] = useState<{ scope: string; value: SuggestedReviewAlias }>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const [confirmed, setConfirmed] = useState(false);
  const attempted = useRef(new Set<string>());
  const tr = (fr: string, en: string) => english ? en : fr;
  const possible = eligibleMembers ?? group.members.filter(m => !m.vetoes.length && canUse(m.span, group.kind));
  const possibleKeys = new Set(possible.map(m => key(m.span)));
  const chosen = (id: string) => group.explicitSelection ? included.includes(id) : !excluded.includes(id);
  const kept = possible.filter(m => chosen(key(m.span))).map(m => m.span);
  const detached = possible.filter(m => excluded.includes(key(m.span))).map(m => m.span);
  const variants = new Set(group.members.map(m => context(m.span).mention));
  const reasons = (codes: string[]) => codes.map(code => messages[code]?.[english ? 1 : 0]
    ?? tr("Indice à vérifier", "Evidence needs review")).join(" · ");
  const draftIdentity = Boolean(group.draftTarget);
  const anchored = draftIdentity || group.members.some(member => member.candidate !== undefined);
  const targetLabels = new Set(possible.map(member => candidateLabel?.(member)));
  const targetLabel = draftIdentity ? draftIdentityLabel?.(group) : targetLabels.size === 1 ? [...targetLabels][0] : undefined;
  const eligible = !group.vetoes.length && (!anchored || Boolean((draftIdentity ? confirmDraftIdentity : confirmCandidate) && targetLabel));
  const actions = [
    { rows: kept, detached: false, allowed: kept.length >= (draftIdentity ? 1 : 2) },
    { rows: detached, detached: true, allowed: !anchored && !group.explicitSelection && detached.length > 0 && detached.length < group.members.length },
  ];
  async function act(rows: Range[], isDetached: boolean, previous?: string) {
    if (pending || disabled || !eligible) return;
    setError(undefined);
    setPending(true);
    try {
      if (anchored) {
        const confirm = draftIdentity ? confirmDraftIdentity : confirmCandidate;
        if (isDetached || !confirm) throw "invalid_review";
        await confirm(group.id, rows);
        setConfirmed(true);
      } else {
        const value = await prepare(group.id, rows, isDetached, previous);
        setAlias({ scope: rows.map(key).join(","), value });
        if (previous !== undefined) setConfirmed(true);
      }
    } catch (cause) {
      // Only fixed codes leave this local branch; never surface raw bridge messages.
      const raw = typeof cause === "string" ? cause : cause instanceof Error ? cause.message : "";
      const known = ["busy", "invalid_review", "review_expired", "stale_selection", "missing_case",
        "invalid_source", "integrity", "conflict", "store_error", "operation_unavailable",
        "invalid_input", "stale_revision", "export_error", "operation_pending"] as const;
      const code = known.find(k => raw === k || raw === JSON.stringify(k));
      const bridge = /^invalid args? /i.test(raw) ? "bridge_arguments"
        : /^command .*not found/i.test(raw) ? "bridge_missing_command"
        : /not allowed|not found in the ACL/i.test(raw) ? "bridge_acl" : "unknown";
      setAlias(undefined); setError(code ?? bridge);
    }
    finally { setPending(false); }
  }
  // Open the card and the alias appears without a separate preview gesture.
  // Never send a confirmation here: all confirmed requests carry an alias
  // from that exact selection and originate in the explicit button handler.
  useEffect(() => {
    const scope = kept.map(key).join(",");
    if (anchored || group.explicitSelection || !open || !eligible || disabled || pending || error || confirmed
      || kept.length < 2 || alias?.scope === scope || attempted.current.has(scope)) return;
    attempted.current.add(scope);
    void act(kept, false);
  });

  return <article className={inline ? "identity-inline-proposal" : "review-card"} data-identity-group={group.id}>
    <button type="button" className="button" data-group-toggle disabled={disabled || pending}
      aria-expanded={open} onClick={onToggle}>
      {inline ? tr("Groupe à vérifier", "Review proposal") : Array.from(variants)[0]} · {group.members.length} {group.members.length === 1 ? "occurrence" : "occurrences"} · {variants.size} {tr("graphies", "spellings")}
    </button>
    <p>{eligible ? tr("Identité plausible, à confirmer", "Plausible identity, confirmation required")
      : tr("Identité ambiguë : traiter les occurrences séparément", "Ambiguous identity: review occurrences separately")}</p>
    {group.explicitSelection && (open || !inline) && <p>{draftIdentity
      ? tr("Vérifiez que chaque contexte renvoie bien à l’identité déjà confirmée.", "Check that every context refers to the confirmed identity.")
      : group.titledSurname
      ? tr("Même patronyme et civilités compatibles ne prouvent pas le titulaire. Vérifiez les contextes avant toute sélection.",
        "A shared surname and compatible titles do not prove the holder. Check the contexts before selecting.")
      : tr("Prénoms identiques, titulaires non établis. Sélectionnez seulement les occurrences qui désignent la même personne.", "Identical given names, owners not established. Select only occurrences of the same person.")}</p>}
    {group.vetoes.length > 0 && (open || !inline) && <p role="status">{reasons(group.vetoes)}</p>}
    {open && <>
      <p data-group-count={group.members.length}>{possible.length} {tr("encore en attente", "still pending")} · {kept.length} {tr("sélectionnées", "selected")}</p>
      <ol data-group-context-scroll tabIndex={0}
        aria-label={tr("Contextes des occurrences", "Occurrence contexts")}>
        {group.members.map(({ span, vetoes }) => {
          const id = key(span);
          const visible = context(span);
          const candidate = eligible && possibleKeys.has(id);
          return <li key={id}>
            <blockquote data-group-context={id}>
              {visible.before}<mark>{visible.mention}</mark>{visible.after}
            </blockquote>
            <label><input type="checkbox" data-group-member={id} disabled={!candidate || disabled || pending}
              checked={candidate && chosen(id)}
              onChange={event => {
                setAlias(undefined); setConfirmed(false); setError(undefined);
                if (group.explicitSelection) {
                  setIncluded(event.target.checked ? [...included, id] : included.filter(x => x !== id));
                } else {
                  setExcluded(event.target.checked ? excluded.filter(x => x !== id) : [...excluded, id]);
                }
              }} />{tr("Inclure cette occurrence", "Include this occurrence")}</label>
            {" "}<button type="button" className="button" data-group-navigate disabled={disabled || pending}
              onClick={() => focus(span)}>{tr("Voir dans le texte", "Show in source")}</button>
            {vetoes.length > 0 && <p>{reasons(vetoes)}</p>}
          </li>;
        })}
      </ol>
      {(anchored || group.titledSurname) && group.explicitSelection && eligible && possible.length >= 2 &&
        <button type="button" className="button" disabled={disabled || pending} onClick={() => {
          setIncluded(possible.map(member => key(member.span)));
          setAlias(undefined); setConfirmed(false); setError(undefined);
        }}>{tr("Sélectionner toutes les occurrences vérifiées", "Select all reviewed occurrences")}</button>}
      {confirmed && <p role="status">{tr("Choix ajouté à la revue. Aucun export effectué.", "Choice staged for review. No export was made.")}</p>}
      {anchored && targetLabel && <p>{tr("Rattacher au pseudonyme existant :", "Link to existing alias:")} <strong>{targetLabel}</strong></p>}
      {actions.filter(action => action.allowed && eligible).map(action => {
        const scope = action.rows.map(key).join(",");
        const ready = alias?.scope === scope ? alias.value : undefined;
        return <div key={String(action.detached)}>
          {ready && <p data-group-alias>{tr("Pseudonyme proposé :", "Proposed alias:")} <strong>{ready.rendered}</strong></p>}
          <button type="button" className="button" disabled={disabled || pending}
            {...(action.detached ? { "data-group-detached": true } : ready || anchored ? { "data-group-confirm": true } : { "data-group-preview": true })}
            onClick={() => void act(action.rows, action.detached, ready?.alias)}>
            {action.detached
              ? ready ? tr("Confirmer une autre identité pour le retrait", "Confirm a different identity for detached mentions")
                : tr("Préparer une autre identité pour le retrait", "Prepare a different identity for detached mentions")
              : ready || anchored ? tr("Confirmer les occurrences sélectionnées", "Confirm selected occurrences")
                : tr("Voir le pseudonyme proposé", "Show proposed alias")}
          </button>
        </div>;
      })}
      {error && <p role="alert" data-group-error={error}>{tr("Proposition périmée ou non valide. Aucun choix n’a été appliqué.", "Stale or invalid proposal. No decision was applied.")}</p>}
    </>}
  </article>;
}
