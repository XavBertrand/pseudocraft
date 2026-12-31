import { expect, test } from "vitest";
import type { NameAction, ReviewDraft } from "../types/workspace";
import { wordKinds } from "./categories";
import { candidate, draft, name, question, rejectedName, spans } from "./fixtures";
import { decisionsFor, reviewModel, type Gesture, type Snapshot, type Word } from "./model";

const none: Snapshot = { actions: [], answers: [] };
const at = (actions: NameAction[]): Snapshot => ({ actions, answers: [] });
const model = (review: ReviewDraft, snapshot = none) => reviewModel(review, snapshot);
const word = (review: ReviewDraft, text: string, snapshot = none) => {
  const found = model(review, snapshot).words.filter(entry => entry.text === text);
  expect(found, text).toHaveLength(1);
  return found[0]!;
};
const offered = (entry: Word) => (["hide", "keep", "leave", "detach", "reopen"] as const)
  .filter(kind => entry.actions[kind]);
/** The three categories a review may have its own way of declaring. */
const as = (category: "person" | "place" | "organization"): Gesture => ({ kind: "category", category });

const text = "Martel et Rose écrivent à Zorvany depuis Belrive le 9 juin 2021, ref AB-44, courriel a@example.invalid, Lisières.";
const email = spans(text, "a@example.invalid")[0]!;
const review = draft(text, {
  names: [name(text, "Martel"), name(text, "Rose", { status: "ask" })],
  candidates: [candidate(text, "Zorvany")],
  replaced: [
    { kind: "place", original: "Belrive", replacement: "Valmont", occurrences: spans(text, "Belrive"), canKeep: true },
    { kind: "street", original: "AB-44", replacement: "CD-55", occurrences: spans(text, "AB-44"), canKeep: false },
  ],
  kept: [{ original: "9 juin 2021", reason: "temporal", occurrences: spans(text, "9 juin 2021"), canReplace: true }],
}, {
  identifierReviews: [question(text, "Lisières")],
  entities: [{ ...email, index: 0, category: "email", source: "rule", pseudonym: "b@courrier.invalid" }],
});

test("lists each source once, in reading order, with its state, category and preview", () => {
  expect(model(review).words.map(({ text, state, category, replacement }) => [text, state, category, replacement])).toEqual([
    ["Martel", "hidden", "personne", "Faux-Martel"],
    ["Rose", "question", "personne", "Faux-Rose"],
    ["Zorvany", "oubli", null, undefined],
    ["Belrive", "hidden", "lieu", "Valmont"],
    ["9 juin 2021", "visible", "date", undefined],
    ["AB-44", "hidden", "lieu", "CD-55"],
    ["a@example.invalid", "hidden", "autre", "b@courrier.invalid"],
    ["Lisières", "question", "organisme", undefined],
  ]);
  // A possible miss never counts as a question.
  expect(model(review).questions).toBe(2);
});

test.each([
  ["Martel", ["keep"]],
  ["Rose", ["hide", "keep"]],
  ["Zorvany", ["hide"]],
  ["Belrive", ["keep"]],
  ["AB-44", ["leave"]],
  ["9 juin 2021", ["hide"]],
  ["a@example.invalid", ["leave"]],
  ["Lisières", ["hide", "keep"]],
])("offers for %s what can be done at once, or once confirmed", (value, actions) => {
  expect(offered(word(review, value))).toEqual(actions);
  for (const kind of ["hide", "keep", "leave"] as const) {
    if (!actions.includes(kind)) expect(model(review).apply(value, { kind })).toBeNull();
  }
});

test("any word can be said to be any of the ten categories", () => {
  for (const entry of model(review).words) {
    for (const category of wordKinds) {
      const next = model(review).apply(entry.id, { kind: "category", category });
      expect(next === null, `${entry.text} ${category}`).toBe(category === entry.kind);
    }
  }
});

test("a sensitive value is left by its own action, taken back by hiding it again", () => {
  const span = spans(text, "AB-44")[0]!;
  const next = model(review).apply("AB-44", { kind: "leave" })!;
  expect(next.actions).toEqual([{ action: "leave_sensitive", ...span }]);
  const left = draft(text, { confirmed: [{ ...span, by: [span.start] }] });
  const entry = word(left, "AB-44", next);
  expect(entry).toMatchObject({ state: "visible", confirmed: true });
  expect(model(left, next).apply("AB-44", { kind: "hide" })).toEqual(none);
  expect(model(left, next).apply("AB-44", { kind: "reopen" })).toEqual(none);
});

