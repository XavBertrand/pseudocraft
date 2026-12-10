import { messageFor } from "../lib/backend";
import { useState } from "react";
import type { ModelKind, ModelPreferences, ModelStatus } from "../types/workspace";

type Status = ModelStatus["ocr"];

const tools: { kind: ModelKind; name: string; note: string; source?: string }[] = [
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
  const all = [model, model.ocr, model.orientation, model.slanet, model.contextual?.cache]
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

export function ModelTools({ model, disabled, onDownload, onImport, onPreferences }: {
  model: ModelStatus;
  disabled: boolean;
  onDownload: (kind: ModelKind) => void;
  onImport: (kind: ModelKind) => void;
  onPreferences?: (preferences: ModelPreferences) => Promise<void>;
}) {
  const [saving, setSaving] = useState(false);
  const contextual = model.contextual;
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
        ...patch,
      });
    } finally {
      setSaving(false);
    }
  }
  return <section className="model-tools" aria-label="Modèles locaux">
    <h2>Modèles locaux</h2>
    <p>Les modèles installés fonctionnent hors ligne.</p>
    {contextual?.inference_device !== undefined && onPreferences && <fieldset disabled={disabled || saving} aria-label="Périphérique d’inférence">
      <legend>Périphérique d’inférence</legend>
      <label>Périphérique demandé
        <select value={contextual.inference_device}
          onChange={event => void changePreferences({ inference_device: event.currentTarget.value === "cpu" ? "cpu" : "auto" })}>
          <option value="auto">Automatique</option><option value="cpu">CPU uniquement</option>
        </select>
      </label>
      <p>Les changements de périphérique s’appliquent après redémarrage.</p>
      {model.accelerator_probe?.state === "available" && <p>Pilote CUDA détecté. Cela ne confirme pas son utilisation par les modèles.</p>}
      {model.accelerator_probe?.state === "unavailable" && <p>Accélération CUDA indisponible sur ce démarrage.</p>}
    </fieldset>}
    {contextual && onPreferences && <fieldset disabled={disabled || saving} aria-label="Téléchargements de modèles">
      <legend>Téléchargements de modèles</legend>
      <label><input type="checkbox" checked={contextual.automatic_downloads}
        onChange={event => void changePreferences({ automatic_downloads: event.currentTarget.checked })} />
        Autoriser les téléchargements automatiques de modèles
      </label>
      <label><input type="checkbox" checked={contextual.provision_orientation ?? false}
        onChange={event => void changePreferences({ provision_orientation: event.currentTarget.checked })} />
        Préparer automatiquement l’orientation des pages numérisées
      </label>
      <label><input type="checkbox" checked={contextual.provision_tables ?? false}
        onChange={event => void changePreferences({ provision_tables: event.currentTarget.checked })} />
        Préparer automatiquement l’aide à la lecture des tableaux
      </label>
    </fieldset>}
    {contextual && onPreferences && <fieldset disabled={disabled || saving} aria-label="Assistance contextuelle">
      <legend>Assistance contextuelle facultative</legend>
      <label><input type="checkbox" disabled={contextual.runtime_available === false} checked={contextual.contextual_enabled}
        onChange={event => void changePreferences({ contextual_enabled: event.currentTarget.checked })} />
        Activer l’assistance contextuelle locale
      </label>
      <label><input type="checkbox" disabled={contextual.runtime_available === false}
        checked={contextual.augmentation_enabled ?? false}
        onChange={event => void changePreferences({ augmentation_enabled: event.currentTarget.checked })} />
        Rechercher aussi des mentions manquées à l’import (facultatif, plus lent)
      </label>
      <p role="status">{contextual.runtime_available === false ? "Assistance non disponible dans cette version ou sur ce processeur."
        : !contextual.contextual_enabled && !contextual.augmentation_enabled ? "Désactivée"
        : contextual.cache.state === "ready" ? "Modèle local vérifié"
        : contextual.cache.state === "loading" || contextual.cache.state === "downloading" ? "Préparation du modèle…"
        : "Assistance indisponible : la revue déterministe reste disponible."}</p>
      {usedDevice(model.inference_devices?.[4])}
      {contextual.runtime_available !== false && contextual.cache.state === "downloading" &&
        <progress aria-label="Téléchargement de l’assistance contextuelle" max={contextual.cache.total} value={contextual.cache.received} />}
      {(contextual.contextual_enabled || contextual.augmentation_enabled) && contextual.cache.state === "failed" &&
        <p className="feedback error" role="alert">{messageFor(contextual.cache.error, "Impossible de préparer le modèle contextuel.", true)}</p>}
      <button type="button" className="button" aria-label="Importer le modèle contextuel" disabled={contextual.runtime_available === false}
        onClick={() => onImport("contextual")}>Importer un fichier GGUF</button>
    </fieldset>}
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
  </section>;
}
