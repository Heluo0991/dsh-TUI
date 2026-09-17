use super::*;
use serde_json::json;

#[test]
fn request_round_trip() {
    let frame = Frame::Request {
        id: 7,
        method: "session/prompt".into(),
        params: json!({"text": "hi"}),
    };
    let line = encode(&frame);
    assert_eq!(decode(&line), Some(frame));
}

#[test]
fn notification_round_trip() {
    let frame = Frame::Notification {
        method: "session/event".into(),
        params: json!({
            "sessionId": "s1",
            "replay": false,
            "event": {"type": "turn/start", "seq": 3, "time": 1, "data": {"turn": 1}}
        }),
    };
    assert_eq!(decode(&encode(&frame)), Some(frame));
}

#[test]
fn response_result_and_error() {
    let ok = Frame::Response {
        id: 2,
        result: Some(json!({"ok": true})),
        error: None,
    };
    assert_eq!(decode(&encode(&ok)), Some(ok));
    let err = Frame::Response {
        id: 3,
        result: None,
        error: Some(RpcError {
            code: Some(-32601),
            message: Some("unknown method".into()),
            data: serde_json::Value::Null,
        }),
    };
    assert_eq!(decode(&encode(&err)), Some(err));
}

#[test]
fn malformed_lines_are_skipped() {
    assert_eq!(decode(""), None);
    assert_eq!(decode("   "), None);
    assert_eq!(decode("not json"), None);
    assert_eq!(decode("[1,2,3]"), None);
    assert_eq!(decode("{\"foo\":1}"), None); // no id and no method
    assert_eq!(decode("{\"id\":1"), None);
}

#[test]
fn session_event_params_parse() {
    let params = json!({
        "sessionId": "s-1",
        "replay": true,
        "event": {
            "type": "user/message",
            "seq": 4,
            "time": 1720000000000u64,
            "data": {"id": "m1", "role": "user", "content": [{"type":"text","text":"hi"}], "source": {"kind":"user"}}
        }
    });
    let parsed: SessionEventParams = serde_json::from_value(params).unwrap();
    assert_eq!(parsed.session_id, "s-1");
    assert!(parsed.replay);
    assert_eq!(parsed.event.kind, "user/message");
    assert_eq!(parsed.event.seq, 4);
}

#[test]
fn session_info_defaults() {
    let info: SessionInfo = serde_json::from_value(json!({"sessionId": "x"})).unwrap();
    assert_eq!(info.session_id, "x");
    assert!(!info.working);
    assert!(info.pending.is_empty());
    assert!(info.permissions.is_none());
}

#[test]
fn permission_and_question_params() {
    let perm: PermissionRequestParams = serde_json::from_value(json!({
        "requestId": "r1", "toolName": "bash", "queued": 0
    }))
    .unwrap();
    assert_eq!(perm.tool_name, "bash");

    let q: QuestionRequestParams = serde_json::from_value(json!({
        "requestId": "q1", "key": "1-0",
        "question": {"id": "q1", "question": "Which?", "options": [{"label": "A"}], "multiSelect": true},
        "position": 1, "total": 2
    }))
    .unwrap();
    assert!(q.question.multi_select);
    assert_eq!(q.question.options[0].label, "A");
}

#[test]
fn stream_frame_variants() {
    let start: StreamFrame =
        serde_json::from_value(json!({"type":"start","turn":1,"step":0})).unwrap();
    assert!(matches!(start, StreamFrame::Start { turn: 1, .. }));
    let chunk: StreamFrame = serde_json::from_value(
        json!({"type":"chunk","chunk":{"type":"text-delta","index":0,"text":"he"}}),
    )
    .unwrap();
    assert!(matches!(chunk, StreamFrame::Chunk { .. }));
    let end: StreamFrame = serde_json::from_value(json!({"type":"end","committed":true})).unwrap();
    assert!(matches!(end, StreamFrame::End { committed: true }));
}
