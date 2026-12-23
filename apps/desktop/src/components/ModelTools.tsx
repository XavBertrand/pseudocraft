import { messageFor } from "../lib/backend";
import { useState } from "react";
import { textes, type Language } from "../lib/textes";
import type { DetectionEngine, ModelKind, ModelPreferences, ModelStatus, NemoLlm, NemoProfile, NemoPromptProfile } from "../types/workspace";

type Status = ModelStatus["ocr"];

const tools: { kind: Extract<ModelKind, "gliner" | "ocr" | "orientation" | "slanet">; name: string; note: string; source?: string }[] = [
  {
    kind: "gliner",
    name: "GLiNER",
    note: "Pour analyser les TXT et les PDF textuels vérifiés. Import local : archive ZIP officielle.",
    source: "https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a",
  },
  {
    kind: "ocr",
    name: "Lecture des PDF numérisés",
    note: "Facultatif pour les TXT et PDF textuels. Import local : dossier contenant text-detection.onnx et latin_PP-OCRv5_rec_mobile.onnx.",
    source: "https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1",
  },
  {
    kind: "orientation",
    name: "Orientation automatique",
    note: "Facultative, même pour l’OCR. Import local : fichier ONNX officiel. La rotation manuelle reste disponible.",
    source: "https://github.com/XavBertrand/pseudocraft/releases/tag/models-ocr-v1",
  },
  {
    kind: "slanet",
    name: "SLANet+",
    note: "Facultatif, pour proposer la structure des tableaux. Import hors ligne : fichier ONNX officiel. Son empreinte SHA-256 est vérifiée.",
    source: "https://github.com/XavBertrand/pseudocraft/releases/tag/models-slanet-plus-v1",
  },
];

export function ModelPreparation({ model }: { model: ModelStatus }) {
  const all = [model, model.ocr, model.orientation, model.slanet, model.contextual?.cache, model.contextual?.qwen3_cache, model.nemo]
    .filter((pack) => pack !== undefined);
  const pending = all.filter((pack) => pack.state === "loading" || pack.state === "downloading");
  if (pending.length === 0) return null;
  return <div className="feedback">
    <p role="status">Préparation des modèles locaux ({pending.length} en cours). Les fonctions prêtes restent utilisables.</p>
    <progress aria-label="Préparation des modèles locaux" max={all.length} value={all.length - pending.length} />
  </div>;
}

function usedDevice(status: NonNullable<ModelStatus["inference_devices"]>[number] | undefined) {
  if (!status || (!status.used && !status.fallback)) return null;
  const labels = { cpu: "CPU", cuda: "CUDA (certaines opérations peuvent rester sur CPU)", metal: "Metal", core_ml: "CoreML" };
  const causes: Record<string, string> = {
    unsupported: "configuration non compatible", driver_unavailable: "pilote CUDA absent ou incompatible",
    missing_libraries: "pack CUDA non disponible", insufficient_memory: "mémoire GPU insuffisante",
    initialization_failed: "échec de l’initialisation CUDA", execution_failed: "échec de l’exécution CUDA",
  };
  return <p>{status.used ? `Périphérique utilisé : ${labels[status.used]}` : "Périphérique non encore utilisé"}
    {status.fallback ? ` · ${status.used === "cpu" ? "Repli CPU : " : ""}${causes[status.fallback] ?? "accélération indisponible"}` : ""}</p>;
}

