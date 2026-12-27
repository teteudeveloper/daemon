/// Joins the pieces of an answer into sentences, so that each one can be spoken
/// as soon as it is complete.
#[derive(Debug, Default)]
pub struct Sentences {
    buffer: String,
}

impl Sentences {
    pub fn push(&mut self, piece: &str) -> Vec<String> {
        self.buffer.push_str(piece);
        self.drop_reasoning();
        if self.is_reasoning() {
            return Vec::new();
        }
        let mut complete = Vec::new();
        while let Some(end) = boundary(&self.buffer) {
            let sentence: String = self.buffer.drain(..end).collect();
            complete.extend(clean(&sentence));
        }
        complete
    }

    /// What is left when the answer ends.
    pub fn finish(&mut self) -> Option<String> {
        if self.is_reasoning() {
            self.buffer.clear();
        }
        clean(&std::mem::take(&mut self.buffer))
    }

    /// The server separates the reasoning of the models it knows. This covers
    /// the others, since it must never be spoken.
    fn is_reasoning(&self) -> bool {
        self.buffer.trim_start().starts_with("<think>")
    }

    fn drop_reasoning(&mut self) {
        const END: &str = "</think>";
        if self.is_reasoning()
            && let Some(end) = self.buffer.find(END)
        {
            self.buffer.drain(..end + END.len());
        }
    }
}

fn clean(sentence: &str) -> Option<String> {
    let sentence = sentence.trim();
    (!sentence.is_empty()).then(|| sentence.to_owned())
}

/// Where the first sentence ends. A mark only counts when followed by a space,
/// which leaves "3.5" and "contrato.pdf" whole.
fn boundary(text: &str) -> Option<usize> {
    let mut previous = ' ';
    let mut word = String::new();
    for (index, letter) in text.char_indices() {
        if letter == '\n' && !text[..index].trim().is_empty() {
            return Some(index);
        }
        if letter.is_whitespace() {
            let ends =
                matches!(previous, '!' | '?' | '…') || (previous == '.' && !is_abbreviation(&word));
            if ends {
                return Some(index);
            }
            word.clear();
        } else {
            word.push(letter);
        }
        previous = letter;
    }
    None
}

/// "Sr. Carlos" and "1. Abra" go on.
fn is_abbreviation(word: &str) -> bool {
    let word = word.trim_end_matches('.').to_lowercase();
    ["sr", "sra", "dr", "dra", "prof"].contains(&word.as_str())
        || word.chars().all(char::is_numeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<String> {
        let mut sentences = Sentences::default();
        let mut complete = Vec::new();
        for letter in text.chars() {
            complete.extend(sentences.push(&letter.to_string()));
        }
        complete.extend(sentences.finish());
        complete
    }

    #[test]
    fn sentences_come_out_as_they_end() {
        let mut sentences = Sentences::default();
        assert!(sentences.push("São 14:30").is_empty());
        assert!(sentences.push(".").is_empty());
        assert_eq!(sentences.push(" A bat"), ["São 14:30."]);
        assert_eq!(sentences.finish().as_deref(), Some("A bat"));
        assert_eq!(sentences.finish(), None);
    }

    #[test]
    fn marks_inside_words_do_not_split() {
        assert_eq!(
            split("O Sr. Carlos abriu contrato.pdf de 3.5 MB. Certo? Sim!"),
            [
                "O Sr. Carlos abriu contrato.pdf de 3.5 MB.",
                "Certo?",
                "Sim!"
            ]
        );
    }

    #[test]
    fn reasoning_is_never_spoken() {
        assert_eq!(split("<think>Hmm. Vamos ver.</think>\n\nOi."), ["Oi."]);
        assert!(split("<think>Hmm. Isso não termina.").is_empty());
    }
}
