const phases = {
  preparing: ["Préparation", "Preparation"],
  detection: ["Détection GLiNER2", "GLiNER2 detection"],
  post_detection: ["Contrôles après la détection", "Post-detection checks"],
  validation: ["Validation NeMo", "NeMo validation"],
  augmentation: ["Recherche complémentaire", "NeMo augmentation"],
  reconciliation: ["Réconciliation des candidats", "Candidate reconciliation"],
  mapping: ["Conversion des mentions", "Entity mapping"],
  review: ["Préparation de la revue", "Review preparation"],
} as const;

const reasons = {
  native_pipeline: ["échec non classé du pipeline local", "unclassified local pipeline failure"],
  augmentation_json: ["réponse JSON invalide", "invalid JSON response"],
  augmentation_object: ["objet de réponse invalide", "invalid response object"],
  augmentation_schema: ["format de réponse inattendu", "unexpected response format"],
  augmentation_empty_field: ["champ attendu absent ou vide", "required field empty or missing"],
  candidate_contract: ["données de candidats non conformes", "invalid candidate data"],
  native_report_schema: ["format du rapport local invalide", "invalid local report format"],
  validation_truncated: ["validation tronquée", "truncated validation"],
  augmentation_truncated: ["recherche tronquée", "truncated augmentation"],
  final_entity_contract: ["géométrie ou résultat final non conforme", "invalid final entities or geometry"],
  utf8_span: ["bornes UTF-8 invalides", "invalid UTF-8 bounds"],
  independent_rule_overlap: ["chevauchement non résolu avec une règle indépendante", "unresolved overlap with an independent rule"],
  independent_rule_review_pending: ["une règle indépendante attend elle-même une décision", "an independent rule itself requires review"],
  independent_rule_guard_anchor: ["le regroupement pourrait retirer une protection ailleurs dans le document", "grouping could remove a protection elsewhere in the document"],
  independent_rule_unverified: ["la règle indépendante ne garantit pas un masque obligatoire", "the independent rule does not provide a verified mandatory mask"],
  independent_rule_preserved_content: ["le chevauchement touche une zone réservée à la conservation", "the overlap intersects content reserved for preservation"],
  independent_rule_unsafe_boundary: ["la découpe ne garantit pas une restauration exacte", "splitting at this boundary cannot guarantee exact restoration"],
  invalid_profile_or_input: ["entrée ou profil local invalide", "invalid input or local profile"],
  ort_initialization: ["initialisation ONNX Runtime impossible", "ONNX Runtime initialization failure"],
  ort_execution: ["erreur ONNX Runtime", "ONNX Runtime failure"],
  detector_contract: ["sortie du détecteur non conforme", "invalid detector output"],
  local_model_unavailable: ["modèle local indisponible", "local model unavailable"],
  context_limit: ["limite de contexte dépassée", "context limit exceeded"],
  timed_out: ["délai d’inférence dépassé", "inference timed out"],
  local_inference: ["échec de calcul local", "local inference failure"],
  local_response: ["réponse de génération non valide", "invalid generation response"],
  validation_response: ["réponse de validation non valide", "invalid validation response"],
  regex_match_limit: ["limite des correspondances d’une règle locale atteinte", "local rule match limit exceeded"],
  regex_timed_out: ["délai des règles locales dépassé", "local rule timed out"],
  review_preparation: ["revue indisponible après analyse", "review unavailable after analysis"],
} as const;

const stages = {
  names_review: ["revue des noms", "name review"],
  standard_review: ["revue standard", "standard review"],
  review_view: ["affichage de la revue", "review view"],
} as const;

export function isNemoFailure(error: unknown): error is { nemo_failure: unknown } {
  return typeof error === "object" && error !== null && Object.hasOwn(error, "nemo_failure");
}

function known<T extends object>(table: T, key: unknown): key is keyof T {
  return typeof key === "string" && Object.hasOwn(table, key);
}

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

export function nemoFailureMessage(error: unknown, language: "fr" | "en"): string | null {
  if (!isNemoFailure(error)) return null;
  const detail = error.nemo_failure as Record<string, unknown> | null;
  const i = language === "fr" ? 0 : 1;
  const label = language === "fr"
    ? "L’analyse n’a pas pu être terminée. Aucun export n’est possible pour cette analyse."
    : "The analysis could not be completed. This analysis cannot be exported.";
  if (!detail || !known(phases, detail.phase) || !known(reasons, detail.reason)) return label;
  let result = label + " " + phases[detail.phase][i] + " : " + reasons[detail.reason][i] + " [" + detail.reason + "].";
  // Both codes are closed identifiers; anything else is not echoed.
  if (known(stages, detail.stage) && typeof detail.cause === "string" && /^[a-z_]{1,40}$/.test(detail.cause)) {
    const origin = typeof detail.origin === "string" && /^[a-z_]{1,20}\.[a-z_]{1,30}$/.test(detail.origin) ? " / " + detail.origin : "";
    result += (language === "fr" ? " Étape : " : " Step: ") + stages[detail.stage][i] + " [" + detail.stage + " / " + detail.cause + origin + "].";
  }
  const progress = detail.progress as Record<string, unknown> | null;
  if (progress && known(phases, progress.phase) && count(progress.completed)
      && count(progress.total) && progress.total > 0 && progress.completed <= progress.total) {
    result += " " + phases[progress.phase][i] + " : " + progress.completed + "/" + progress.total + ".";
  }
  return result;
}