test("taking back a value written two ways takes back that value only", () => {
  const source = "Le 03/04/2024, soit le 3 avril 2024. Tél. 06 11 22 33 44, IBAN FR76 3000.";
  const [first, second, phone, iban] = ["03/04/2024", "3 avril 2024", "06 11 22 33 44", "FR76 3000"]
    .map(value => spans(source, value)[0]!);
  const actions: NameAction[] = [first!, phone!, iban!].map(span => ({ action: "leave_sensitive", ...span }));
  const left = draft(source, { confirmed: [
    { ...first!, by: [first!.start] }, { ...second!, by: [first!.start] },
    { ...phone!, by: [phone!.start] }, { ...iban!, by: [iban!.start] },
  ] });
  for (const kind of ["reopen", "hide"] as const) {
    expect(model(left, at(actions)).apply("3 avril 2024", { kind })!.actions, kind).toEqual(actions.slice(1));
  }
});

test("a chosen category is the one shown, even under a neutral label", () => {
  const span = spans(text, "Belrive")[0]!;
  const chosen = draft(text, { replaced: [{ kind: "masked", original: "Belrive", replacement: "DONNEE-PROTEGEE-1",
    occurrences: [span], canKeep: false }], chosen: [{ span, category: "phone" }] });
  expect(word(chosen, "Belrive")).toMatchObject({ kind: "phone", chosen: "phone", category: "numero" });
});

test.each<[string, Gesture, NameAction]>([
  ["Martel", { kind: "keep" }, { action: "not_a_name", key: "martel" }],
  ["Rose", { kind: "hide" }, { action: "is_name", key: "rose" }],
  ["Rose", { kind: "keep" }, { action: "not_a_name", key: "rose" }],
  ["Zorvany", as("person"), { action: "is_name", key: "zorvany" }],
  ["Zorvany", as("place"), { action: "declare_place", ...spans(text, "Zorvany")[0]! }],
  ["Zorvany", as("organization"), { action: "declare_organization", ...spans(text, "Zorvany")[0]! }],
  ["Zorvany", { kind: "hide" }, { action: "hide_as", ...spans(text, "Zorvany")[0]!, category: "person" }],
  ["Belrive", { kind: "keep" }, { action: "keep_value", ...spans(text, "Belrive")[0]! }],
  ["Belrive", { kind: "category", category: "date" },
    { action: "recategorize", ...spans(text, "Belrive")[0]!, category: "date" }],
  ["9 juin 2021", { kind: "hide" }, { action: "replace_kept", ...spans(text, "9 juin 2021")[0]! }],
])("%s, %o, is one name action", (value, gesture, action) => {
  expect(model(review).apply(value, gesture)).toEqual(at([action]));
});

test.each([
  ["hide", { kind: "hide" }, { action: "separate" }],
  ["keep", { kind: "keep" }, { action: "keep" }],
  ["person", as("person"), { action: "reclassify_identity", category: "person" }],
  ["place", as("place"), { action: "reclassify_identity", category: "location" }],
] as const)("a standard question answers %s locally", (_, gesture, decision) => {
  const next = model(review).apply("Lisières", gesture)!;
  expect(next.actions).toEqual([]);
  expect(decisionsFor(review, next)).toEqual([decision]);
});

test("an answered question moves, shows its new category and can be reopened", () => {
  const moved = model(review).apply("Lisières", as("place"))!;
  expect(word(review, "Lisières", moved)).toMatchObject({ state: "hidden", category: "lieu" });
  // Back to its own category is the plain protective answer, not a reclassification.
  const back = model(review, moved).apply("Lisières", as("organization"))!;
  expect(decisionsFor(review, back)).toEqual([{ action: "separate" }]);
  const kept = model(review, moved).apply("Lisières", { kind: "keep" })!;
  expect(word(review, "Lisières", kept).state).toBe("visible");
  const reopened = model(review, kept).apply("Lisières", { kind: "reopen" })!;
  expect(reopened).toEqual(none);
});

