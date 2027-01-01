/**
 * A names review as one list of words, and what each gesture on a word sends.
 * Pure: the native side decides, this only arranges what it returned.
 *
 * A `Snapshot` is one step of the history: every name action and every answer
 * to a standard question. A gesture returns the next snapshot; nothing here
 * calls the native side. `review` must be the one computed for the actions of
 * that snapshot.
 */
import type {
  IdentityCandidate, KeptValue, NameAction, NameCandidate, NameEntry, PendingOccurrence, ReplacedValue,
  ReviewDecision, ReviewDraft, WordKind,
} from "../types/workspace";
import { isAlias, kindOfCategory, kindOfValue, type AliasKind } from "./categories";
import { positions } from "./positions";
import { foldedByDefault, proposedAnswer, withAction } from "./rules";

export type WordCategory = "personne" | "lieu" | "organisme" | "date" | "numero" | "autre";
/** `oubli`: a possible miss, left visible, never a question. */
export type WordState = "question" | "hidden" | "visible" | "oubli";
type Span = { start: number; end: number };
export interface Occurrence extends Span {
  /** The same range as string indices; `start` and `end` are UTF-8 bytes. */
  from: number;
  to: number;
  state: WordState;
}

export type Gesture =
  | { kind: "hide" | "keep" | "leave" | "detach" | "reopen" }
  | { kind: "category"; category: WordKind }
  | { kind: "attach"; base: string }
  | { kind: "link"; candidate: number };

/** Hiding, leaving visible and the ten categories are offered for every word. */
export interface WordActions {
  /** Absent when the word is hidden already. */
  hide: boolean;
  /** Leaves it visible at once. */
  keep: boolean;
  /** Where a sensitive value is left visible, only once confirmed. */
  leave: Span | null;
  detach: boolean;
  /** Goes back on the user's choice about this word. */
  reopen: boolean;
  /** Names this spelling may be attached to. */
  attach: { key: string; original: string }[];
  /** Saved identities a question may be linked to. */
  links: IdentityCandidate[];
}

export interface Word {
  id: string;
  text: string;
  /** Unknown for a possible miss and for what was left in clear without one. */
  category: WordCategory | null;
  state: WordState;
  occurrences: Occurrence[];
  /** Preview only. Absent when the native side gives none. */
  replacement?: string;
  actions: WordActions;
  /** A possible miss the current screen folds behind a button. */
  folded: boolean;
  attachedTo?: string;
  /** The admitted name this spelling resembles. */
  /** The plural of a word which is hidden. */
  plural?: boolean;
  near?: string;
  /** What it is: the chosen category, or what the review takes it for. */
  kind: WordKind | null;
  /** The category the user chose for it. */
  chosen?: WordKind;
  /** Names it is written with in one compound, which stays hidden while one of them does. */
  compound: string[];
  /** Hiding it would leave a neutral label and nothing says what it is: the user is asked. */
  choose: boolean;
  /** A sensitive value the user confirmed as visible: always flagged. */
  confirmed: boolean;
}

export interface Answer extends Span {
  category: PendingOccurrence["category"];
  decision: ReviewDecision;
  /** A link is kept by identity: its index belongs to one review only. */
  linked?: Pick<IdentityCandidate, "original" | "pseudonym">;
}

export interface Snapshot {
  actions: NameAction[];
  answers: Answer[];
}

