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
  | { kind: "hide" | "keep" | "person" | "place" | "organization" | "detach" | "reopen" }
  | { kind: "recategorize"; category: WordKind }
  | { kind: "attach"; base: string }
  | { kind: "link"; candidate: number };

export interface WordActions {
  hide: boolean;
  keep: boolean;
  person: boolean;
  place: boolean;
  organization: boolean;
  detach: boolean;
  /** What else the native side accepts a hidden word to be. */
  recategorize: WordKind[];
  /** Goes back on the user's answer about this word. */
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
  near?: string;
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
type Kind = Exclude<Gesture["kind"], "attach" | "link" | "recategorize">;
/** What one native source says about a word. */
interface Part {
  state: WordState;
  category: WordCategory | null;
  occurrences: Span[];
  replacement?: string;
  ops: Partial<Record<Kind, Op>>;
  again?: Partial<Record<WordKind, Op>>;
}
interface Entry {
  text: string;
  parts: Part[];
  folded: boolean[];
  attach: { key: string; original: string }[];
  attachKey?: string;
  links: { candidates: IdentityCandidate[]; item: PendingOccurrence }[];
  attachedTo?: string;
  near?: string;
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
  masked: "autre",
};
const fromReason: Record<KeptValue["reason"], WordCategory | null> = {
  model_birth_label: "date", not_a_birth_date: "date", temporal: "date", public_number: "numero",
  geography: "lieu", ordinary_words: null, user_kept: null,
};
export const categoryOf = (native: string): WordCategory => fromNative[native] ?? "autre";
const target = { person: "personne", place: "lieu", organization: "organisme" } as const;
const isCategory = (kind: Kind): kind is keyof typeof target => kind in target;
/** A question already in the wanted category is answered by hiding it. */
const already = (part: Part, kind: Kind) => part.state === "question" && isCategory(kind) && part.category === target[kind];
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
    if (!found) entries.set(id, found = { text, parts: [], folded: [], attach: [], links: [] });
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
  /** One choice for each category the native side announces for this range. */
  const again = (span: Span | undefined, kinds: WordKind[] = []): Part["again"] => span && Object.fromEntries(
    kinds.map(category => [category, push({ action: "recategorize", start: span.start, end: span.end, category })]));
  /** Choices about a range of this word: only taking them back shows it again. */
  const takeBack = (kind: "recategorize" | "hide_passage", occurrences: Span[]) => {
    const made = (action: NameAction) => action.action === kind && startsIn(action, occurrences);
    return snapshot.actions.some(made) ? drop(made) : undefined;
  };

  for (const name of names?.names ?? []) {
    const found = entry(name.original, name.key);
    const ask = name.status === "ask";
    const ops: Part["ops"] = {};
    if (ask) ops.hide = push({ action: "is_name", key: name.key });
    if (name.added) {
      const added = (action: NameAction) => action.action === "add_name" && startsIn(action, name.occurrences);
      if (snapshot.actions.some(added)) ops.keep = drop(added);
    } else {
      ops.keep = push({ action: "not_a_name", key: name.key });
      if (name.attachedTo !== undefined) ops.detach = push({ action: "detach", key: name.key });
      if (snapshot.actions.some(decided(name.key))) ops.reopen = drop(decided(name.key));
    }
    found.attachedTo = name.attachedTo && (nameByKey.get(name.attachedTo)?.original ?? name.attachedTo);
    const corrected = takeBack("recategorize", name.occurrences);
    if (corrected) ops.reopen = corrected;
    found.parts.push({ state: ask ? "question" : "hidden", category: "personne",
      occurrences: name.parts, replacement: name.pseudonym, ops, again: again(name.parts[0], name.corrections) });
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
    found.folded.push(listed.every(foldedByDefault));
    // A word the user rejected is their choice, not a possible miss.
    found.parts.push({ state: rejected.has(candidate.key) ? "visible" : "oubli", category: null,
      occurrences, ops });
  }
  const values = new Set<string>();
  for (const value of names?.replaced ?? []) {
    value.occurrences.forEach(span => values.add(spanKey(span)));
    const forced = (action: NameAction) => action.action === "replace_kept" && startsIn(action, value.occurrences);
    const ops: Part["ops"] = {};
    const passage = value.kind === "masked" ? takeBack("hide_passage", value.occurrences) : undefined;
    const corrected = takeBack("recategorize", value.occurrences);
    if (snapshot.actions.some(forced)) ops.keep = drop(forced);
    else if (passage) ops.keep = passage;
    else if (value.canKeep) ops.keep = push({ action: "keep_value", ...value.occurrences[0]! });
    if (corrected) ops.reopen = corrected;
    entry(value.original).parts.push({ state: "hidden", category: fromKind[value.kind],
      occurrences: value.occurrences, replacement: value.replacement || undefined, ops,
      again: again(value.occurrences[0], value.corrections) });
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
    entry(value.original).parts.push({ state: "visible",
      category: value.kind ? fromKind[value.kind] : fromReason[value.reason],
      occurrences: value.occurrences, ops });
  }

