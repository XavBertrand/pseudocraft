//! Which words of a message are worth a question. Most messages begin with a
//! request ("Parle-moi", "Peux-tu"), which the names rules, made for documents,
//! take for a name; a surname which is also a common word ("Boulanger") is
//! only known by what surrounds it. Nothing here changes the names rules: it
//! only says what a message asks its author.
use super::words::{Word, fold};

/// A pronoun joined to a verb: "Dis-moi", "Peux-tu", "Est-ce".
const PRONOUNS: &str = "moi toi lui nous vous leur le la les en y t tu il elle on ils elles ce je";

/// What a request commonly begins with.
const OPENERS: &str = "agis agissez aide aidez ajoute ajoutez ameliore ameliorez analyse analysez \
    attention aussi bonjour bonsoir calcule calculez cite citez classe classez combien commente \
    commentez comment compare comparez complete completez confirme confirmez conseille conseillez \
    contexte continue continuez controle controlez cordialement corrige corrigez cree creez \
    detaille detaillez developpe developpez dis dites donc donne donnez ecris ecrivez egalement \
    enfin ensuite envoie envoyez evalue evaluez examine examinez explique expliquez extrais \
    extrayez fais faites genere generez identifie identifiez illustre illustrez imagine imaginez \
    indique indiquez justifie justifiez liste listez lorsque merci mets mettez modifie modifiez \
    montre montrez note notez objet organise organisez parle parlez pourquoi precise precisez \
    prepare preparez presente presentez propose proposez puis quand question raccourcis \
    raccourcissez rappelle rappelez recherche recherchez redige redigez reformule reformulez \
    relis relisez releve relevez remplace remplacez repondez reponds reprends reprenez resume \
    resumez salut simplifie simplifiez sinon sois soyez structure structurez suggere suggerez \
    supprime supprimez synthetise synthetisez tiens tenez traduis traduisez trouve trouvez \
    verifie verifiez voici voila";

/// AI tools and the acronyms of a law office.
const TOOLS: &str = "chatgpt gpt gemini copilot llama openai anthropic markdown word excel \
    powerpoint pdf outlook teams onedrive sharepoint google rpva rpvj smic smig cdi cdd cse rtt \
    urssaf carsat cpam rgpd cnil jaf jex tj ca ce cph cjue cedh jo pv ar rar sas sasu sarl eurl sa \
    sci sncf edf caf drh rh rib iban siret siren tva ht ttc nb ps cc ccn dsn crpm dreets dreal ars \
    inrs aft unedic";

/// Capitals in the middle of a sentence which name nobody.
const INSTITUTIONS: &str = "conseil code cour tribunal chambre assemblee etat republique president \
    juge greffe parquet procureur travail securite sociale caisse inspection medecine ordre \
    barreau batonnier commission comite convention collective loi decret arrete article \
    constitution europe union pole france prud hommes prud'hommes cassation appel instance \
    judiciaire commerce civil penal annexe piece janvier fevrier mars avril mai juin juillet aout \
    septembre octobre novembre decembre lundi mardi mercredi jeudi vendredi samedi dimanche noel \
    madame monsieur maitre docteur professeur societe association entreprise";

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// Whether `typed` opens a sentence, a line or a list item.
pub(super) fn opens(text: &str, start: usize) -> bool {
    let before = text[..start].trim_end_matches([' ', '\u{a0}', '\u{202f}', '\t', '«', '"', '(']);
    let before = before.trim_end_matches([' ', '\u{a0}', '\u{202f}', '\t']);
    before.is_empty()
        || before.ends_with(['.', '!', '?', '…', ':', ';', '\n', '\r', '•'])
        // A list mark: a dash at the start of its line.
        || before
            .strip_suffix(['-', '–', '*'])
            .is_some_and(|rest| rest.trim_end_matches([' ', '\t']).is_empty() || rest.ends_with('\n'))
}

/// "L1234-9", "R. 1452-2": a law article.
fn article(token: &str) -> bool {
    let mut chars = token.chars();
    let letter = chars.next().is_some_and(|c| "LRDA".contains(c));
    let rest = chars.as_str().trim_start_matches('.');
    letter
        && rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || "-.".contains(c))
}

fn verb_and_pronoun(token: &str) -> bool {
    let mut parts = token.split('-');
    let verb = parts.next().is_some_and(|p| !p.is_empty());
    let pronouns: Vec<_> = parts.map(fold).collect();
    verb && !pronouns.is_empty() && pronouns.iter().all(|p| listed(PRONOUNS, p))
}

/// The word just before, when only spaces separate them.
pub(super) fn before<'a>(text: &'a str, all: &[Word], at: usize) -> Option<&'a str> {
    let previous = all[at.checked_sub(1)?];
    text[previous.end..all[at].start]
        .chars()
        .all(|c| " .\u{a0}\u{202f}".contains(c))
        .then(|| &text[previous.start..previous.end])
}

