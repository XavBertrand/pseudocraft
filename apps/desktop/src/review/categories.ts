/**
 * The ten things a word can be said to be, in the order they are offered. One
 * list for every menu; a future "hidden or visible by default" setting would
 * be keyed on these values.
 */
import type { PendingOccurrence, ReplacedValue, WordKind } from "../types/workspace";

export const wordKinds: readonly WordKind[] = [
  "person", "place", "organization", "address", "date", "phone", "email", "reference", "official_number", "other",
];

const ofNative: Partial<Record<PendingOccurrence["category"], WordKind>> = {
  person: "person", organization: "organization", location: "place", address: "address", date: "date",
  phone_number: "phone", email: "email", case_id: "reference", employee_id: "reference", student_id: "reference",
  iban: "official_number", nir: "official_number", siren: "official_number", siret: "official_number",
  credit_card: "official_number", bank_account: "official_number", passport: "official_number",
  license_plate: "official_number", driving_licence: "official_number", identity_card: "official_number",
};
export const kindOfCategory = (native: PendingOccurrence["category"]): WordKind => ofNative[native] ?? "other";

export const kindOfValue: Record<ReplacedValue["kind"], WordKind> = {
  birth_date: "date", date: "date", case_number: "reference", postal_code: "address", street: "address",
  cedex: "address", address_line: "address", place: "place", department: "place", department_code: "place",
  organization: "organization", masked: "other", person: "person", address: "address",
};

/** The categories which always have a fictitious writing, however the word is written. */
export type AliasKind = "person" | "place" | "organization" | "address";
export const isAlias = (kind: WordKind | null | undefined): kind is AliasKind =>
  kind === "person" || kind === "place" || kind === "organization" || kind === "address";

/** A label which says nothing of the category: the value has no fitting form. */
export const isNeutralLabel = (replacement: string) => /^(DONNEE-PROTEGEE|SECRET)-/.test(replacement);
