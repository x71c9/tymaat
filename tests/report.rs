use tymaat::report::{amount, duration, ticker_text};

fn plain(text: &str) -> String {
  text
    .split('\x1b')
    .map(|p| p.split_once('m').map_or(p, |(_, rest)| rest))
    .collect()
}

#[test]
fn the_ticker_starts_at_the_left_margin_with_the_time() {
  let text = plain(&ticker_text("working", 42, None));
  assert_eq!(text, "working [00 min 42 s]");
  let text = plain(&ticker_text("running", 125, None));
  assert_eq!(text, "running [02 min 05 s]");
}

#[test]
fn the_ticker_shows_the_tokens_when_known() {
  let text = plain(&ticker_text("working", 125, Some((235_812, 5_594))));
  assert_eq!(text, "working [02 min 05 s] tokens [236k in, 5.6k out]");
}

#[test]
fn the_label_of_the_ticker_is_blue_and_the_rest_dimmed() {
  let blue = format!("{}", tymaat::report::LABEL.render());
  let dim = format!("{}", tymaat::report::NOTE.render());
  let text = ticker_text("checking", 3, None);
  assert!(text.starts_with(&format!("{blue}checking")), "{text:?}");
  assert!(text.contains(&format!("{dim} [00 min 03 s]")), "{text:?}");
}

#[test]
fn durations_and_amounts() {
  assert_eq!(duration(0), "0 s");
  assert_eq!(duration(59), "59 s");
  assert_eq!(duration(60), "1 min 00 s");
  assert_eq!(duration(3_725), "62 min 05 s");
  assert_eq!(amount(950), "950");
  assert_eq!(amount(5_594), "5.6k");
  assert_eq!(amount(42_400), "42k");
  assert_eq!(amount(1_250_000), "1.2M");
}

#[test]
fn how_long_ago_in_words() {
  use tymaat::choose::ago;
  let now = 1_000_000_000;
  assert_eq!(ago(now - 30, now), "just now");
  assert_eq!(ago(now - 60, now), "1 minute ago");
  assert_eq!(ago(now - 5 * 60, now), "5 minutes ago");
  assert_eq!(ago(now - 3600, now), "1 hour ago");
  assert_eq!(ago(now - 18 * 3600, now), "18 hours ago");
  assert_eq!(ago(now - 86_400, now), "1 day ago");
  assert_eq!(ago(now - 13 * 86_400, now), "13 days ago");
  assert_eq!(ago(now - 21 * 86_400, now), "3 weeks ago");
  assert_eq!(ago(now - 90 * 86_400, now), "3 months ago");
  assert_eq!(ago(now - 800 * 86_400, now), "2 years ago");
  // a clock behind the commit
  assert_eq!(ago(now + 100, now), "just now");
}