type Edit = { actions: NameAction[]; answers: Map<string, Answer> };
type Op = (edit: Edit) => void;
/** The categories a word can get without a correction. */
type Named = "person" | "place" | "organization";
type Kind = "hide" | "keep" | "detach" | Named;
/** What one native source says about a word. */
interface Part {
  state: WordState;
  category: WordCategory | null;
  occurrences: Span[];
  replacement?: string;
  ops: Partial<Record<Kind, Op>>;
  kind: WordKind | null;
  /** A name, whose own decision shows it: never left as a sensitive value. */
  name?: boolean;
  /** Decides its positions: a name, a value, a question, a rejected name. */
  holds?: boolean;
  /** What the copy replaces around them: a compound name goes whole. */
  covers?: Span[];
  /** A rejected name: what another word replaces around it is hidden all the same. */
  yields?: boolean;
  /** Holding parts of the word decide all its positions: it has their state. */
  follows?: boolean;
  /** A question about sensitive data: hiding it gives a neutral label. */
  neutral?: boolean;
}
interface Entry {
  text: string;
  parts: Part[];
  folded: boolean[];
  attach: { key: string; original: string }[];
  attachKey?: string;
  /** Name keys the user's decisions about this word may bear. */
  keys: Set<string>;
  links: { candidates: IdentityCandidate[]; item: PendingOccurrence }[];
  attachedTo?: string;
  near?: string;
  /** What hiding it makes of it, where the word itself has no way of its own. */
  alias?: AliasKind;
}

const spanKey = ({ start, end }: Span) => `${start}:${end}`;
export const questionKey = (item: Span & { category: string }) => `${spanKey(item)}:${item.category}`;

const fromNative: Record<string, WordCategory> = {
  person: "personne", organization: "organisme", location: "lieu", address: "lieu", date: "date",
  iban: "numero", nir: "numero", phone_number: "numero", siren: "numero", siret: "numero",
  credit_card: "numero", bank_account: "numero", case_id: "numero", passport: "numero",
  license_plate: "numero", employee_id: "numero", student_id: "numero", driving_licence: "numero",
  identity_card: "numero",
};
const fromKind: Record<ReplacedValue["kind"], WordCategory> = {
  birth_date: "date", date: "date", case_number: "numero", postal_code: "lieu", street: "lieu", place: "lieu",
  department: "lieu", department_code: "lieu", organization: "organisme", cedex: "lieu", address_line: "lieu",
  masked: "autre", person: "personne", address: "lieu",
};
const fromReason: Record<KeptValue["reason"], WordCategory | null> = {
  model_birth_label: "date", not_a_birth_date: "date", temporal: "date", public_number: "numero",
  geography: "lieu", ordinary_words: null, user_kept: null,
};
export const categoryOf = (native: string): WordCategory => fromNative[native] ?? "autre";
const isNamed = (kind: WordKind): kind is Named => kind === "person" || kind === "place" || kind === "organization";
/** The colour of each category the user can choose. */
const colour: Record<WordKind, WordCategory> = {
  person: "personne", place: "lieu", organization: "organisme", address: "lieu", date: "date", phone: "numero",
  email: "autre", reference: "numero", official_number: "numero", other: "autre",
};
const urgency: Record<WordState, number> = { question: 0, oubli: 1, visible: 2, hidden: 3 };

/** Whether this answer is one the export accepts for this question. */
function accepts(item: PendingOccurrence, decision: ReviewDecision) {
  switch (decision.action) {
    case "keep": return item.canKeepInClear !== false;
    case "substitute": return item.reason === "identifier";
    case "separate": return item.reason !== "identifier";
    case "mask_ambiguous_person": return item.canMaskAmbiguousPerson === true;
    case "exclude_false_positive": return item.canExcludeAsFalsePositive === true;
    case "reclassify_identity": return item.canReclassifyIdentity === true && decision.category !== item.category;
    case "link": return item.candidates[decision.candidate]?.compatible === true;
  }
}

/** The decision this answer is for that question, or none if it cannot apply. */
export function decisionFor(item: PendingOccurrence, answer: Answer): ReviewDecision | null {
  let { decision } = answer;
  if (decision.action === "link") {
    const candidate = item.candidates.findIndex(entry => entry.original === answer.linked?.original
      && entry.pseudonym === answer.linked?.pseudonym && entry.compatible);
    decision = { action: "link", candidate };
  }
  return accepts(item, decision) ? decision : null;
}