  const answers = new Map(snapshot.answers.map(answer => [questionKey(answer), answer]));
  for (const item of review.identifierReviews ?? []) {
    const key = questionKey(item);
    const answer = answers.get(key);
    const decision = answer ? decisionFor(item, answer) : null;
    const category = decision?.action === "reclassify_identity" ? decision.category : item.category;
    const set = (next: ReviewDecision): Op => edit => { edit.answers.set(key, answerTo(item, next)); };
    const ops: Part["ops"] = { hide: set(proposedAnswer(item)) };
    if (item.canKeepInClear !== false) ops.keep = set({ action: "keep" });
    if (decision) ops.reopen = edit => { edit.answers.delete(key); };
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
    found.parts.push({ state: !decision ? "question" : decision.action === "keep"
      || decision.action === "exclude_false_positive" ? "visible" : "hidden",
    category: fromNative[category] ?? "autre", occurrences: [item], ops });
  }

  // Replaced by a rule without a question. A names review cannot leave these in
  // clear, so they offer nothing.
  for (const entity of review.entities) {
    if (values.has(spanKey(entity))) continue;
    entry(written(entity)).parts.push({ state: "hidden", category: fromNative[entity.category] ?? "autre",
      occurrences: [entity], replacement: entity.pseudonym ?? undefined, ops: {} });
  }

  // A rejected name may be in no other list: the choice can still be taken back.
  for (const { key, original, occurrences } of rejected.values()) {
    entry(original, key).parts.push({ state: "visible", category: null, occurrences,
      ops: { hide: push({ action: "is_name", key }), reopen: drop(decided(key)) } });
  }

  const built = new Map<string, { word: Word; entry: Entry }>();
  for (const [id, noted] of entries) {
    // A source without any position (a rejected name written again elsewhere)
    // says nothing about a word which has occurrences: it only keeps the way
    // back on a choice, and not even that once the word is hidden.
    const located = noted.parts.filter(part => part.occurrences.length)
      .sort((a, b) => urgency[a.state] - urgency[b.state]);
    if (located.length) {
      const ways = located[0]!.state === "hidden" ? [] : noted.parts
        .filter(part => !part.occurrences.length && part.ops.reopen)
        .map(part => ({ ...part, state: located[0]!.state, ops: { reopen: part.ops.reopen } }));
      noted.parts = [...located, ...ways];
    }
    const parts = [...noted.parts].sort((a, b) => urgency[a.state] - urgency[b.state]);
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
      parts.some(part => part.ops[kind]) && parts.every(part => part.ops[kind] || already(part, kind) || !needs(part));
    const asked = (part: Part) => part.state === "question";
    const some = (kind: Kind) => parts.some(part => part.ops[kind]);
    const link = noted.links.length === 1 && parts.length === 1 ? noted.links[0]! : undefined;
    built.set(id, { entry: noted, word: {
      id, text: noted.text,
      category: parts.find(part => part.category !== null)?.category ?? null,
      state: parts[0]!.state,
      occurrences: [...seen.values()].sort((a, b) => a.start - b.start || a.end - b.end),
      replacement: parts.find(part => part.replacement !== undefined)?.replacement,
      actions: {
        hide: offers("hide", asked),
        keep: offers("keep", part => part.state === "question" || part.state === "hidden"),
        person: offers("person", asked), place: offers("place", asked), organization: offers("organization", asked),
        detach: some("detach"), reopen: some("reopen"),
        recategorize: (["person", "place", "organization"] as const).filter(category =>
          parts.some(part => part.again?.[category])
          && parts.every(part => part.again?.[category] || part.state === "visible" || part.state === "oubli")),
        attach: noted.attach,
        links: link ? link.candidates.filter(candidate => candidate.compatible) : [],
      },
      folded: noted.folded.length === parts.length && noted.folded.every(Boolean),
      attachedTo: noted.attachedTo, near: noted.near,
    } });
  }
  const words = [...built.values()].map(({ word }) => word).sort((a, b) =>
    (a.occurrences[0]?.start ?? Infinity) - (b.occurrences[0]?.start ?? Infinity) || a.text.localeCompare(b.text));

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
    } else if (gesture.kind === "recategorize") {
      if (!word.actions.recategorize.includes(gesture.category)) return null;
      for (const part of noted.parts) part.again?.[gesture.category]?.(edit);
    } else if (gesture.kind === "link") {
      const candidate = word.actions.links.find(entry => entry.id === gesture.candidate);
      if (!candidate) return null;
      const { item } = noted.links[0]!;
      edit.answers.set(questionKey(item),
        answerTo(item, { action: "link", candidate: item.candidates.indexOf(candidate) }));
    } else {
      if (!word.actions[gesture.kind]) return null;
      const { kind } = gesture;
      // What is already in the wanted state keeps its answer, a link for one.
      for (const part of noted.parts) {
        if (kind === "hide" && part.state === "hidden") continue;
        if (kind === "keep" && part.state === "visible") continue;
        (already(part, kind) ? part.ops.hide : part.ops[kind])?.(edit);
      }
    }
    return end(edit);
  }

  /** Answers every open question protectively, as one step. */
  function hideAll(): Snapshot | null {
    const open = [...built.values()].flatMap(({ entry: noted }) => noted.parts)
      .filter(part => part.state === "question");
    if (!open.length) return null;
    const edit = begin();
    for (const part of open) part.ops.hide?.(edit);
    return end(edit);
  }

  /** The next snapshot with one more passage to hide, by its native range. */
  function hidePassage({ start, end }: Span): Snapshot {
    const edit = begin();
    edit.actions = withAction(edit.actions, { action: "hide_passage", start, end });
    return { actions: edit.actions, answers: [...edit.answers.values()] };
  }

  return { words, questions: words.filter(word => word.state === "question").length, apply, hideAll, hidePassage };
}