/// "Il me faut", "M'expliquer": the pronoun, not the title of a lawyer.
pub(super) fn pronoun_not_title(text: &str, all: &[Word], at: usize) -> bool {
    let title = &text[all[at - 1].start..all[at - 1].end];
    let gap = &text[all[at - 1].end..all[at].start];
    if gap.starts_with(['\'', '’']) {
        return true;
    }
    if title != "me" {
        return false;
    }
    let next = fold(&text[all[at].start..all[at].end]);
    let subject = before(text, all, at - 1)
        .map(fold)
        .is_some_and(|w| listed("il elle on je tu ne qui ca cela nous vous ils elles", &w));
    subject
        || ["er", "ir", "re", "ez"]
            .iter()
            .any(|end| next.ends_with(end))
}

/// The words the message rules of this module never ask about, in small
/// letters. A word written elsewhere as a name stays a question.
pub(super) fn never_asked(text: &str) -> Vec<String> {
    let mut found: std::collections::BTreeMap<String, bool> = Default::default();
    let mut from = 0;
    let mut previous = String::new();
    for piece in text.split_inclusive(|c: char| c.is_whitespace() || "'’,()«»\"/".contains(c)) {
        let start = from;
        from += piece.len();
        let token = piece.trim_matches(|c: char| !(c.is_alphanumeric() || c == '-'));
        if token.is_empty() {
            continue;
        }
        let at = start + piece.find(token).unwrap_or(0);
        let key = fold(token);
        let named = listed(
            "m mme mlle me maitre monsieur madame contre affaire",
            &previous,
        );
        let exempt = verb_and_pronoun(token)
            || article(token)
            || !named && (listed(TOOLS, &key) || listed(OPENERS, &key) && opens(text, at));
        previous = key;
        let entry = found.entry(token.to_lowercase()).or_insert(true);
        *entry &= exempt;
    }
    found
        .into_iter()
        .filter_map(|(word, exempt)| exempt.then_some(word))
        .collect()
}

/// "ChatGPT, Claude ou Gemini": the assistant, not a first name.
fn an_assistant(text: &str, all: &[Word], at: usize) -> bool {
    let read = |at: usize| all.get(at).map(|w| fold(&text[w.start..w.end]));
    let tool = |w: Option<String>| {
        w.is_some_and(|w| listed("chatgpt gpt gemini copilot", &w) || w == "ou")
    };
    matches!(read(at).as_deref(), Some("claude" | "mistral"))
        && (tool(at.checked_sub(1).and_then(read)) || tool(read(at + 1)))
        && all
            .iter()
            .any(|w| listed("chatgpt gemini copilot", &fold(&text[w.start..w.end])))
}

/// Whether a capitalized word which the lists call ordinary, or one written all
/// in capitals, stands where a name stands.
pub(super) fn stands_as_a_name(text: &str, all: &[Word], at: usize) -> bool {
    let (start, end) = (all[at].start, all[at].end);
    let typed = &text[start..end];
    let key = fold(typed);
    if typed.chars().count() < 3
        || !typed.starts_with(char::is_uppercase)
        || typed.chars().any(|c| c.is_ascii_digit())
        || [INSTITUTIONS, TOOLS].iter().any(|list| listed(list, &key))
        || listed(OPENERS, &key) && opens(text, start)
        || an_assistant(text, all, at)
        // Joined to another word: "Est-ce", "Peux-tu".
        || text[..start].ends_with('-')
        || text[end..].starts_with('-')
    {
        return false;
    }
    let previous = before(text, all, at).map(fold);
    let next = all.get(at + 1).map(|w| fold(&text[w.start..w.end]));
    let cue = |word: &Option<String>| {
        word.as_deref()
            .is_some_and(|w| listed("contre affaire c", w))
    };
    let rest = text[end..].trim_start();
    let apposed = rest.strip_prefix(',').is_some_and(|rest| {
        let word = rest.split_whitespace().next().unwrap_or("");
        listed("mon ma son sa notre votre le la un une", &fold(word))
    });
    let acts = next.as_deref().is_some_and(|w| {
        listed(
            "a est n s reclame conteste confirme refuse nie demande temoigne atteste souhaite veut \
             affirme dit indique soutient explique pretend reconnait ecrit signe repond declare \
             precise ajoute exige saisit vient va doit peut pense avait etait",
            w,
        )
    });
    !opens(text, start)
        || cue(&previous)
        || cue(&next)
        || apposed
        || acts
        // "DURAND réclame": capitals at the start which are no acronym.
        || !typed.chars().any(char::is_lowercase) && typed.chars().count() >= 4
}