/** The standard answers aligned on this review, as the native side takes them. */
export function decisionsFor(review: ReviewDraft, snapshot: Snapshot) {
  const answers = new Map(snapshot.answers.map(answer => [questionKey(answer), answer]));
  return (review.identifierReviews ?? []).map(item => {
    const answer = answers.get(questionKey(item));
    return answer && decisionFor(item, answer) || { action: "automatic" as const };
  });
}

export function answerTo(item: PendingOccurrence, decision: ReviewDecision): Answer {
  const { start, end, category } = item;
  const candidate = decision.action === "link" ? item.candidates[decision.candidate] : undefined;
  return { start, end, category, decision,
    ...(candidate && { linked: { original: candidate.original, pseudonym: candidate.pseudonym } }) };
}

export function reviewModel(review: ReviewDraft, snapshot: Snapshot) {
  const offsets = positions(review.text);
  const index = (byte: number) => {
    const at = offsets.units[byte]!;
    if (offsets.bytes[at] !== byte + 1) throw new RangeError("A native range does not fit the text");
    return at;
  };
  const written = (span: Span) => review.text.slice(index(span.start), index(span.end));

  const entries = new Map<string, Entry>();
  const idOfKey = new Map<string, string>();
  const entry = (text: string, key?: string) => {
    const id = (key !== undefined && idOfKey.get(key)) || text.replace(/\s+/gu, " ");
    if (key !== undefined) idOfKey.set(key, id);
    let found = entries.get(id);
    if (!found) entries.set(id, found = { text, parts: [], folded: [], attach: [], links: [], keys: new Set() });
    if (key !== undefined) found.keys.add(key);
    return found;
  };
  const push = (action: NameAction): Op => edit => { edit.actions = withAction(edit.actions, action); };
  const drop = (matches: (action: NameAction) => boolean): Op =>
    edit => { edit.actions = edit.actions.filter(action => !matches(action)); };
  const startsIn = (action: NameAction, occurrences: Span[]) => "start" in action
    && occurrences.some(span => span.start <= action.start && action.start < span.end);
  const decided = (key: string) => (action: NameAction) =>
    (action.action === "is_name" || action.action === "not_a_name") && action.key === key;

  const names = review.names;
  const bases = (names?.names ?? []).filter((name: NameEntry) => name.attachedTo === undefined && !name.added);
  const nameByKey = new Map((names?.names ?? []).map(name => [name.key, name]));

  for (const name of names?.names ?? []) {
    const found = entry(name.original, name.key);
    const ask = name.status === "ask";
    const ops: Part["ops"] = {};
    if (ask) ops.hide = push({ action: "is_name", key: name.key });
    if (name.added) {
      // What the user added is left visible by taking that back.
      const added = (action: NameAction) => ["add_name", "recategorize", "hide_as"].includes(action.action)
        && startsIn(action, name.occurrences);
      if (snapshot.actions.some(added)) ops.keep = drop(added);
    } else {
      ops.keep = push({ action: "not_a_name", key: name.key });
      if (name.attachedTo !== undefined) ops.detach = push({ action: "detach", key: name.key });
    }
    found.attachedTo = name.attachedTo && (nameByKey.get(name.attachedTo)?.original ?? name.attachedTo);
    found.parts.push({ holds: true, name: true, state: ask ? "question" : "hidden", category: "personne", kind: "person",
      occurrences: name.parts, covers: name.occurrences, replacement: name.pseudonym, ops });
  }

  const rejected = new Map((names?.rejected ?? []).map(name => [name.key, name]));
  // The native side lists a word once per reason; one word takes one decision.
  const candidates = new Map<string, NameCandidate[]>();
  for (const candidate of names?.candidates ?? []) {
    candidates.set(candidate.key, [...candidates.get(candidate.key) ?? [], candidate]);
  }
  for (const listed of candidates.values()) {
    const candidate = listed[0]!;
    const occurrences = listed.flatMap(entry => entry.occurrences).sort((a, b) => a.start - b.start);
    const found = entry(candidate.surface, candidate.key);
    const near = listed.find(entry => entry.near !== undefined)?.near;
    if (near !== undefined) found.near = nameByKey.get(near)?.original ?? near;
    // An admitted spelling close to another one is already hidden.
    if (nameByKey.has(candidate.key)) continue;
    const ops: Part["ops"] = {
      place: push({ action: "declare_place", ...occurrences[0]! }),
      organization: push({ action: "declare_organization", ...occurrences[0]! }),
    };
    if (candidate.attach !== false) {
      ops.person = push({ action: "is_name", key: candidate.key });
      found.attach = bases.map(({ key, original }) => ({ key, original }));
      found.attachKey = candidate.key;
    } else {
      const add = listed.find(entry => entry.add)?.add;
      if (add) ops.person = push({ action: "add_name", ...add });
    }
    if (listed.some(entry => entry.reason === "model_person_not_admitted")) found.alias = "person";
    found.folded.push(listed.every(foldedByDefault));
    // A word the user rejected is their choice, not a possible miss.
    found.parts.push({ state: rejected.has(candidate.key) ? "visible" : "oubli", category: null,
      occurrences, ops, kind: null });
  }
  const values = new Set<string>();
  for (const value of names?.replaced ?? []) {
    value.occurrences.forEach(span => values.add(spanKey(span)));
    const forced = (action: NameAction) => action.action === "replace_kept" && startsIn(action, value.occurrences);
    const passage = (action: NameAction) => action.action === "hide_passage" && startsIn(action, value.occurrences);
    const ops: Part["ops"] = {};
    if (snapshot.actions.some(forced)) ops.keep = drop(forced);
    else if (value.kind === "masked" && snapshot.actions.some(passage)) ops.keep = drop(passage);
    else if (value.canKeep) ops.keep = push({ action: "keep_value", ...value.occurrences[0]! });
    entry(value.original).parts.push({ holds: true, state: "hidden", category: fromKind[value.kind],
      kind: kindOfValue[value.kind], occurrences: value.occurrences, replacement: value.replacement || undefined, ops });
  }
  for (const value of names?.kept ?? []) {
    const chosen = (action: NameAction) => action.action === "keep_value" && startsIn(action, value.occurrences);
    const ops: Part["ops"] = {};
    if (value.reason === "user_kept") {
      // A code written after a kept place follows it and has no choice of its own.
      if (snapshot.actions.some(chosen)) ops.hide = drop(chosen);
    } else if (value.canReplace) {
      ops.hide = push({ action: "replace_kept", ...value.occurrences[0]! });
    }
    entry(value.original).parts.push({ state: "visible", kind: value.kind ? kindOfValue[value.kind] : null,
      category: value.kind ? fromKind[value.kind] : fromReason[value.reason],
      occurrences: value.occurrences, ops });
  }

  const answers = new Map(snapshot.answers.map(answer => [questionKey(answer), answer]));
  const voices = new Set((names?.voices ?? []).map(spanKey));
  for (const item of review.identifierReviews ?? []) {
    const key = questionKey(item);
    const answer = answers.get(key);
    const decision = answer ? decisionFor(item, answer) : null;
    const category = decision?.action === "reclassify_identity" ? decision.category : item.category;
    const set = (next: ReviewDecision): Op => edit => { edit.answers.set(key, answerTo(item, next)); };
    const ops: Part["ops"] = { hide: set(proposedAnswer(item)) };
    if (item.canKeepInClear !== false) ops.keep = set({ action: "keep" });
    if (item.canReclassifyIdentity === true) {
      for (const [kind, other] of [["person", "person"], ["place", "location"], ["organization", "organization"]] as const) {
        if (other === category) continue;
        ops[kind] = set(other === item.category ? proposedAnswer(item) : { action: "reclassify_identity", category: other });
      }
    }
    // A company is written in capitals or not, and spaced or cut as the file
    // has it: one company, one answer.
    const found = entry(written(item), item.category === "organization"
      ? `organization ${written(item).replace(/\s+/g, " ").toLocaleLowerCase("fr")}` : undefined);
    found.links.push({ candidates: item.candidates, item });
    // A name typed for a voice: hiding it gives a fictitious name of a person,
    // so it is one, and no category is asked first.
    const voice = category === "sensitive_data" && voices.has(spanKey(item));
    found.parts.push({ holds: true, neutral: category === "sensitive_data" && !voice,
      kind: voice ? "person" : kindOfCategory(category), state: !decision ? "question" : decision.action === "keep"
        || decision.action === "exclude_false_positive" ? "visible" : "hidden",
      category: voice ? "personne" : fromNative[category] ?? "autre", occurrences: [item], ops });
  }

  // Replaced by a rule without a question.
  for (const entity of review.entities) {
    if (values.has(spanKey(entity))) continue;
    entry(written(entity)).parts.push({ holds: true, state: "hidden", category: fromNative[entity.category] ?? "autre",
      kind: kindOfCategory(entity.category),
      occurrences: [entity], replacement: entity.pseudonym ?? undefined, ops: {} });
  }

  // A rejected name may be in no other list: the choice can still be taken back.
  for (const { key, original, occurrences } of rejected.values()) {
    // A rejected name decides its places: hiding it is the whole gesture.
    entry(original, key).parts.push({ holds: true, yields: true, state: "visible", category: null, kind: null,
      occurrences, ops: { hide: push({ action: "is_name", key }) } });
  }

  // A value left in clear is in no other list. One value, however it is spaced.
  for (const span of names?.confirmed ?? []) {
    const letters = written(span).replace(/[^\p{L}\p{N}]/gu, "").toLocaleLowerCase("fr");
    const found = entry(written(span), `left ${letters}`);
    const row = [...names?.chosen ?? []].find(choice => choice.span.start === span.start);
    found.parts.push({ state: "visible", category: row ? colour[row.category] : null, kind: row?.category ?? null,
      occurrences: [span], ops: {} });
  }

  /**
   * A place may be listed twice: a possible miss under a question, a value kept
   * by a rule under a hidden name. Only what holds it says what the copy does
   * there. Within one word the other listing takes that state; a place which
   * other words hold entirely is theirs alone.
   */
  const letters = (span: Span) => [...written(span).matchAll(/[\p{L}\p{N}]/gu)]
    .map(letter => index(span.start) + letter.index);
  function holding(parts: Part[]) {
    const held = new Map<number, WordState>();
    for (const part of parts) {
      if (!part.holds) continue;
      for (const at of (part.covers ?? part.occurrences).flatMap(letters)) {
        if (!held.has(at) || urgency[part.state] < urgency[held.get(at)!]) held.set(at, part.state);
      }
    }
    /** The most urgent state there, or none when a letter is left free. */
    return (span: Span) => {
      const states = letters(span).map(at => held.get(at));
      if (states.some(state => !state)) return undefined;
      return (states as WordState[]).sort((a, b) => urgency[a] - urgency[b])[0];
    };
  }
  const anywhere = holding([...entries.values()].flatMap(noted => noted.parts).filter(part => !part.yields));
  function follow(noted: Entry) {
    const here = holding(noted.parts);
    noted.parts = noted.parts.flatMap(part => {
      if (part.holds && !part.yields || !part.occurrences.length) return [part];
      const covered = (span: Span) => anywhere(span) !== undefined || !part.yields && here(span) !== undefined;
      const free = part.occurrences.filter(span => !covered(span));
      if (free.length === part.occurrences.length) return [part];
      const taken = part.occurrences.filter(covered);
      const rest: Part[] = free.length ? [{ ...part, occurrences: free }] : [];
      // The choice of a rejected name stays to be taken back where it is.
      const state = part.yields ? anywhere(taken[0]!) : here(taken[0]!);
      if (state) rest.push({ ...part, occurrences: taken, state, follows: true });
      else if (!free.length && part.yields) rest.push({ ...part, occurrences: [] });
      return rest;
    });
  }

  /** Whether this decision of the user bears on this word. */
  function about(word: Word, noted: Entry) {
    // Confirmations which show this word, from whichever writing they were made.
    const showing = new Set((names?.confirmed ?? [])
      .filter(span => word.occurrences.some(at => at.start < span.end && span.start < at.end))
      .flatMap(span => span.by));
    return (action: NameAction) => {
      if (action.action === "leave_sensitive" && showing.has(action.start)) return true;
      if (action.action === "attach") return noted.keys.has(action.variant);
      if ("key" in action) return noted.keys.has(action.key);
      return word.occurrences.some(at => at.start <= action.start && action.start < at.end
        || action.start <= at.start && at.end <= action.end);
    };
  }
  /** Takes back every choice about the word. */
  function reset(edit: Edit, word: Word, noted: Entry) {
    const mine = about(word, noted);
    edit.actions = edit.actions.filter(action => !mine(action));
    for (const { item } of noted.links) edit.answers.delete(questionKey(item));
  }

  /** The user's choices which show this word: hiding it takes them back. */
  function shown(word: Word, noted: Entry) {
    const mine = about(word, noted);
    const showing = (action: NameAction) => mine(action)
      && (action.action === "leave_sensitive" || action.action === "keep_value");
    return snapshot.actions.some(showing) ? showing : null;
  }
  /** Whether the review has no way to hide it but behind a neutral label. */
  const neutralHide = (noted: Entry) => noted.parts
    .filter(part => !part.follows && part.state !== "hidden")
    .every(part => !part.ops.hide || part.neutral);

  const built = new Map<string, { word: Word; entry: Entry }>();
  for (const [id, noted] of entries) {
    follow(noted);
    // A source without any position (a rejected name written again elsewhere)
    // says nothing about a word which has occurrences.
    const located = noted.parts.filter(part => part.occurrences.length)
      .sort((x, y) => urgency[x.state] - urgency[y.state]);
    if (located.length) noted.parts = located;
    // What follows comes last: the category and the pseudonym are the holder's.
    const parts = [...noted.parts].sort((a, b) =>
      urgency[a.state] - urgency[b.state] || Number(a.follows ?? false) - Number(b.follows ?? false));
    if (!parts.length) continue;
    const seen = new Map<string, Occurrence>();
    for (const part of parts) {
      for (const { start, end } of part.occurrences) {
        const key = `${start}:${end}`;
        if (!seen.has(key)) seen.set(key, { start, end, from: index(start), to: index(end), state: part.state });
      }
    }
    /** Offered when some part can do it and none of the parts which need it cannot. */
    const offers = (kind: Kind, needs: (part: Part) => boolean) =>
      some(kind) && parts.every(part => part.ops[kind] || part.follows || !needs(part));
    // Hiding or keeping is the holder's choice alone.
    const some = (kind: Kind) => parts.some(part => part.ops[kind]
      && !(part.follows && (kind === "hide" || kind === "keep")));
    const link = noted.links.length === 1 && parts.filter(part => !part.follows).length === 1 ? noted.links[0]! : undefined;
    const occurrences = [...seen.values()].sort((a, b) => a.start - b.start || a.end - b.end);
    const state = parts[0]!.state;
    const meets = (span: Span) => occurrences.some(at => at.start < span.end && span.start < at.end);
    const chosen = names?.chosen?.find(choice => meets(choice.span))?.category;
    const keep = state !== "visible" && state !== "oubli"
      && offers("keep", part => part.state === "question" || part.state === "hidden");
    const written = (names?.names ?? []).filter(name => name.occurrences.some(meets));
    const compound = noted.keys.size
      ? written.filter(name => !noted.keys.has(name.key)).map(name => name.original) : [];
    // A name is shown by its own decision; anything else which the review does
    // not leave at once is a sensitive value.
    const sensitive = !keep && (state === "question" || state === "hidden")
      && !written.length ? occurrences.find(at => at.state === state) : undefined;
    const kind = state === "question" && occurrences.some(at => at.state === "oubli") ? null
      : chosen ?? parts.find(part => part.kind !== null)?.kind ?? null;
    // What the word is, when the review or the model says.
    const known = [chosen, ...parts.map(part => part.kind),
      ...(names?.suggested ?? []).filter(entry => meets(entry.span)).map(entry => entry.category), noted.alias]
      .find(isAlias);
    noted.alias = !kind || kind === "other" || isAlias(kind) ? known : undefined;
    const word: Word = {
      id, text: noted.text,
      category: chosen ? colour[chosen] : parts.find(part => part.category !== null)?.category ?? null,
      // Not wholly that yet while a writing of it is still missed: none is pressed.
      kind, choose: false,
      chosen, compound, confirmed: (names?.confirmed ?? []).some(meets),
      state,
      occurrences,
      replacement: parts.find(part => part.replacement !== undefined)?.replacement,
      actions: {
        hide: state !== "hidden",
        keep,
        leave: sensitive ? { start: sensitive.start, end: sensitive.end } : null,
        detach: some("detach"), reopen: false,
        attach: noted.attach,
        links: link ? link.candidates.filter(candidate => candidate.compatible) : [],
      },
      folded: noted.folded.length === parts.length && noted.folded.every(Boolean),
      attachedTo: noted.attachedTo, near: noted.near,
    };
    word.actions.reopen = snapshot.actions.some(about(word, noted))
      || noted.links.some(({ item }) => answers.has(questionKey(item)));
    word.choose = word.actions.hide && !word.confirmed && !shown(word, noted) && neutralHide(noted)
      && !noted.alias && (!kind || kind === "other");
    built.set(id, { entry: noted, word });
  }
  const words = [...built.values()].map(({ word }) => word).sort((a, b) =>
    (a.occurrences[0]?.start ?? Infinity) - (b.occurrences[0]?.start ?? Infinity) || a.text.localeCompare(b.text));
  // The plural of a hidden word: the question says it is one more.
  const singulars = new Set(words.filter(word => word.state === "hidden" && word.kind !== "person")
    .map(word => word.text.toLocaleLowerCase("fr")));
  for (const word of words) {
    const lower = word.text.toLocaleLowerCase("fr");
    word.plural = word.state === "question" && /[sx]$/u.test(lower) && singulars.has(lower.slice(0, -1));
  }

  const begin = (): Edit => ({ actions: snapshot.actions,
    answers: new Map(snapshot.answers.map(answer => [questionKey(answer), answer])) });
  const end = (edit: Edit): Snapshot => ({ actions: edit.actions, answers: [...edit.answers.values()] });

  /** The next snapshot, or `null` when the word does not offer this gesture. */
  function apply(id: string, gesture: Gesture): Snapshot | null {
    const chosen = built.get(id);
    if (!chosen) return null;
    const { word, entry: noted } = chosen;
    const edit = begin();
    if (gesture.kind === "attach") {
      if (noted.attachKey === undefined || !word.actions.attach.some(base => base.key === gesture.base)) return null;
      edit.actions = withAction(edit.actions, { action: "attach", variant: noted.attachKey, base: gesture.base });
    } else if (gesture.kind === "category") {
      const { category } = gesture;
      const at = word.occurrences[0];
      if (category === word.kind || !at) return null;
      // Where the review has its own way, it keeps the better pseudonym.
      // A question already in this category is answered by hiding it.
      const already = (part: Part) => part.state === "question" && part.kind === category;
      const own = isNamed(category) && !word.chosen
        && noted.parts.every(part => part.ops[category] || part.follows || already(part));
      if (own) {
        // What follows such a question then has nothing to declare.
        const same = noted.parts.some(already);
        for (const part of noted.parts) {
          if (!part.follows || !same) (already(part) ? part.ops.hide : part.ops[category as Named])?.(edit);
        }
      }
      else {
        reset(edit, word, noted);
        const written = noted.parts.find(part => part.name)?.occurrences[0] ?? at;
        edit.actions = withAction(edit.actions,
          { action: isAlias(category) ? "hide_as" : "recategorize", start: written.start, end: written.end, category });
      }
    } else if (gesture.kind === "link") {
      const candidate = word.actions.links.find(entry => entry.id === gesture.candidate);
      if (!candidate) return null;
      const { item } = noted.links[0]!;
      edit.answers.set(questionKey(item),
        answerTo(item, { action: "link", candidate: item.candidates.indexOf(candidate) }));
    } else if (gesture.kind === "reopen") {
      if (!word.actions.reopen) return null;
      reset(edit, word, noted);
    } else if (gesture.kind === "leave") {
      const span = word.actions.leave;
      if (!span) return null;
      edit.actions = withAction(edit.actions, { action: "leave_sensitive", ...span });
    } else if (gesture.kind === "detach") {
      if (!word.actions.detach) return null;
      for (const part of noted.parts) part.ops.detach?.(edit);
    } else if (gesture.kind === "keep") {
      if (!word.actions.keep) return null;
      for (const part of noted.parts) {
        if (!part.follows && part.state !== "visible") part.ops.keep?.(edit);
      }
    } else {
      if (!word.actions.hide) return null;
      // Hiding again takes back what showed the word.
      const showing = shown(word, noted);
      if (showing) edit.actions = edit.actions.filter(action => !showing(action));
      else if (word.confirmed) reset(edit, word, noted);
      else if (noted.alias && neutralHide(noted)) hideAs(edit, word, noted, noted.alias);
      else {
        const open = noted.parts.filter(part => !part.follows && part.state !== "hidden");
        const able = open.filter(part => part.ops.hide);
        for (const part of able) part.ops.hide!(edit);
        // The review has no way of its own: the passage itself is hidden.
        const at = word.occurrences.find(item => item.state !== "hidden");
        if (!able.length && at) {
          edit.actions = withAction(edit.actions, { action: "hide_passage", start: at.start, end: at.end });
        }
      }
    }
    return end(edit);
  }

  /** Hides the word with a fictitious writing of this category. */
  function hideAs(edit: Edit, word: Word, noted: Entry, category: AliasKind) {
    const at = word.occurrences.find(item => item.state !== "hidden") ?? word.occurrences[0]!;
    reset(edit, word, noted);
    edit.actions = withAction(edit.actions, { action: "hide_as", start: at.start, end: at.end, category });
  }

  /** Answers every open question protectively, as one step. */
  function hideAll(): Snapshot | null {
    const open = [...built.values()]
      .filter(({ entry: noted }) => noted.parts.some(part => part.state === "question" && !part.follows));
    if (!open.length) return null;
    const edit = begin();
    for (const { word, entry: noted } of open) {
      if (noted.alias && neutralHide(noted)) hideAs(edit, word, noted, noted.alias);
      else for (const part of noted.parts) if (part.state === "question" && !part.follows) part.ops.hide?.(edit);
    }
    return end(edit);
  }

  /** The next snapshot with one more passage to hide, by its native range. */
  function hidePassage({ start, end }: Span, category?: WordKind): Snapshot {
    const edit = begin();
    edit.actions = withAction(edit.actions, !category ? { action: "hide_passage", start, end }
      : { action: isAlias(category) ? "hide_as" : "recategorize", start, end, category });
    return { actions: edit.actions, answers: [...edit.answers.values()] };
  }

  /** What the model took these bytes for, where the review names no category. */
  const suggestedAt = ({ start, end }: Span) => names?.suggested
    ?.filter(entry => entry.span.start < end && start < entry.span.end).map(entry => entry.category).find(isAlias);

  return { words, questions: words.filter(word => word.state === "question").length, apply, hideAll, hidePassage,
    suggestedAt };
}
