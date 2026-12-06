// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { ModelTools } from "./ModelTools";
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