export function ModelTools({ model, disabled, onDownload, onImport, onPreferences, technical = true, language = "fr" }: {
  model: ModelStatus;
  disabled: boolean;
  onDownload: (kind: ModelKind) => void;
  onImport: (kind: ModelKind) => void;
  onPreferences?: (preferences: ModelPreferences) => Promise<void>;
  /** The first start shows the installation actions only. */
  technical?: boolean;
  language?: Language;
}) {
  const labels = textes[language];
  const [saving, setSaving] = useState(false);
  const contextual = model.contextual;
  const portableS2 = contextual?.s2_portable === true;
  const nemoSelected = contextual?.detection_engine === "nemo";
  const c11Selected = portableS2 && contextual?.nemo_profile === "experimental_s2"
    && (contextual.nemo_detector === "c11" || contextual.nemo_detector === "gliner25_c11_names");
  const nemoLlmEnabled = contextual?.nemo_llm_enabled !== false;
  const qwen3Selected = nemoSelected && nemoLlmEnabled && contextual?.nemo_llm === "qwen_3_4b_instruct_2507";
  async function changePreferences(patch: Partial<ModelPreferences>) {
    if (!contextual || !onPreferences) return;
    setSaving(true);
    try {
      await onPreferences({
        contextual_enabled: contextual.contextual_enabled,
        augmentation_enabled: contextual.augmentation_enabled ?? false,
        automatic_downloads: contextual.automatic_downloads,
        ...(contextual.provision_orientation !== undefined && { provision_orientation: contextual.provision_orientation }),
        ...(contextual.provision_tables !== undefined && { provision_tables: contextual.provision_tables }),
        ...(contextual.inference_device !== undefined && { inference_device: contextual.inference_device }),
        ...(contextual.detection_engine !== undefined && { detection_engine: contextual.detection_engine }),
        ...(contextual.nemo_detector !== undefined && { nemo_detector: contextual.nemo_detector }),
        ...(contextual.nemo_profile !== undefined && { nemo_profile: contextual.nemo_profile }),
        ...(contextual.nemo_llm_enabled !== undefined && { nemo_llm_enabled: contextual.nemo_llm_enabled }),
        ...(contextual.nemo_llm !== undefined && { nemo_llm: contextual.nemo_llm }),
        ...(contextual.nemo_prompt_profile !== undefined && { nemo_prompt_profile: contextual.nemo_prompt_profile }),
        ...patch,
      });
    } finally {
      setSaving(false);
    }
  }
  return <section className="model-tools" aria-label="Modèles locaux">
    {technical && <h2>{labels.functions}</h2>}
    <p>Les modèles installés fonctionnent hors ligne.</p>
    {tools.map(({ kind, name, note, source }) => {
      const status: Status = kind === "gliner" ? model
        : kind === "ocr" ? model.ocr
        : (kind === "orientation" ? model.orientation : model.slanet) ?? { state: "failed", error: "model_missing" };
      const ready = status.state === "ready" || (kind === "gliner" && status.state === "idle");
      const pending = status.state === "downloading" || status.state === "loading";
      const invalid = kind === "slanet" && status.state === "failed" && status.error === "ocr_model_invalid";
      return <div key={kind} aria-label={name}>
        <h3>{name}</h3>
        <p>{note}</p>
        {usedDevice(model.inference_devices?.[{ gliner: 0, ocr: 1, orientation: 2, slanet: 3, contextual: 4 }[kind]])}
        <p role="status">{ready ? "Installé" : pending ? "Préparation locale…" : invalid ? "Fichier non conforme" : "Non installé ou à vérifier"}</p>
        {!ready && !pending && <p>{kind === "gliner" ? "Pseudonymisation indisponible sans ce modèle."
          : kind === "ocr" ? "La lecture des PDF numérisés est indisponible ; les PDF textuels restent pris en charge."
          : kind === "orientation" ? "La rotation manuelle reste disponible."
          : "L’aide automatique à la lecture des tableaux du modèle SLANet+ est indisponible."}</p>}
        {status.state === "failed" && !["model_missing", "ocr_model_missing"].includes(status.error) && status.error !== "ocr_model_missing" &&
          <p className="feedback error" role="alert">{messageFor(status.error, "Impossible de préparer ce modèle.", true)}</p>}
        {status.state === "downloading" &&
          <progress aria-label={`Téléchargement de ${name}`} max={status.total} value={status.received} />}
        {(kind !== "slanet" || contextual?.provision_tables) && !ready && <button type="button" className="button" aria-label={`Télécharger ${name}`} disabled={disabled || pending}
          onClick={() => onDownload(kind)}>Télécharger</button>}
        <button type="button" className="button" aria-label={`Importer ${name}`} disabled={disabled || pending}
          onClick={() => onImport(kind)}>{kind === "slanet" ? "Importer un fichier ONNX" : "Importer un pack local"}</button>
        {source && <p><a href={source} target="_blank" rel="noopener noreferrer">Source officielle</a></p>}
      </div>;
    })}
    {model.nemo && <div aria-label={c11Selected ? "GLiNER2.5 C11 pour NeMo" : "GLiNER2 pour NeMo"}>
      <h3>{c11Selected ? "GLiNER2.5 C11 pour NeMo" : "GLiNER2 pour NeMo"}</h3>
      {nemoSelected && usedDevice(model.nemo_inference_device)}
      <p role="status">{model.nemo.state === "ready" ? "Installé" : model.nemo.state === "loading" || model.nemo.state === "downloading" ? "Préparation locale…" : "Non installé ou à vérifier"}</p>
      {!technical && c11Selected && model.nemo.state === "failed" && <p>Pack C11 vérifié requis dans <code>.pseudocraft/models/gliner25-c11/v1</code>.</p>}
      {model.nemo.state === "downloading" && <progress aria-label="Téléchargement de GLiNER2" max={model.nemo.total} value={model.nemo.received} />}
      {!c11Selected && <button type="button" className="button" disabled={disabled || saving || model.nemo.state === "loading" || model.nemo.state === "downloading"}
        onClick={() => onImport("gliner2")}>Importer le pack local GLiNER2</button>}
    </div>}
    {technical && <details className="technical" open={contextual?.nemo_detector === "unavailable" || undefined}>
      <summary>{labels.technical}</summary>
      {model.cuda_compiled === false && <p>Cette version utilise le processeur (CPU). L’accélération CUDA n’est pas disponible.</p>}
      {model.cuda_compiled !== false && contextual?.inference_device !== undefined && onPreferences && <fieldset disabled={disabled || saving} aria-label="Périphérique d’inférence">
        <legend>Périphérique d’inférence</legend>
        <label>Périphérique demandé
          <select value={contextual.inference_device}
            onChange={event => void changePreferences({ inference_device: event.currentTarget.value as NonNullable<ModelPreferences["inference_device"]> })}>
            <option value="auto">Automatique</option><option value="cpu">CPU uniquement</option><option value="cuda">CUDA (repli CPU si indisponible)</option>
          </select>
        </label>
        <p>Redémarrez l’application pour changer de périphérique.</p>
        {model.accelerator_probe?.state === "available" && <p>Pilote CUDA détecté. Cela ne confirme pas son utilisation par les modèles.</p>}
        {model.accelerator_probe?.state === "unavailable" && <p>Accélération CUDA indisponible sur ce démarrage.</p>}
      </fieldset>}
      {contextual && onPreferences && contextual.detection_engine !== undefined && <fieldset disabled={disabled || saving} aria-label="Moteur de détection">
        <legend>Moteur de détection</legend>
        {!portableS2 && <label>Moteur utilisé pour les prochains documents
          <select value={contextual.detection_engine} onChange={(event) =>
            void changePreferences({ detection_engine: event.currentTarget.value as DetectionEngine })}>
            <option value="m8">PseudoCraft M8 (par défaut)</option>
            <option value="nemo">NeMo-compatible (expérimental)</option>
          </select>
        </label>}
        {nemoSelected && <>
          <label>Profil NeMo
            <select value={contextual.nemo_profile ?? "reference"} onChange={(event) =>
              void changePreferences({ nemo_profile: event.currentTarget.value as NemoProfile })}>
              {portableS2 ? <>
                <option value="experimental_s2">S2 n°2 expérimental</option>
                <option value="legal_fr">S0 historique (repli)</option>
              </> : <>
                <option value="reference">NeMo de référence</option>
                <option value="legal_fr">Juridique français</option>
              </>}
            </select>
          </label>
          {portableS2 && (contextual.nemo_profile === "experimental_s2" || contextual.nemo_detector === "unavailable") && <>
            {contextual.nemo_detector === "unavailable" && <p role="alert">
              Le détecteur enregistré n’existe pas dans cette version : aucune analyse n’est lancée. Choisissez un détecteur ci-dessous.</p>}
            <label>Modèle de détection
              <select value={contextual.nemo_detector ?? "n0"} onChange={(event) => {
                const detector = event.currentTarget.value;
                if (detector === "n0" || detector === "c11"
                  || (detector === "gliner25_c11_names" && contextual.namesDictionaryAvailable === true))
                  void changePreferences({ nemo_detector: detector });
              }}>
                {contextual.nemo_detector === "unavailable" && <option value="unavailable" disabled>Détecteur enregistré indisponible</option>}
                <option value="n0">GLiNER2 N0 (par défaut)</option>
                <option value="c11">GLiNER2.5 C11 (expérimental)</option>
                {contextual.namesDictionaryAvailable && <option value="gliner25_c11_names">GLiNER2.5 C11 + dictionnaire des noms (expérimental)</option>}
              </select>
            </label>
            {contextual.nemo_detector === "gliner25_c11_names" && <p>Dictionnaire des noms expérimental : documents TXT uniquement. Les noms sont revus dans la « Carte des noms ».</p>}
            {c11Selected && <p>Pack C11 vérifié requis dans <code>.pseudocraft/models/gliner25-c11/v1</code>. Aucun repli automatique sur N0.</p>}
          </>}
          {!portableS2 && <label className="settings-checkbox"><input type="checkbox" checked={nemoLlmEnabled}
            onChange={event => void changePreferences({ nemo_llm_enabled: event.currentTarget.checked })} />
            <span>Activer la validation et la recherche complémentaire avec Qwen</span>
          </label>}
          {portableS2 && <p className="settings-caution">Essai local : confidentialité après export non qualifiée. Vérifiez le document pseudonymisé avant de le transmettre.</p>}
          {!portableS2 && nemoLlmEnabled && <>
          <label>Modèle de langue NeMo
            <select value={contextual.nemo_llm ?? "qwen_2_5_1_5b"} onChange={(event) =>
              void changePreferences({ nemo_llm: event.currentTarget.value as NemoLlm })}>
              <option value="qwen_2_5_1_5b">Qwen2.5 1.5B Instruct</option>
              <option value="qwen_3_4b_instruct_2507">Qwen3 4B Instruct 2507 (GGUF Q4_K_M)</option>
            </select>
          </label>
          {qwen3Selected ? <>
            {usedDevice(model.inference_devices?.[4])}
            <p>Qwen3 utilise le profil compact. Le téléchargement est automatique s’il est autorisé.</p>
            <p role="status">{contextual.qwen3_cache?.state === "ready" ? "Qwen3 installé"
              : contextual.qwen3_cache?.state === "downloading" ? "Téléchargement de Qwen3…"
              : contextual.qwen3_cache?.state === "loading" ? "Vérification locale de Qwen3…"
              : "Qwen3 non installé ou à vérifier"}</p>
            {contextual.qwen3_cache?.state === "downloading" && <progress aria-label="Téléchargement de Qwen3" max={contextual.qwen3_cache.total} value={contextual.qwen3_cache.received} />}
            <button type="button" className="button" disabled={contextual.runtime_available === false || contextual.qwen3_cache?.state === "loading" || contextual.qwen3_cache?.state === "downloading"}
              onClick={() => onImport("qwen3")}>Importer le GGUF local Qwen3</button>
          </> : <label>Profil de génération NeMo
            <select value={contextual.nemo_prompt_profile ?? "reference"} onChange={(event) =>
              void changePreferences({ nemo_prompt_profile: event.currentTarget.value as NemoPromptProfile })}>
              <option value="reference">Génération NeMo de référence</option>
              <option value="qwen_compact">Génération optimisée pour Qwen</option>
            </select>
          </label>}
          </>}
          {!nemoLlmEnabled && <p>NeMo sans Qwen : détection {c11Selected ? "GLiNER2.5 C11" : "GLiNER2"} et règles locales. Les propositions non validées restent à examiner.</p>}
          <p>Réglage appliqué aux prochaines analyses. L’analyse peut être annulée ; l’export est bloqué si elle est incomplète.</p>
        </>}
      </fieldset>}
      {contextual && onPreferences && <fieldset disabled={disabled || saving} aria-label="Téléchargements de modèles">
        <legend>Téléchargements de modèles</legend>
        <label className="settings-checkbox"><input type="checkbox" checked={contextual.automatic_downloads}
          onChange={event => void changePreferences({ automatic_downloads: event.currentTarget.checked })} />
          <span>Autoriser les téléchargements automatiques de modèles</span>
        </label>
        <label className="settings-checkbox"><input type="checkbox" checked={contextual.provision_orientation ?? false}
          onChange={event => void changePreferences({ provision_orientation: event.currentTarget.checked })} />
          <span>Préparer automatiquement l’orientation des pages numérisées</span>
        </label>
        <label className="settings-checkbox"><input type="checkbox" checked={contextual.provision_tables ?? false}
          onChange={event => void changePreferences({ provision_tables: event.currentTarget.checked })} />
          <span>Préparer automatiquement l’aide à la lecture des tableaux</span>
        </label>
      </fieldset>}
      {(!nemoSelected || nemoLlmEnabled) && contextual && onPreferences && <fieldset disabled={disabled || saving} aria-label="Assistance contextuelle">
        <legend>{nemoSelected ? "Assistance contextuelle de M8" : "Assistance contextuelle facultative"}</legend>
        <label className="settings-checkbox"><input type="checkbox" disabled={contextual.runtime_available === false} checked={contextual.contextual_enabled}
          onChange={event => void changePreferences({ contextual_enabled: event.currentTarget.checked })} />
          <span>Activer l’assistance contextuelle locale</span>
        </label>
        <label className="settings-checkbox"><input type="checkbox" disabled={contextual.runtime_available === false}
          checked={contextual.augmentation_enabled ?? false}
          onChange={event => void changePreferences({ augmentation_enabled: event.currentTarget.checked })} />
          <span>Rechercher aussi des mentions manquées à l’import (facultatif, plus lent)</span>
        </label>
        <p role="status">{contextual.runtime_available === false ? "Assistance non disponible dans cette version ou sur ce processeur."
          : (!nemoSelected || qwen3Selected) && !contextual.contextual_enabled && !contextual.augmentation_enabled ? "Désactivée"
          : contextual.cache.state === "ready" ? "Modèle local vérifié"
          : contextual.cache.state === "loading" || contextual.cache.state === "downloading" ? "Préparation du modèle…"
          : nemoSelected ? "Modèle de langue NeMo indisponible. Pour continuer sans lui, désactivez Qwen dans les options NeMo."
          : "Assistance indisponible : la revue déterministe reste disponible."}</p>
        {!qwen3Selected && usedDevice(model.inference_devices?.[4])}
        {contextual.runtime_available !== false && contextual.cache.state === "downloading" &&
          <progress aria-label="Téléchargement de l’assistance contextuelle" max={contextual.cache.total} value={contextual.cache.received} />}
        {((nemoSelected && !qwen3Selected) || contextual.contextual_enabled || contextual.augmentation_enabled) && contextual.cache.state === "failed" &&
          <p className="feedback error" role="alert">{messageFor(contextual.cache.error, "Impossible de préparer le modèle contextuel.", true)}</p>}
        <button type="button" className="button" aria-label="Importer le modèle contextuel" disabled={contextual.runtime_available === false}
          onClick={() => onImport("contextual")}>Importer un fichier GGUF</button>
      </fieldset>}
    </details>}
  </section>;
}
