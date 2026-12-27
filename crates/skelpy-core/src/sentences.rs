//! What Skelpy says of its own to a person at a window, where the program wrote nothing: why a call failed, that a page
//! cannot be opened, and that a value typed is none of its kind. The words a call fails with are for a program and its
//! log, `busy`; these are what is read. None says who the person is to it, so they are right in every program.

/// The words that a call fails with. One that its effect refuses is refused with a text of its own.
pub const FAILURES: [&str; 5] = ["forbidden", "busy", "quota", "unavailable", "too_few"];

/// The page a window asked to go to is not one it can open.
pub const NO_PAGE: &str = "page";
/// What is typed is no value of the kind its input holds.
pub const INVALID: &str = "invalid";

/// The languages the sentences are in, by their tags. A program in another reads the first.
pub const LANGUAGES: [&str; 7] = ["en", "it", "fr", "de", "es", "pt", "nl"];

/// Each word, and its sentence in each of [`LANGUAGES`].
const SENTENCES: [(&str, [&str; LANGUAGES.len()]); 7] = [
    (
        "unavailable",
        [
            "This cannot be done right now.",
            "Al momento non è possibile farlo.",
            "Ce n’est pas possible pour le moment.",
            "Das ist im Moment nicht möglich.",
            "En este momento no es posible.",
            "De momento não é possível.",
            "Dit is nu niet mogelijk.",
        ],
    ),
    (
        "forbidden",
        [
            "This action is not allowed.",
            "Questa azione non è permessa.",
            "Cette action n’est pas autorisée.",
            "Diese Aktion ist nicht erlaubt.",
            "Esta acción no está permitida.",
            "Esta ação não é permitida.",
            "Deze actie is niet toegestaan.",
        ],
    ),
    (
        "busy",
        [
            "Busy right now. Try again in a moment.",
            "In questo momento è occupato. Riprovare tra poco.",
            "Occupé pour le moment. Réessayer dans un instant.",
            "Im Moment belegt. Bitte gleich noch einmal versuchen.",
            "Ocupado en este momento. Volver a intentarlo en un instante.",
            "Ocupado neste momento. Tentar de novo daqui a pouco.",
            "Nu even bezet. Probeer het zo opnieuw.",
        ],
    ),
    (
        "quota",
        [
            "Too many requests. Try again later.",
            "Troppe richieste. Riprovare più tardi.",
            "Trop de demandes. Réessayer plus tard.",
            "Zu viele Anfragen. Bitte später noch einmal versuchen.",
            "Demasiadas solicitudes. Volver a intentarlo más tarde.",
            "Demasiados pedidos. Tentar de novo mais tarde.",
            "Te veel verzoeken. Probeer het later opnieuw.",
        ],
    ),
    (
        "too_few",
        [
            "Too few people to show this without revealing whose it is.",
            "Troppe poche persone per mostrarlo senza rivelare di chi si tratta.",
            "Trop peu de personnes pour l’afficher sans révéler de qui il s’agit.",
            "Zu wenige Personen, um dies zu zeigen, ohne zu verraten, um wen es geht.",
            "Muy pocas personas para mostrarlo sin revelar de quién se trata.",
            "Pessoas a menos para o mostrar sem revelar de quem se trata.",
            "Te weinig mensen om dit te tonen zonder te onthullen om wie het gaat.",
        ],
    ),
    (
        NO_PAGE,
        [
            "This page cannot be opened.",
            "Questa pagina non può essere aperta.",
            "Cette page ne peut pas être ouverte.",
            "Diese Seite kann nicht geöffnet werden.",
            "Esta página no se puede abrir.",
            "Esta página não pode ser aberta.",
            "Deze pagina kan niet worden geopend.",
        ],
    ),
    (
        INVALID,
        [
            "This value is not valid.",
            "Questo valore non è valido.",
            "Cette valeur n’est pas valide.",
            "Dieser Wert ist nicht gültig.",
            "Este valor no es válido.",
            "Este valor não é válido.",
            "Deze waarde is niet geldig.",
        ],
    ),
];

/// The sentence of a word in a language, by its tag or its first part, `it` for `it-CH`, or in the first language when
/// it is none of [`LANGUAGES`]. A word that has none, as one of a newer server, is said as a call that cannot be done.
#[must_use]
pub fn sentence(word: &str, language: &str) -> &'static str {
    let first = language.split('-').next().unwrap_or_default();
    let at = LANGUAGES.iter().position(|one| one.eq_ignore_ascii_case(first)).unwrap_or(0);
    let said = SENTENCES.iter().find(|(held, _)| *held == word).unwrap_or(&SENTENCES[0]);
    said.1[at]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_said_in_the_language_of_the_page() {
        assert_eq!(sentence("busy", "en"), "Busy right now. Try again in a moment.");
        assert_eq!(sentence("forbidden", "it-CH"), "Questa azione non è permessa.");
        assert_eq!(sentence("forbidden", "FR"), "Cette action n’est pas autorisée.");
        // A language that has none, a program that says none, and a word this client does not know.
        assert_eq!(sentence("quota", "pl"), sentence("quota", ""));
        assert_eq!(sentence("a word of tomorrow", "nl"), "Dit is nu niet mogelijk.");
    }

    #[test]
    fn each_sentence_is_whole_and_no_two_of_a_language_are_the_same() {
        for (at, language) in LANGUAGES.iter().enumerate() {
            let mut said: Vec<&str> = SENTENCES.iter().map(|(_, each)| each[at]).collect();
            assert!(said.iter().all(|one| one.ends_with('.')), "{language}");
            said.sort_unstable();
            said.dedup();
            assert_eq!(said.len(), SENTENCES.len(), "{language}");
        }
    }
}
