// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { ModelPreparation, ModelTools } from "./ModelTools";
import type { ModelStatus } from "../types/workspace";

afterEach(cleanup);

it("imports SLANet+ offline without requesting a download or changing the base OCR status", () => {
  const model: ModelStatus = {
    state: "ready",
    ocr: { state: "ready" },
    orientation: { state: "ready" },
  };
  const onDownload = vi.fn();
  const onImport = vi.fn();
  const { rerender } = render(<ModelTools model={model} disabled={false}
    onDownload={onDownload} onImport={onImport} />);
  const slanet = within(screen.getByLabelText("SLANet+"));
  const ocr = within(screen.getByLabelText("Lecture des PDF numérisés"));
  expect(ocr.getByRole("status").textContent).toBe("Installé");
  expect(slanet.getByRole("status").textContent).toBe("Non installé ou à vérifier");
  expect(slanet.queryByRole("button", { name: /Télécharger/ })).toBeNull();
  fireEvent.click(slanet.getByRole("button", { name: "Importer SLANet+" }));
  expect(onImport).toHaveBeenCalledExactlyOnceWith("slanet");
  expect(onDownload).not.toHaveBeenCalled();

  const invalid: ModelStatus = {
    ...model,
    slanet: { state: "failed", error: "ocr_model_invalid" },
  };
  rerender(<ModelTools model={invalid} disabled={false} onDownload={onDownload} onImport={onImport} />);
  expect(slanet.getByRole("status").textContent).toBe("Fichier non conforme");
  expect(slanet.getByRole("alert")).toBeTruthy();
  expect(ocr.getByRole("status").textContent).toBe("Installé");

  rerender(<ModelTools model={{ ...model, slanet: { state: "ready" } }}
    disabled={false} onDownload={onDownload} onImport={onImport} />);
  expect(slanet.getByRole("status").textContent).toBe("Installé");
  expect(slanet.queryByRole("alert")).toBeNull();
});

it("keeps local GLiNER available when optional assistance has no cached model", () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const onImport = vi.fn();
  const onDownload = vi.fn();
  render(<ModelTools
    model={{
      state: "ready",
      ocr: { state: "ready" },
      contextual: {
        cache: { state: "failed", error: "model_missing" },
        contextual_enabled: true,
        automatic_downloads: true,
      },
    }}
    disabled={false}
    onDownload={onDownload}
    onImport={onImport}
    onPreferences={onPreferences}
  />);
  expect(within(screen.getByLabelText("GLiNER")).getByRole("status").textContent).toBe("Installé");
  const contextual = within(screen.getByRole("group", { name: "Assistance contextuelle" }));
  expect(contextual.getByRole("status").textContent).toContain("revue déterministe reste disponible");
  fireEvent.click(contextual.getByRole("button", { name: "Importer le modèle contextuel" }));
  expect(onImport).toHaveBeenCalledExactlyOnceWith("contextual");
  expect(onDownload).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("checkbox", { name: /Autoriser les téléchargements automatiques/ }));
  expect(onPreferences).toHaveBeenCalledExactlyOnceWith({
    contextual_enabled: true,
    augmentation_enabled: false,
    automatic_downloads: false,
  });
});

it("summarizes background preparation without calling unavailable models ready", () => {
  const { rerender } = render(<ModelPreparation model={{
    state: "ready",
    ocr: { state: "downloading", received: 10, total: 40 },
    slanet: { state: "failed", error: "model_missing" },
  }} />);
  expect(screen.getByRole("status").textContent).toContain("1 en cours");
  const bar = screen.getByRole("progressbar", { name: "Préparation des modèles locaux" }) as HTMLProgressElement;
  expect(bar.value).toBe(2);
  expect(bar.max).toBe(3);
  rerender(<ModelPreparation model={{ state: "ready", ocr: { state: "ready" } }} />);
  expect(screen.queryByRole("progressbar")).toBeNull();
});

