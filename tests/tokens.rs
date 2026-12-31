use tymaat::tokens::{Kind, tokens};

/// `(line, text of the piece, kind)` for every piece of `text`.
fn pieces(text: &str) -> Vec<(usize, String, Kind)> {
  let lines: Vec<&str> = text.lines().collect();
  tokens(text)
    .into_iter()
    .map(|t| (t.line, lines[t.line][t.start..t.end].to_string(), t.kind))
    .collect()
}

#[test]
fn titles_references_and_parts() {
  let text = "[process]\nUses [[errors.missing-url]] and [[a]].\n--- json\nsuccess: boolean\n---\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[process]".into(), Kind::Title),
      (1, "[[errors.missing-url]]".into(), Kind::Reference),
      (1, "[[a]]".into(), Kind::Reference),
      (2, "--- json".into(), Kind::Part),
      (3, "success:".into(), Kind::Label),
      (4, "---".into(), Kind::Part),
    ]
  );
}

#[test]
fn examples_are_colored_until_the_next_part_or_title() {
  // the situation up to `->` is example text, the result is plain text
  let text = "[cart]\n--- examples\ncarrello vuoto -> 400 CART_EMPTY\nsee [[rules]] -> ok\n\n[rules]\ntext\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[cart]".into(), Kind::Title),
      (1, "--- examples".into(), Kind::ExamplesPart),
      (2, "carrello vuoto ->".into(), Kind::Example),
      (2, "400".into(), Kind::Number),
      (2, "CART_EMPTY".into(), Kind::Constant),
      (3, "see".into(), Kind::Example),
      (3, "[[rules]]".into(), Kind::Reference),
      (3, "->".into(), Kind::Example),
      (5, "[rules]".into(), Kind::Title),
    ]
  );
}

#[test]
fn lists_and_labels() {
  let text = "[a]\n* first\n- second\n12. third\n  3) Errori: none\nErrori:\nSe ritorna un errore:\n1.\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[a]".into(), Kind::Title),
      (1, "*".into(), Kind::Bullet),
      (2, "-".into(), Kind::Bullet),
      (3, "12.".into(), Kind::Ordinal),
      (4, "3)".into(), Kind::Ordinal),
      (4, "Errori:".into(), Kind::Label),
      (5, "Errori:".into(), Kind::Label),
      (7, "1.".into(), Kind::Ordinal),
    ]
  );
}

#[test]
fn numbers_and_constants_by_whole_words() {
  let text = "[a]\nerror-code: 400, 10000.01 or 1,5; at 10:30 -5\nnot v2 0001-name file.1 1.css error-500 Ada_lovelace URL A I\nAMOUNT_TOO_HIGH, E_2 GET HTTP2 Url\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[a]".into(), Kind::Title),
      (1, "error-code:".into(), Kind::Label),
      (1, "400".into(), Kind::Number),
      (1, "10000.01".into(), Kind::Number),
      (1, "1,5".into(), Kind::Number),
      (1, "10".into(), Kind::Number),
      (1, "30".into(), Kind::Number),
      (1, "5".into(), Kind::Number),
      (2, "URL".into(), Kind::Constant),
      (3, "AMOUNT_TOO_HIGH".into(), Kind::Constant),
      (3, "E_2".into(), Kind::Constant),
      (3, "GET".into(), Kind::Constant),
      (3, "HTTP2".into(), Kind::Constant),
    ]
  );
}

#[test]
fn text_that_only_looks_like_a_label_stays_text() {
  let text = "[a]\nhttps://example.com\nalle dieci: parte\nSe ritorna un errore: 400\n[[a]]: see\n\"quoted\": no\n";
  let kinds: Vec<Kind> = pieces(text).into_iter().map(|p| p.2).collect();
  assert_eq!(kinds, [Kind::Title, Kind::Number, Kind::Reference]);
}

#[test]
fn data_in_brackets_and_carriage_returns() {
  let text = "[a]\r\n[\"x\", 1]\r\n[[not a path]]\r\nè: sì\r\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[a]".into(), Kind::Title),
      (1, "1".into(), Kind::Number),
      (3, "è:".into(), Kind::Label),
    ]
  );
}

#[test]
fn only_the_situation_of_an_example_is_example_text() {
  let text = "[a]\n--- examples\nhttp://example.com/image.jpg ->\n  200 {category: media}\nno arrow here\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[a]".into(), Kind::Title),
      (1, "--- examples".into(), Kind::ExamplesPart),
      (2, "http://example.com/image.jpg ->".into(), Kind::Example),
      (3, "200".into(), Kind::Number),
    ]
  );
}

#[test]
fn a_sentence_ending_with_a_colon_stays_text() {
  let text = "[process]\nLa risposta sarà un JSON:\nErrori:\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[process]".into(), Kind::Title),
      (1, "JSON".into(), Kind::Constant),
      (2, "Errori:".into(), Kind::Label),
    ]
  );
}

#[test]
fn code_between_backticks() {
  // numbers and constants inside the code are code; references stay
  // references; a backtick without its pair stays text
  let text = "[main]\nGET con `?url=<encoded-url>` e `400 URL`\nvedi `[[main]] x` e ` solo\n";
  assert_eq!(
    pieces(text),
    [
      (0, "[main]".into(), Kind::Title),
      (1, "GET".into(), Kind::Constant),
      (1, "`?url=<encoded-url>`".into(), Kind::Code),
      (1, "`400 URL`".into(), Kind::Code),
      (2, "`".into(), Kind::Code),
      (2, "[[main]]".into(), Kind::Reference),
      (2, " x`".into(), Kind::Code),
    ]
  );
}

#[test]
fn comments_are_one_piece() {
  let text = "; note with [[a]] and 400\n[a]\n;x\nfirst; second\n";
  assert_eq!(
    pieces(text),
    [
      (0, "; note with [[a]] and 400".into(), Kind::Comment),
      (1, "[a]".into(), Kind::Title),
      (2, ";x".into(), Kind::Comment),
    ]
  );
}