test("never offers to leave in clear what the export refuses", () => {
  const only = draft(text, {}, { identifierReviews: [question(text, "AB-44",
    { category: "iban", reason: "identifier", canKeepInClear: false, canReclassifyIdentity: false })] });
  expect(offered(word(only, "AB-44"))).toEqual(["hide", "leave"]);
  expect(decisionsFor(only, model(only).apply("AB-44", { kind: "hide" })!)).toEqual([{ action: "substitute" }]);
});

test("a choice made on a value is taken back by removing its action", () => {
  const span = spans(text, "Belrive")[0]!;
  const kept = draft(text, { kept: [{ original: "Belrive", reason: "user_kept", occurrences: [span], canReplace: false }] });
  const chosen = at([{ action: "keep_value", ...span }]);
  expect(model(kept, chosen).apply("Belrive", { kind: "hide" })).toEqual(none);

  const date = spans(text, "9 juin 2021");
  const forced = draft(text, { replaced: [{ kind: "date", original: "9 juin 2021", replacement: "3 juin 2021",
    occurrences: date, canKeep: true }] });
  expect(model(forced, at([{ action: "replace_kept", ...date[0]! }])).apply("9 juin 2021", { kind: "keep" })).toEqual(none);

  // A code which only follows a kept place has no choice of its own.
  const code = draft(text, { kept: [{ original: "44", reason: "user_kept", occurrences: spans(text, "44"), canReplace: false }] });
  expect(offered(word(code, "44", chosen))).toEqual(["hide"]);
});

test("each word of a compound name has its own positions", () => {
  const source = "Élise Martel signe. Martel confirme.";
  const whole = [spans(source, "Élise Martel")[0]!, spans(source, "Martel")[1]!];
  const compound = draft(source, { names: [
    name(source, "Élise", { occurrences: [whole[0]!] }), name(source, "Martel", { occurrences: whole }),
  ] });
  expect(model(compound).words.map(entry => [entry.text, entry.occurrences.map(({ from, to }) => source.slice(from, to))]))
    .toEqual([["Élise", ["Élise"]], ["Martel", ["Martel", "Martel"]]]);
});

test("a value kept by the user keeps its category", () => {
  const kept = draft(text, { kept: [{ original: "Belrive", reason: "user_kept", kind: "place",
    occurrences: spans(text, "Belrive"), canReplace: false }] });
  expect(word(kept, "Belrive")).toMatchObject({ state: "visible", category: "lieu" });
});

test("a masked value is one word with its standard row, and its mask is not invented", () => {
  const span = spans(text, "Zorvany")[0]!;
  const masked = draft(text, { replaced: [{ kind: "masked", original: "Zorvany", replacement: "",
    occurrences: [span], canKeep: false }] },
  { entities: [{ ...span, index: 0, category: "sensitive_data", source: "nemo" }] });
  const entry = word(masked, "Zorvany", at([{ action: "replace_kept", ...span }]));
  expect(entry).toMatchObject({ state: "hidden", category: "autre", replacement: undefined });
  expect(entry.occurrences).toHaveLength(1);
  expect(entry.actions.keep).toBe(true);
});

test("one word found by several sources keeps every occurrence and question", () => {
  const source = "Orvane. Orvane, Orvane et Orvane.";
  const [first, second, third, fourth] = spans(source, "Orvane");
  const merged = draft(source, {
    candidates: [candidate(source, "Orvane", { occurrences: [third!] }),
      candidate(source, "Orvane", { reason: "capitalized_unknown", occurrences: [fourth!] })],
    questionGroups: [[0, 1]],
  }, { identifierReviews: [question(source, "Orvane"), question(source, "Orvane", {}, 1)] });
  const entry = word(merged, "Orvane");
  expect(entry.state).toBe("question");
  expect(entry.occurrences.map(({ start, state }) => [start, state])).toEqual([
    [first!.start, "question"], [second!.start, "question"], [third!.start, "oubli"], [fourth!.start, "oubli"]]);
  expect(model(merged).questions).toBe(1);
  // One answer covers both questions; the possible miss stays one.
  const hidden = model(merged).apply("Orvane", { kind: "hide" })!;
  expect(decisionsFor(merged, hidden)).toEqual([{ action: "separate" }, { action: "separate" }]);
  expect(word(merged, "Orvane", hidden).state).toBe("oubli");
  // Naming it an organization covers the questions and the miss in one step.
  const declared = model(merged).apply("Orvane", as("organization"));
  expect(declared!.actions).toEqual([{ action: "declare_organization", ...third! }]);
  expect(decisionsFor(merged, declared!)).toEqual([{ action: "separate" }, { action: "separate" }]);
});