it("imports Qwen3 into its own local cache without altering the Qwen2.5 prompt preference", () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const onImport = vi.fn();
  const onDownload = vi.fn();
  const model: ModelStatus = {
    state: "ready",
    ocr: { state: "ready" },
    contextual: {
      cache: { state: "idle" },
      qwen3_cache: { state: "failed", error: "model_missing" },
      contextual_enabled: false,
      automatic_downloads: false,
      detection_engine: "nemo",
      nemo_llm: "qwen_3_4b_instruct_2507",
      nemo_prompt_profile: "qwen_compact",
      runtime_available: true,
    },
  };
  render(<ModelTools model={model} disabled={false}
    onDownload={onDownload} onImport={onImport} onPreferences={onPreferences} />);
  expect(screen.queryByLabelText("Profil de génération NeMo")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Importer le GGUF local Qwen3" }));
  expect(onImport).toHaveBeenCalledExactlyOnceWith("qwen3");
  expect(onDownload).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("Modèle de langue NeMo"), {
    target: { value: "qwen_2_5_1_5b" },
  });
  expect(onPreferences).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    nemo_llm: "qwen_2_5_1_5b",
    nemo_prompt_profile: "qwen_compact",
  }));
});

it("persists NeMo Qwen opt-out without discarding the chosen model or prompt", async () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const onImport = vi.fn();
  const onDownload = vi.fn();
  const model: ModelStatus = {
    state: "ready",
    ocr: { state: "ready" },
    contextual: {
      cache: { state: "idle" }, contextual_enabled: false, automatic_downloads: false,
      detection_engine: "nemo", nemo_llm: "qwen_3_4b_instruct_2507",
      nemo_prompt_profile: "qwen_compact", runtime_available: true,
    },
  };
  const display = (status: ModelStatus) => <ModelTools model={status} disabled={false}
    onDownload={onDownload} onImport={onImport} onPreferences={onPreferences} />;
  const { rerender } = render(display(model));
  const toggle = () => screen.getByRole("checkbox", { name: /Activer la validation et la recherche complémentaire/ }) as HTMLInputElement;
  expect(toggle().checked).toBe(true);
  fireEvent.click(toggle());
  expect(onPreferences).toHaveBeenLastCalledWith(expect.objectContaining({
    nemo_llm_enabled: false, nemo_llm: "qwen_3_4b_instruct_2507", nemo_prompt_profile: "qwen_compact",
  }));
  rerender(display({ ...model, contextual: { ...model.contextual!, nemo_llm_enabled: false } }));
  expect(toggle().checked).toBe(false);
  expect(screen.queryByLabelText("Modèle de langue NeMo")).toBeNull();
  expect(screen.queryByRole("button", { name: "Importer le GGUF local Qwen3" })).toBeNull();
  expect(screen.getByText(/^NeMo sans Qwen/)).toBeTruthy();
  expect(onDownload).not.toHaveBeenCalled();
  await waitFor(() => expect(toggle().disabled).toBe(false));
  fireEvent.click(toggle());
  expect(onPreferences).toHaveBeenLastCalledWith(expect.objectContaining({ nemo_llm_enabled: true }));
});

it("shows only CPU in a CPU-only build without rewriting an older CUDA request", () => {
  const model: ModelStatus = {
    state: "ready", cuda_compiled: false, accelerator_probe: { state: "forced_cpu" },
    ocr: { state: "ready" },
    contextual: { cache: { state: "idle" }, contextual_enabled: false,
      automatic_downloads: true, inference_device: "cuda" },
  };
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const tools = (status: ModelStatus) => <ModelTools model={status} disabled={false}
    onDownload={vi.fn()} onImport={vi.fn()} onPreferences={onPreferences} />;
  const { rerender } = render(tools(model));
  expect(screen.getByText(/Cette version utilise le processeur/)).toBeTruthy();
  expect(screen.queryByLabelText("Périphérique demandé")).toBeNull();
  expect(onPreferences).not.toHaveBeenCalled();
  rerender(tools({ ...model, cuda_compiled: true }));
  expect((screen.getByLabelText("Périphérique demandé") as HTMLSelectElement).value).toBe("cuda");
});

it("keeps each wrapped download label associated with its own checkbox", async () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  render(<ModelTools
    model={{
      state: "ready",
      ocr: { state: "ready" },
      contextual: {
        cache: { state: "idle" },
        contextual_enabled: false,
        automatic_downloads: false,
        provision_orientation: false,
        provision_tables: false,
      },
    }}
    disabled={false}
    onDownload={vi.fn()}
    onImport={vi.fn()}
    onPreferences={onPreferences}
  />);
  const downloads = within(screen.getByRole("group", { name: "Téléchargements de modèles" }));
  const label = "Préparer automatiquement l’aide à la lecture des tableaux";
  const checkbox = downloads.getByRole<HTMLInputElement>("checkbox", { name: label });
  const caption = downloads.getByText(label);
  expect(checkbox.labels?.[0]?.contains(caption)).toBe(true);
  fireEvent.click(caption);
  await waitFor(() => expect(onPreferences).toHaveBeenCalledExactlyOnceWith({
    contextual_enabled: false,
    augmentation_enabled: false,
    automatic_downloads: false,
    provision_orientation: false,
    provision_tables: true,
  }));
});

