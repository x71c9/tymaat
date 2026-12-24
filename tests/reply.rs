use tymaat::agent::Status;
use tymaat::agent::claude::parse_reply;
use tymaat::reply::parse;

#[test]
fn prefixed_lines_with_spaces_lists_and_backticks() {
  let text = "Done.\n\
    - CHANGE [a.b]: does x\n\
    * `FILES [a.b]: src/x.ts, ./src/y.ts`\n\
      FILES [c]: src/y.ts\n\
    TO-SPECIFY: the limit of y\n\
    TO-SPECIFY: the limit of y\n\
    TEST-COMMAND: `npm test`\n\
    CHANGE [nope]: ignored\n";
  let mut warnings = Vec::new();
  let reply = parse(text, &["a.b", "c"], &mut warnings);
  assert_eq!(reply.changes, [("a.b".to_string(), "does x".to_string())]);
  assert_eq!(reply.files.len(), 2);
  assert_eq!(reply.files[0].1, ["src/x.ts", "src/y.ts"]);
  assert_eq!(reply.owners("src/y.ts"), ["a.b", "c"]);
  assert_eq!(reply.owners("src/x.ts"), ["a.b"]);
  assert_eq!(reply.to_specify, ["the limit of y"]);
  assert_eq!(reply.test_command.as_deref(), Some("npm test"));
  assert_eq!(warnings.len(), 1);
  assert!(warnings[0].what.contains("[nope]"));
}

#[test]
fn contradictions() {
  let text = "CONTRADICTION: spec/a.ty:3 | spec/a.ty:9 | 5 and 10 redirects\n\
    CONTRADICTION: broken line";
  let reply = parse(text, &[], &mut Vec::new());
  assert_eq!(reply.contradictions.len(), 1);
  assert_eq!(reply.contradictions[0].first, "spec/a.ty:3");
  assert_eq!(reply.contradictions[0].second, "spec/a.ty:9");
  assert_eq!(reply.contradictions[0].what, "5 and 10 redirects");
}

#[test]
fn section_names_keep_their_case() {
  let reply = parse("CHANGE [Process]: x", &["process"], &mut Vec::new());
  assert!(reply.changes.is_empty());
}

#[test]
fn claude_json_reply() {
  let json = r#"{"type":"result","subtype":"success","is_error":false,
    "num_turns":34,"result":"CHANGE [a]: x",
    "usage":{"input_tokens":60,"cache_read_input_tokens":1000,
    "cache_creation_input_tokens":40,"output_tokens":500},
    "permission_denials":[{"tool_name":"Bash","tool_use_id":"t",
    "tool_input":{"command":"cat > f <<EOF\nlong\nEOF","description":"d"}}]}"#;
  let run = parse_reply(json, 12);
  assert_eq!(run.status, Status::Finished);
  assert_eq!(run.reply, "CHANGE [a]: x");
  assert_eq!(run.turns, Some(34));
  assert_eq!(run.tokens_in, 1100);
  assert_eq!(run.tokens_out, 500);
  assert_eq!(run.denials, ["Bash: cat > f <<EOF"]);
}

#[test]
fn claude_error_and_garbage() {
  let run = parse_reply(
    r#"{"is_error":true,"subtype":"error_max_turns","result":""}"#,
    1,
  );
  assert!(
    matches!(run.status, Status::Failed(ref w) if w.contains("error_max_turns"))
  );
  let run = parse_reply("not json", 1);
  assert!(matches!(run.status, Status::Failed(_)));
}

#[test]
fn run_lines_only_for_sections_under_run() {
  let text = "RUN [run.deploy]: `npm run deploy`\n\
    RUN [greet]: node greet.js\n\
    RUN [run.deploy]: ./deploy.sh\n";
  let mut warnings = Vec::new();
  let reply = parse(text, &["run.deploy", "greet"], &mut warnings);
  assert_eq!(
    reply.run,
    [("run.deploy".to_string(), "./deploy.sh".to_string())]
  );
  assert_eq!(warnings.len(), 1);
  assert!(warnings[0].what.contains("not a section under [run]"));
}

#[test]
fn the_usage_of_a_message_of_the_stream() {
  use tymaat::agent::claude::usage_in;
  let event = r#"{"type":"assistant","message":{"id":"m1","content":[],"usage":{"input_tokens":3,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200,"output_tokens":40}}}"#;
  let (id, usage) = usage_in(event).unwrap();
  assert_eq!(id, "m1");
  assert_eq!(usage.tokens_in, 1203);
  assert_eq!(usage.tokens_out, 40);
  assert!(usage_in(r#"{"type":"user","message":{}}"#).is_none());
}

#[test]
fn why_and_not_covered_of_propose() {
  let text = "Done.\n\
    WHY [process]: URL senza schema non descritti\n\
    WHY [schema.new]: sezione nuova\n\
    WHY [process]: second reason wins\n\
    NOT-COVERED: the timeout of the requests\n";
  let mut warnings = Vec::new();
  // a WHY line may name a section the specification does not have yet
  let reply = parse(text, &["process"], &mut warnings);
  assert!(warnings.is_empty());
  assert_eq!(
    reply.why,
    [
      ("schema.new".to_string(), "sezione nuova".to_string()),
      ("process".to_string(), "second reason wins".to_string()),
    ]
  );
  assert_eq!(
    reply.not_covered.as_deref(),
    Some("the timeout of the requests")
  );
  let none = parse("NOT-COVERED: none\n", &[], &mut warnings);
  assert_eq!(none.not_covered, None);
}