test("keeps one decision per name and drops attachments to a rejected name", () => {
  const source = "Montreval, Montrevall et Montrevalle.";
  const family = draft(source, {
    names: [name(source, "Montreval")],
    candidates: [candidate(source, "Montrevall", { reason: "near_variant", near: "montreval" }),
      candidate(source, "Montrevalle", { reason: "capitalized_unknown" })],
  });
  expect(word(family, "Montrevall").near).toBe("Montreval");
  expect(word(family, "Montrevall").actions.attach).toEqual([{ key: "montreval", original: "Montreval" }]);
  const attached = model(family).apply("Montrevall", { kind: "attach", base: "montreval" })!;
  expect(attached.actions).toEqual([{ action: "attach", variant: "montrevall", base: "montreval" }]);
  expect(model(family, attached).apply("Montrevall", as("person"))!.actions)
    .toEqual([{ action: "is_name", key: "montrevall" }]);
  expect(model(family, attached).apply("Montreval", { kind: "keep" })!.actions)
    .toEqual([{ action: "not_a_name", key: "montreval" }]);
  expect(model(family).apply("Montrevall", { kind: "attach", base: "unknown" })).toBeNull();
});

test("a spelling admitted as a name stays hidden and only gains the resemblance", () => {
  const source = "Montreval et Montrevall.";
  const near = draft(source, {
    names: [name(source, "Montreval"), name(source, "Montrevall", { attachedTo: "montreval" })],
    candidates: [candidate(source, "Montrevall", { reason: "near_variant", near: "montreval" })],
  });
  expect(word(near, "Montrevall")).toMatchObject({ state: "hidden", near: "Montreval", attachedTo: "Montreval" });
  expect(model(near).apply("Montrevall", { kind: "detach" })!.actions)
    .toEqual([{ action: "detach", key: "montrevall" }]);
});

test("a rejected name stays reachable even when the native lists drop it", () => {
  const rejected = at([{ action: "not_a_name", key: "rose" }]);
  const gone = draft(text, { rejected: [rejectedName(text, "Rose")] });
  expect(word(gone, "Rose", rejected)).toMatchObject({ state: "visible" });
  expect(word(gone, "Rose", rejected).occurrences.map(({ start, end }) => ({ start, end }))).toEqual(spans(text, "Rose"));
  expect(model(gone, rejected).apply("Rose", { kind: "hide" })!.actions).toEqual([{ action: "is_name", key: "rose" }]);
  expect(model(gone, rejected).apply("Rose", { kind: "reopen" })).toEqual(none);
  // Listed again as a candidate, it is the user's choice, not a possible miss.
  const listed = draft(text, { candidates: [candidate(text, "Rose")], rejected: [rejectedName(text, "Rose")] });
  expect(word(listed, "Rose", rejected).state).toBe("visible");
  expect(model(listed, rejected).words).toHaveLength(1);
});

test("a name the user added is removed by dropping its addition", () => {
  const span = spans(text, "Zorvany")[0]!;
  const added = draft(text, { names: [name(text, "Zorvany", { added: true })] });
  expect(model(added, at([{ action: "add_name", ...span }])).apply("Zorvany", { kind: "keep" })).toEqual(none);
});

test("a candidate the native side cannot decide as a name is added instead, or not at all", () => {
  const span = spans(text, "Zorvany")[0]!;
  const addable = draft(text, { candidates: [candidate(text, "Zorvany", { attach: false, add: span })] });
  expect(model(addable).apply("Zorvany", as("person"))!.actions).toEqual([{ action: "add_name", ...span }]);
  const refused = draft(text, { candidates: [candidate(text, "Zorvany", { attach: false })] });
  // It can still be hidden under the category, as a passage.
  expect(model(refused).apply("Zorvany", as("person"))!.actions)
    .toEqual([{ action: "hide_as", ...span, category: "person" }]);
});

