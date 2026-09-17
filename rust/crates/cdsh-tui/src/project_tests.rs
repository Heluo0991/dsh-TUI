use super::*;
use serde_json::json;

fn ev(kind: &str, seq: u64, data: serde_json::Value) -> SessionEvent {
    SessionEvent {
        kind: kind.to_string(),
        seq,
        time: 1_700_000_000_000 + seq,
        data,
        ignorable: false,
    }
}

fn user(seq: u64, text: &str) -> SessionEvent {
    ev(
        "user/message",
        seq,
        json!({"id": format!("m{seq}"), "role": "user",
               "content": [{"type": "text", "text": text}],
               "source": {"kind": "user"}}),
    )
}

fn assistant(seq: u64, turn: u64, text: &str) -> SessionEvent {
    ev(
        "assistant/message",
        seq,
        json!({"turn": turn, "step": 0,
               "message": {"id": format!("a{seq}"), "role": "assistant",
                           "content": [{"type": "text", "text": text}],
                           "source": {"kind": "model", "provider": "p", "model": "m"}},
               "stream": []}),
    )
}

#[test]
fn folds_user_assistant_and_turns() {
    let mut p = Projection::new();
    p.apply(&ev("turn/start", 0, json!({"turn": 1})), None, false);
    p.apply(&user(1, "hello"), None, false);
    assert!(p.working);
    p.apply(&assistant(2, 1, "hi there"), None, false);
    p.apply(
        &ev(
            "turn/end",
            3,
            json!({"turn": 1, "reason": {"kind": "completed"}}),
        ),
        None,
        false,
    );
    assert!(!p.working);
    assert_eq!(p.items.len(), 2);
    assert!(matches!(p.items[0], Item::User { .. }));
    assert!(
        matches!(&p.items[1], Item::Assistant { text, streaming: false } if text == "hi there")
    );
}

#[test]
fn aborted_turn_renders_interrupt() {
    let mut p = Projection::new();
    p.apply(&ev("turn/start", 0, json!({"turn": 1})), None, false);
    p.apply(
        &ev(
            "turn/end",
            1,
            json!({"turn": 1, "reason": {"kind": "aborted", "reason": {"kind": "user"}}}),
        ),
        None,
        false,
    );
    assert!(matches!(p.items[0], Item::Interrupt));
}

#[test]
fn tool_call_result_pairing() {
    let mut p = Projection::new();
    p.apply(&ev("tool/call", 0, json!({"turn":1,"step":0,"callId":"c1","name":"bash","arguments":"{\"command\":\"ls\"}"})), None, false);
    p.apply(
        &ev("tool/result", 1, json!({"turn":1,"step":0,"message":{"id":"r1","role":"user","content":[{"type":"tool-result","toolCallId":"c1","content":[{"type":"text","text":"ok output"}]}],"source":{"kind":"tool","callId":"c1"}}})),
        None,
        false,
    );
    assert_eq!(p.items.len(), 1);
    match &p.items[0] {
        Item::Tool {
            name,
            status,
            result,
            error,
            ..
        } => {
            assert_eq!(name, "bash");
            assert_eq!(*status, ToolStatus::Ok);
            assert_eq!(result, "ok output");
            assert!(error.is_none());
        }
        other => panic!("expected tool item, got {other:?}"),
    }
}

#[test]
fn tool_result_error_marks_card() {
    let mut p = Projection::new();
    p.apply(
        &ev(
            "tool/call",
            0,
            json!({"turn":1,"step":0,"callId":"c1","name":"bash","arguments":"{}"}),
        ),
        None,
        false,
    );
    p.apply(
        &ev("tool/result", 1, json!({"turn":1,"step":0,"error":{"name":"E","code":"DENIED"},"message":{"id":"r","role":"user","content":[{"type":"tool-result","toolCallId":"c1","content":[],"isError":true}],"source":{"kind":"tool","callId":"c1"}}})),
        None,
        false,
    );
    match &p.items[0] {
        Item::Tool { status, error, .. } => {
            assert_eq!(*status, ToolStatus::Error);
            assert_eq!(error.as_deref(), Some("E: DENIED"));
        }
        _ => panic!("expected tool"),
    }
}

#[test]
fn streaming_chunks_accumulate_then_settle() {
    let mut p = Projection::new();
    p.apply_stream(&StreamFrame::Start { turn: 1, step: 0 });
    p.apply_stream(&StreamFrame::Chunk {
        chunk: json!({"type":"block-start","index":0,"blockType":"text"}),
    });
    p.apply_stream(&StreamFrame::Chunk {
        chunk: json!({"type":"text-delta","index":0,"text":"he"}),
    });
    p.apply_stream(&StreamFrame::Chunk {
        chunk: json!({"type":"text-delta","index":0,"text":"llo"}),
    });
    match &p.items[0] {
        Item::Assistant { text, streaming } => {
            assert_eq!(text, "hello");
            assert!(*streaming);
        }
        other => panic!("expected streaming assistant, got {other:?}"),
    }
    p.apply(&assistant(2, 1, "hello"), None, false);
    match &p.items[0] {
        Item::Assistant { text, streaming } => {
            assert_eq!(text, "hello");
            assert!(!*streaming);
        }
        other => panic!("expected settled assistant, got {other:?}"),
    }
}

#[test]
fn reasoning_streams_to_own_row() {
    let mut p = Projection::new();
    p.apply_stream(&StreamFrame::Chunk {
        chunk: json!({"type":"reasoning-delta","index":0,"text":"thinking…"}),
    });
    p.apply_stream(&StreamFrame::Chunk {
        chunk: json!({"type":"text-delta","index":1,"text":"answer"}),
    });
    assert_eq!(p.items.len(), 2);
    assert!(matches!(p.items[0], Item::Reasoning { .. }));
    assert!(matches!(p.items[1], Item::Assistant { .. }));
}

#[test]
fn reset_clears_projection() {
    let mut p = Projection::new();
    p.apply(&user(0, "x"), None, true);
    p.reset("s2");
    assert!(p.items.is_empty());
    assert_eq!(p.session_id, "s2");
    assert_eq!(p.last_seq, 0);
}

#[test]
fn replay_ignores_live_only_marks() {
    let mut p = Projection::new();
    p.apply(&ev("turn/start", 0, json!({"turn": 1})), None, true);
    p.apply(
        &ev(
            "turn/end",
            1,
            json!({"turn": 1, "reason": {"kind": "aborted", "reason": {"kind":"user"}}}),
        ),
        None,
        true,
    );
    // Replay should still show the interrupt (it is durable history).
    assert!(p.items.iter().any(|i| matches!(i, Item::Interrupt)));
    assert!(!p.working);
}