it("offers C11 only on experimental S2 and keeps N0 the default", async () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const props = { disabled: false, onDownload: vi.fn(), onImport: vi.fn(), onPreferences };
  const model: ModelStatus = {
    state: "ready", ocr: { state: "ready" }, nemo: { state: "ready" },
    contextual: {
      cache: { state: "idle" }, contextual_enabled: false, automatic_downloads: false,
      detection_engine: "nemo", nemo_profile: "experimental_s2", nemo_llm_enabled: false,
      s2_portable: true, lexicalHybridAvailable: true,
    },
  };
  const { rerender } = render(<ModelTools {...props} model={model} />);
  const detector = screen.getByLabelText<HTMLSelectElement>("Modèle de détection");
  expect(detector.value).toBe("n0");
  fireEvent.change(detector, { target: { value: "c11" } });
  await waitFor(() => expect(onPreferences).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    nemo_detector: "c11", nemo_profile: "experimental_s2", automatic_downloads: false,
  })));
  rerender(<ModelTools {...props} model={{ ...model, contextual: { ...model.contextual!, nemo_detector: "c11" } }} />);
  expect(screen.getByText(/Aucun repli automatique sur N0/)).toBeTruthy();
  fireEvent.change(detector, { target: { value: "gliner25_c11_hybrid" } });
  await waitFor(() => expect(onPreferences).toHaveBeenLastCalledWith(expect.objectContaining({
    nemo_detector: "gliner25_c11_hybrid", nemo_profile: "experimental_s2",
  })));

  expect(screen.queryByRole("button", { name: "Importer le pack local GLiNER2" })).toBeNull();
  rerender(<ModelTools {...props} model={{ ...model, contextual: { ...model.contextual!, nemo_profile: "legal_fr" } }} />);
  expect(screen.queryByLabelText("Modèle de détection")).toBeNull();
});

it("lets the user replace a saved detector this build does not provide", async () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const model: ModelStatus = {
    state: "ready", ocr: { state: "ready" }, nemo: { state: "ready" },
    contextual: {
      cache: { state: "idle" }, contextual_enabled: false, automatic_downloads: false,
      detection_engine: "nemo", nemo_profile: "legal_fr", nemo_llm_enabled: false,
      s2_portable: true, nemo_detector: "unavailable", detectorUnavailable: true,
    },
  };
  render(<ModelTools disabled={false} onDownload={vi.fn()} onImport={vi.fn()} onPreferences={onPreferences} model={model} />);
  expect(screen.getByRole("alert").textContent).toMatch(/n’existe pas dans cette version/);
  const detector = screen.getByLabelText<HTMLSelectElement>("Modèle de détection");
  expect(detector.value).toBe("unavailable");
  fireEvent.change(detector, { target: { value: "n0" } });
  await waitFor(() => expect(onPreferences).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ nemo_detector: "n0" })));
});

it("offers the name dictionary detector only when the build provides it", async () => {
  const onPreferences = vi.fn().mockResolvedValue(undefined);
  const contextual = {
    cache: { state: "idle" as const }, contextual_enabled: false, automatic_downloads: false,
    detection_engine: "nemo" as const, nemo_profile: "experimental_s2" as const, nemo_llm_enabled: false, s2_portable: true,
  };
  const { rerender } = render(<ModelTools disabled={false} onDownload={vi.fn()} onImport={vi.fn()} onPreferences={onPreferences}
    model={{ state: "ready", ocr: { state: "ready" }, contextual }} />);
  expect(screen.queryByRole("option", { name: /dictionnaire des noms/ })).toBeNull();
  rerender(<ModelTools disabled={false} onDownload={vi.fn()} onImport={vi.fn()} onPreferences={onPreferences}
    model={{ state: "ready", ocr: { state: "ready" }, contextual: { ...contextual, namesDictionaryAvailable: true } }} />);
  fireEvent.change(screen.getByLabelText("Modèle de détection"), { target: { value: "gliner25_c11_names" } });
  await waitFor(() => expect(onPreferences).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    nemo_detector: "gliner25_c11_names", nemo_profile: "experimental_s2" })));
});