test("asks what a word is only when hiding it would give a neutral label", () => {
  const span = spans(text, "Zorvany")[0]!;
  const unknown = draft(text, { candidates: [candidate(text, "Zorvany", { reason: "capitalized_unknown" })] });
  expect(word(unknown, "Zorvany").choose).toBe(true);
  // "Other" is the plain gesture, and keeps the neutral label.
  expect(model(unknown).apply("Zorvany", { kind: "hide" })!.actions).toEqual([{ action: "hide_passage", ...span }]);
  // What the model took it for answers the question: one plain click.
  const said = draft(text, { candidates: [candidate(text, "Zorvany", { reason: "capitalized_unknown" })],
    suggested: [{ span, category: "organization" }] });
  expect(word(said, "Zorvany").choose).toBe(false);
  expect(model(said).apply("Zorvany", { kind: "hide" })!.actions)
    .toEqual([{ action: "hide_as", ...span, category: "organization" }]);
  expect(model(said).suggestedAt(span)).toBe("organization");
});

test("folds the unknown capitalized words the current screen folds", () => {
  const quiet = draft(text, { candidates: [candidate(text, "Zorvany", { reason: "capitalized_unknown" })] });
  expect(word(quiet, "Zorvany").folded).toBe(true);
  expect(word(review, "Zorvany").folded).toBe(false);
});

test("links a question to a saved identity", () => {
  const identity = { id: 7, original: "Lisières SA", pseudonym: "Brumes SA", saved: true, compatible: true };
  const linked = draft(text, {}, { identifierReviews: [question(text, "Lisières",
    { candidates: [{ ...identity, id: 3, compatible: false }, identity] })] });
  expect(word(linked, "Lisières").actions.links).toEqual([identity]);
  const next = model(linked).apply("Lisières", { kind: "link", candidate: 7 })!;
  expect(decisionsFor(linked, next)).toEqual([{ action: "link", candidate: 1 }]);
  expect(model(linked).apply("Lisières", { kind: "link", candidate: 3 })).toBeNull();
});

test("hides every open question in one step and leaves possible misses alone", () => {
  const next = model(review).hideAll()!;
  expect(next.actions).toEqual([{ action: "is_name", key: "rose" }]);
  expect(decisionsFor(review, next)).toEqual([{ action: "separate" }]);
  expect(model(review, next).words.find(entry => entry.text === "Zorvany")!.state).toBe("oubli");
  expect(model(draft(text)).hideAll()).toBeNull();
});

test("converts UTF-8 ranges past accents, emoji, ligatures, no-break spaces and CRLF", () => {
  const source = "Été 🧑‍⚖️ : Maître Lœuillet,\r\n12\u00a0rue des Œillets\r\nà Évry\u202f; Zoë Lœuillet.";
  const values = ["Lœuillet", "12\u00a0rue des Œillets", "Évry", "Zoë"];
  const tricky = draft(source, {
    names: [name(source, "Lœuillet"), name(source, "Zoë")],
    replaced: [
      { kind: "street", original: values[1]!, replacement: "x", occurrences: spans(source, values[1]!), canKeep: false },
      { kind: "place", original: "Évry", replacement: "y", occurrences: spans(source, "Évry"), canKeep: true },
    ],
  });
  const words = model(tricky).words;
  expect(words.map(entry => entry.text)).toEqual(values);
  for (const entry of words) {
    for (const { from, to } of entry.occurrences) expect(source.slice(from, to)).toBe(entry.text);
  }
  expect(words[0]!.occurrences).toHaveLength(2);
  // Actions are sent with the native byte offsets, not the string indices.
  const evry = words[2]!.occurrences[0]!;
  expect(evry.start).toBeGreaterThan(evry.from);
  expect(model(tricky).apply("Évry", { kind: "keep" })!.actions)
    .toEqual([{ action: "keep_value", start: evry.start, end: evry.end }]);
});

test("refuses a range which falls inside a character", () => {
  const broken = draft("Œil", { names: [name("Œil", "Œil", { parts: [{ start: 1, end: 4 }] })] });
  expect(() => model(broken)).toThrow(RangeError);
});

test("hiding the rest of a word keeps the identity already chosen", () => {
  const source = "Orvane puis Orvane.";
  const identity = { id: 1, original: "Orvane SA", pseudonym: "Brumes SA", saved: true, compatible: true };
  const twice = draft(source, {}, { identifierReviews: [question(source, "Orvane", { candidates: [identity] }),
    question(source, "Orvane", { candidates: [identity] }, 1)] });
  const one: Snapshot = { actions: [], answers: [{ ...spans(source, "Orvane")[0]!, category: "organization",
    decision: { action: "link", candidate: 0 }, linked: identity }] };
  const next = model(twice, one).apply("Orvane", { kind: "hide" })!;
  expect(decisionsFor(twice, next)).toEqual([{ action: "link", candidate: 0 }, { action: "separate" }]);
});

test("an answered name can be asked again, and a rejected one does not appear twice", () => {
  const answered = draft(text, { names: [name(text, "Rose")] });
  const yes = at([{ action: "is_name", key: "rose" }]);
  expect(model(answered, yes).apply("Rose", { kind: "reopen" })).toEqual(none);
  // Covered by another row, the rejected name comes without a position of its own.
  const street = draft(text, { replaced: [{ kind: "street", original: "Rose", replacement: "x",
    occurrences: spans(text, "Rose"), canKeep: false }], rejected: [{ key: "rose", original: "Rose", occurrences: [] }] });
  expect(model(street, at([{ action: "not_a_name", key: "rose" }])).words.map(entry => entry.text)).toEqual(["Rose"]);
});

test("shows a name rejected and then added again as hidden", () => {
  const text = "Zorvane arrive. Zorvane repart.";
  const entry = name(text, "Zorvane", { added: true });
  const actions: NameAction[] = [{ action: "not_a_name", key: entry.key },
    { action: "add_name", start: 0, end: 7 }];
  // Every place is covered by the added name: the rejection has no position left.
  const model = reviewModel(draft(text, { names: [entry],
    rejected: [{ key: entry.key, original: "Zorvane", occurrences: [] }] }), { actions, answers: [] });
  const [word] = model.words;
  expect(word).toMatchObject({ state: "hidden", replacement: "Faux-Zorvane" });
  expect(word!.occurrences.map(at => at.state)).toEqual(["hidden", "hidden"]);
  expect(word!.actions).toMatchObject({ keep: true, hide: false, reopen: true });
  expect(model.apply(word!.id, { kind: "keep" })!.actions).toEqual([actions[0]]);
});

test("does not let a source without position hide an open question", () => {
  const text = "Solvaret signe.";
  const model = reviewModel(draft(text, { rejected: [{ key: "solvaret", original: "Solvaret", occurrences: [] }] },
    { identifierReviews: [question(text, "Solvaret")] }),
  { actions: [{ action: "not_a_name", key: "solvaret" }], answers: [] });
  expect(model.words[0]).toMatchObject({ state: "question" });
  expect(model.words[0]!.actions.reopen).toBe(true);
});

test("answers one company once, however its name is capitalized or spaced", () => {
  const writings = ["VORNEX INDUSTRIES", "Vornex Industries", "VORNEX  INDUSTRIES", "VORNEX\nINDUSTRIES"];
  const source = writings.map(writing => `${writing} ici.`).join(" ");
  const review = draft(source, {}, { identifierReviews: writings.map(writing => question(source, writing)) });
  const entry = word(review, "VORNEX INDUSTRIES");
  expect(entry.occurrences).toHaveLength(4);
  expect(model(review).questions).toBe(1);
  const hidden = model(review).apply("VORNEX INDUSTRIES", { kind: "hide" })!;
  expect(decisionsFor(review, hidden)).toEqual(writings.map(() => ({ action: "separate" })));
});

test("one unit written three times is one question, and each answer covers all three", () => {
  const source = "Reçu du 41ème RIMa. Vu au 41ème RIMa. Il sert au 41ème RIMa.";
  const review = draft(source, {}, { identifierReviews: [0, 1, 2].map(at =>
    question(source, "41ème", { category: "organization", reason: "identifier" }, at)) });
  expect(model(review).questions).toBe(1);
  expect(word(review, "41ème").occurrences).toHaveLength(3);
  for (const [gesture, state] of [[{ kind: "hide" }, "hidden"], [{ kind: "keep" }, "visible"],
    [as("person"), "hidden"]] as const) {
    const next = model(review).apply("41ème", gesture)!;
    expect(word(review, "41ème", next).occurrences.map(at => at.state)).toEqual([state, state, state]);
    const decisions = decisionsFor(review, next);
    expect(new Set(decisions.map(decision => JSON.stringify(decision))).size).toBe(1);
  }
});

const twice = "Ville\n\nBrignoud\n\nSuite";
const both = draft(twice, { candidates: [candidate(twice, "Brignoud", { reason: "capitalized_unknown" })] },
  { identifierReviews: [question(twice, "Brignoud", { category: "location", reason: "identifier" })] });

test.each<[Gesture, Word["state"]]>([
  [{ kind: "hide" }, "hidden"], [{ kind: "keep" }, "visible"], [as("person"), "hidden"], [as("organization"), "hidden"],
])("a possible miss under a question follows the answer: %o", (gesture, state) => {
  const next = model(both).apply("Brignoud", gesture)!;
  const after = word(both, "Brignoud", next);
  expect(after.state).toBe(state);
  expect(after.occurrences.map(at => at.state)).toEqual([state]);
});

test("a question already about a place declares nothing more when hidden as a place", () => {
  expect(word(both, "Brignoud").kind).toBe("place");
  expect(model(both).apply("Brignoud", { kind: "hide" })!.actions).toEqual([]);
});

test("a possible miss written elsewhere too stays flagged there", () => {
  const two = "Brignoud arrive.\nBrignoud";
  const review = draft(two, { candidates: [candidate(two, "Brignoud")] },
    { identifierReviews: [question(two, "Brignoud", { category: "location", reason: "identifier" })] });
  const next = model(review).apply("Brignoud", { kind: "hide" })!;
  expect(word(review, "Brignoud", next).occurrences.map(at => at.state)).toEqual(["hidden", "oubli"]);
});

test("hiding all hides what a rule had kept at the place of a question", () => {
  const review = draft(twice, { kept: [{ original: "Brignoud", reason: "geography",
    occurrences: spans(twice, "Brignoud"), canReplace: true }] },
  { identifierReviews: [question(twice, "Brignoud", { category: "location", reason: "identifier" })] });
  for (const next of [model(review).hideAll()!, model(review).apply("Brignoud", { kind: "hide" })!]) {
    expect(next.actions).toEqual([]);
    expect(word(review, "Brignoud", next).state).toBe("hidden");
  }
});

test.each([
  ["declare_place", "place"], ["declare_organization", "organization"],
] as const)("%s can be taken back from the value it made", (action, kind) => {
  const review = draft(twice, { replaced: [{ kind, original: "Brignoud", replacement: "Valbrume",
    occurrences: spans(twice, "Brignoud"), canKeep: true }] });
  const declared = at([{ action, ...spans(twice, "Brignoud")[0]! }]);
  expect(word(review, "Brignoud", declared).actions.reopen).toBe(true);
  expect(model(review, declared).apply("Brignoud", { kind: "reopen" })).toEqual(none);
});

test("a name typed for a voice is hidden in one click, as a person", () => {
  const source = "Intervenant Maman : bonjour.";
  const asked = { ...spans(source, "Maman")[0]!, index: 0, category: "sensitive_data" as const,
    canKeepInClear: true, reason: "identifier" as const };
  const plain = draft(source, {}, { identifierReviews: [{ ...question(source, "Maman"), ...asked }] });
  const voice = draft(source, { voices: spans(source, "Maman").map(span => ({ ...span, stays: [] })) },
    { identifierReviews: [{ ...question(source, "Maman"), ...asked }] });
  // Any other sensitive data still asks for its category first.
  expect(word(plain, "Maman").choose).toBe(true);
  expect(word(voice, "Maman")).toMatchObject({ choose: false, kind: "person", category: "personne" });
  for (const next of [model(voice).apply("Maman", { kind: "hide" }), model(voice).hideAll()]) {
    expect(next!.actions).toEqual([]);
    expect(next!.answers).toHaveLength(1);
    expect(next!.answers[0]).toMatchObject({ decision: { action: "substitute" } });
  }
});
