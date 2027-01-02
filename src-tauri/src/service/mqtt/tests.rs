use super::*;

fn cfg(version: ProtocolVersion) -> ConnectConfig {
    ConnectConfig {
        version,
        client_id: "cid".into(),
        username: None,
        password: None,
        keep_alive: 60,
        clean_start: true,
    }
}

#[test]
fn remaining_length_boundaries() {
    let cases: [(usize, Vec<u8>); 6] = [
        (0, vec![0x00]),
        (127, vec![0x7F]),
        (128, vec![0x80, 0x01]),
        (16383, vec![0xFF, 0x7F]),
        (16384, vec![0x80, 0x80, 0x01]),
        (268435455, vec![0xFF, 0xFF, 0xFF, 0x7F]),
    ];
    for (value, expected) in cases {
        let encoded = encode_remaining_length(value);
        assert_eq!(encoded, expected, "value={value}");
        let (decoded, used) = decode_remaining_length(&encoded).unwrap();
        assert_eq!(decoded, value);
        assert_eq!(used, expected.len());
    }
}

#[test]
fn remaining_length_incomplete_returns_none() {
    assert_eq!(decode_remaining_length(&[]), None);
    assert_eq!(decode_remaining_length(&[0x80]), None);
    assert_eq!(decode_remaining_length(&[0x80, 0x80, 0x80, 0x80]), None);
}

#[test]
fn connect_v311_bytes_with_credentials() {
    let mut c = cfg(ProtocolVersion::V311);
    c.client_id = "cid".into();
    c.username = Some("user".into());
    c.password = Some("pass".into());
    let bytes = encode_connect(&c);
    assert_eq!(bytes[0], 0x10);
    assert_eq!(bytes[1], 0x1B); // 27 字节 body，单字节 remaining length
    let body = &bytes[2..];
    assert_eq!(&body[0..6], b"\x00\x04MQTT");
    assert_eq!(body[6], 4); // level 4
    assert_eq!(body[7], 0xC2); // username | password | clean session
    assert_eq!(&body[8..10], &60u16.to_be_bytes());
    assert_eq!(&body[10..12], &3u16.to_be_bytes());
    assert_eq!(&body[12..15], b"cid");
    assert_eq!(&body[15..17], &4u16.to_be_bytes());
    assert_eq!(&body[17..21], b"user");
    assert_eq!(&body[21..23], &4u16.to_be_bytes());
    assert_eq!(&body[23..27], b"pass");
}

#[test]
fn connect_v5_has_level5_and_empty_properties() {
    let mut c = cfg(ProtocolVersion::V5);
    c.keep_alive = 30;
    let bytes = encode_connect(&c);
    assert_eq!(bytes[0], 0x10);
    assert_eq!(bytes[1], 0x10); // 16 字节 body
    let body = &bytes[2..];
    assert_eq!(&body[0..6], b"\x00\x04MQTT");
    assert_eq!(body[6], 5); // level 5
    assert_eq!(body[7], 0x02); // clean start
    assert_eq!(&body[8..10], &30u16.to_be_bytes());
    assert_eq!(body[10], 0x00); // properties 长度 0
    assert_eq!(&body[11..13], &3u16.to_be_bytes());
    assert_eq!(&body[13..16], b"cid");
}

#[test]
fn connect_without_credentials_has_no_flags() {
    let mut c = cfg(ProtocolVersion::V311);
    c.clean_start = false;
    c.keep_alive = 0;
    let bytes = encode_connect(&c);
    let body = &bytes[2..];
    assert_eq!(body[7], 0x00);
    assert_eq!(&body[8..10], &0u16.to_be_bytes());
    assert_eq!(body.len(), 15); // 6(name)+1(level)+1(flags)+2(keepalive)+5(client id)
}

#[test]
fn publish_qos0_roundtrip() {
    let pkt = encode_publish(
        "a/b",
        b"hello",
        0,
        false,
        false,
        None,
        ProtocolVersion::V311,
    );
    assert_eq!(pkt[0], 0x30);
    let (rl, used) = decode_remaining_length(&pkt[1..]).unwrap();
    assert_eq!(1 + used + rl, pkt.len());
    let dec = decode_publish(pkt[0], &pkt[1 + used..], ProtocolVersion::V311).unwrap();
    assert_eq!(dec.topic, "a/b");
    assert_eq!(dec.payload, b"hello".to_vec());
    assert_eq!(dec.qos, 0);
    assert!(!dec.retain);
    assert_eq!(dec.packet_id, None);
}

#[test]
fn publish_qos1_roundtrip_and_puback() {
    let pkt = encode_publish("t", b"data", 1, true, false, Some(7), ProtocolVersion::V311);
    assert_eq!(pkt[0], 0x33); // qos1 + retain
    let (_, used) = decode_remaining_length(&pkt[1..]).unwrap();
    let dec = decode_publish(pkt[0], &pkt[1 + used..], ProtocolVersion::V311).unwrap();
    assert_eq!(dec.qos, 1);
    assert!(dec.retain);
    assert_eq!(dec.packet_id, Some(7));
    assert_eq!(dec.payload, b"data".to_vec());
    assert_eq!(
        encode_puback(7, ProtocolVersion::V311),
        vec![0x40, 0x02, 0x00, 0x07]
    );
}

#[test]
fn publish_v5_carries_empty_properties() {
    let pkt = encode_publish("t", b"x", 1, false, false, Some(1), ProtocolVersion::V5);
    let (_, used) = decode_remaining_length(&pkt[1..]).unwrap();
    let body = &pkt[1 + used..];
    assert_eq!(&body[0..2], &1u16.to_be_bytes()); // topic 长度
    assert_eq!(body[2], b't');
    assert_eq!(&body[3..5], &1u16.to_be_bytes()); // packet id
    assert_eq!(body[5], 0x00); // properties 长度 0
    assert_eq!(body[6], b'x'); // payload
    let dec = decode_publish(pkt[0], body, ProtocolVersion::V5).unwrap();
    assert_eq!(dec.payload, b"x".to_vec());
}

#[test]
fn publish_qos3_is_rejected() {
    assert!(decode_publish(0x36, &[], ProtocolVersion::V311).is_err());
}

#[test]
fn topic_matches_single_level_wildcard() {
    assert!(topic_matches("sport/+/player1", "sport/tennis/player1"));
    assert!(!topic_matches(
        "sport/+/player1",
        "sport/tennis/ranking/player1"
    ));
    assert!(topic_matches("+/+", "/finance"));
    assert!(!topic_matches("+/+", "/finance/usa"));
}

#[test]
fn topic_matches_multi_level_wildcard_and_system_topics() {
    assert!(topic_matches("#", "a/b/c"));
    assert!(topic_matches("sport/#", "sport")); // 匹配父级
    assert!(topic_matches("sport/#", "sport/tennis/player1"));
    assert!(!topic_matches("sport/#", "other"));
    assert!(!topic_matches("#/x", "a/x")); // # 非最后一层
    assert!(topic_matches("a/b", "a/b"));
    assert!(!topic_matches("a/b", "a/c"));
    assert!(!topic_matches("#", "$SYS/broker")); // 通配不匹配 $ 系统主题
    assert!(topic_matches("$SYS/#", "$SYS/broker"));
}

#[test]
fn subscribe_suback_roundtrip() {
    let topics = vec![("a/b".to_string(), 1u8), ("c/+".to_string(), 2u8)];
    let pkt = encode_subscribe(9, &topics, ProtocolVersion::V311);
    assert_eq!(pkt[0], 0x82);
    let (rl, used) = decode_remaining_length(&pkt[1..]).unwrap();
    assert_eq!(1 + used + rl, pkt.len());
    let body = &pkt[1 + used..];
    assert_eq!(&body[0..2], &9u16.to_be_bytes());

    let suback = [0x90, 0x04, 0x00, 0x09, 0x01, 0x02];
    let (_, used2) = decode_remaining_length(&suback[1..]).unwrap();
    let (pid, codes) = decode_suback(&suback[1 + used2..], ProtocolVersion::V311).unwrap();
    assert_eq!(pid, 9);
    assert_eq!(codes, vec![1, 2]);
}

#[test]
fn unsubscribe_unsuback_roundtrip() {
    let topics = vec!["a/b".to_string(), "c/+".to_string()];
    let pkt = encode_unsubscribe(5, &topics, ProtocolVersion::V311);
    assert_eq!(pkt[0], 0xA2);
    let unsuback = [0xB0, 0x02, 0x00, 0x05];
    let (_, used) = decode_remaining_length(&unsuback[1..]).unwrap();
    assert_eq!(decode_unsuback(&unsuback[1 + used..]).unwrap(), 5);
}

#[test]
fn pingreq_and_v5_acks_and_disconnect() {
    assert_eq!(encode_pingreq(), vec![0xC0, 0x00]);
    assert_eq!(
        encode_puback(9, ProtocolVersion::V5),
        vec![0x40, 0x04, 0x00, 0x09, 0x00, 0x00]
    );
    assert_eq!(
        encode_disconnect(ProtocolVersion::V5),
        vec![0xE0, 0x02, 0x00, 0x00]
    );
    assert_eq!(encode_disconnect(ProtocolVersion::V311), vec![0xE0, 0x00]);
}

#[test]
fn frame_accumulator_handles_fragmented_input() {
    let frame = encode_publish("t", b"hello", 0, false, false, None, ProtocolVersion::V311);
    let mut all = frame;
    all.extend_from_slice(&[0xD0, 0x00]); // PINGRESP 作为第二帧

    let mut acc = FrameAccumulator::new();
    let mut got = Vec::new();
    // 逐字节喂入，模拟最碎的分片
    for &byte in &all {
        acc.push(&[byte]);
        while let Some(f) = acc.pop() {
            got.push(f);
        }
    }
    assert_eq!(got.len(), 2);
    assert_eq!(packet_type(got[0].header), 3); // PUBLISH
    let dec = decode_publish(got[0].header, &got[0].remaining, ProtocolVersion::V311).unwrap();
    assert_eq!(dec.topic, "t");
    assert_eq!(dec.payload, b"hello".to_vec());
    assert_eq!(packet_type(got[1].header), 13); // PINGRESP
    assert!(got[1].remaining.is_empty());
}

#[test]
fn frame_accumulator_multiple_frames_single_push() {
    let mut all = encode_pingreq();
    all.extend_from_slice(&[0xD0, 0x00]);
    let mut acc = FrameAccumulator::new();
    acc.push(&all);
    let mut types = Vec::new();
    while let Some(f) = acc.pop() {
        types.push(packet_type(f.header));
    }
    assert_eq!(types, vec![12, 13]);
}

#[test]
fn connack_reject_codes() {
    let ok = MqttFrame {
        header: 0x20,
        remaining: vec![0x00, 0x00],
    };
    assert!(validate_connack(&ok, ProtocolVersion::V311).is_ok());

    let rejected = MqttFrame {
        header: 0x20,
        remaining: vec![0x00, 0x05],
    };
    let err = validate_connack(&rejected, ProtocolVersion::V311).unwrap_err();
    assert!(err.contains("拒绝"));

    let v5ok = MqttFrame {
        header: 0x20,
        remaining: vec![0x00, 0x00, 0x00],
    };
    assert!(validate_connack(&v5ok, ProtocolVersion::V5).is_ok());

    let v5bad = MqttFrame {
        header: 0x20,
        remaining: vec![0x00, 0x87, 0x00],
    };
    assert!(validate_connack(&v5bad, ProtocolVersion::V5).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconnects_after_more_than_five_recovered_disconnects() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use tauri::ipc::InvokeResponseBody;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let accepted = Arc::new(AtomicU32::new(0));
    let closed = Arc::new(AtomicBool::new(false));
    let accepted_server = accepted.clone();
    let server = tokio::spawn(async move {
        let mut held = None;
        for index in 0..7 {
            let (mut stream, _) = listener.accept().await.expect("accept");
            accepted_server.fetch_add(1, Ordering::SeqCst);
            let mut header = [0u8; 2];
            stream
                .read_exact(&mut header)
                .await
                .expect("CONNECT header");
            assert_eq!(header[0], 0x10);
            assert!(
                header[1] < 128,
                "test CONNECT unexpectedly uses multi-byte length"
            );
            let mut body = vec![0u8; header[1] as usize];
            stream.read_exact(&mut body).await.expect("CONNECT body");
            stream
                .write_all(&[0x20, 0x02, 0x00, 0x00])
                .await
                .expect("CONNACK");
            if index == 6 {
                held = Some(stream);
                break;
            }
            drop(stream);
        }
        if let Some(mut stream) = held {
            let mut buf = [0u8; 256];
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
    });

    let closed_events = closed.clone();
    let channel: Channel<MqttClientMessage> = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body
            && let Ok(message) = serde_json::from_str::<serde_json::Value>(&json)
            && message["kind"] == "closed"
        {
            closed_events.store(true, Ordering::SeqCst);
        }
        Ok::<(), tauri::Error>(())
    });
    let sessions = new_sessions();
    connect(
        &sessions,
        MqttConnectSpec {
            host: "127.0.0.1".into(),
            port,
            use_tls: false,
            client_id: Some("reconnect-test".into()),
            username: None,
            password: None,
            version: "3.1.1".into(),
            keep_alive_secs: Some(60),
            clean_session: Some(true),
            verify_tls: None,
            ca_pem: None,
            scheme: None,
            path: None,
        },
        "reconnect-session".into(),
        channel,
    )
    .await
    .expect("initial MQTT connect");

    let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
    while tokio::time::Instant::now() < deadline
        && accepted.load(Ordering::SeqCst) < 7
        && !closed.load(Ordering::SeqCst)
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let reconnected = accepted.load(Ordering::SeqCst) >= 7 && !closed.load(Ordering::SeqCst);
    let _ = disconnect(&sessions, "reconnect-session").await;
    if reconnected {
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("server shutdown")
            .expect("server task");
    } else {
        server.abort();
    }
    assert!(
        reconnected,
        "session accepted={} closed={}; a successful reconnect must reset the failure budget",
        accepted.load(Ordering::SeqCst),
        closed.load(Ordering::SeqCst),
    );
}

#[test]
fn packet_id_wraps() {
    assert_eq!(next_packet_id(0), 1);
    assert_eq!(next_packet_id(1), 2);
    assert_eq!(next_packet_id(65534), 65535);
    assert_eq!(next_packet_id(65535), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::result_large_err)]
async fn mqtt_over_websocket_round_trip() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::ipc::InvokeResponseBody;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    use tokio_tungstenite::tungstenite::protocol::Message as WebSocketMessage;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let negotiated = Arc::new(AtomicBool::new(false));
    let negotiated_server = negotiated.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let callback = move |request: &Request, response: Response| {
            let selected = request
                .headers()
                .get("Sec-WebSocket-Protocol")
                .and_then(|value| value.to_str().ok())
                .map(|value| value.trim().eq_ignore_ascii_case("mqtt"))
                .unwrap_or(false);
            negotiated_server.store(selected, Ordering::SeqCst);
            let mut response = response;
            response
                .headers_mut()
                .append("Sec-WebSocket-Protocol", "mqtt".parse().expect("header"));
            Ok::<_, tokio_tungstenite::tungstenite::handshake::server::ErrorResponse>(response)
        };
        let mut socket = tokio_tungstenite::accept_hdr_async(stream, callback)
            .await
            .expect("websocket handshake");

        let _connect = match socket
            .next()
            .await
            .expect("CONNECT frame")
            .expect("CONNECT message")
        {
            WebSocketMessage::Binary(data) => data,
            message => panic!("expected binary CONNECT, got {message:?}"),
        };
        socket
            .send(WebSocketMessage::Binary(vec![0x20, 0x02, 0x00, 0x00]))
            .await
            .expect("CONNACK");

        let subscribe = match socket
            .next()
            .await
            .expect("SUBSCRIBE frame")
            .expect("SUBSCRIBE message")
        {
            WebSocketMessage::Binary(data) => data,
            message => panic!("expected binary SUBSCRIBE, got {message:?}"),
        };
        assert_eq!(subscribe[0], 0x82);
        let subscribe_id = u16::from_be_bytes([subscribe[2], subscribe[3]]);
        socket
            .send(WebSocketMessage::Binary(vec![
                0x90,
                0x03,
                (subscribe_id >> 8) as u8,
                (subscribe_id & 0xff) as u8,
                0x00,
            ]))
            .await
            .expect("SUBACK");

        socket
            .send(WebSocketMessage::Binary(vec![
                0x30, 0x0b, 0x00, 0x05, b'n', b'e', b'w', b's', b'h', b'e', b'l', b'l', b'o',
            ]))
            .await
            .expect("PUBLISH");

        let publish = loop {
            match socket
                .next()
                .await
                .expect("client PUBLISH frame")
                .expect("client PUBLISH message")
            {
                WebSocketMessage::Binary(data) => break data,
                WebSocketMessage::Ping(data) => {
                    socket
                        .send(WebSocketMessage::Pong(data))
                        .await
                        .expect("pong");
                }
                message => panic!("expected binary PUBLISH, got {message:?}"),
            }
        };
        assert_eq!(publish[0], 0x30);
        let body = decode_publish(publish[0], &publish[2..], ProtocolVersion::V311)
            .expect("decode client PUBLISH");
        assert_eq!(body.topic, "reqora/1");
        assert_eq!(body.payload, b"hello".to_vec());

        let disconnect = loop {
            match socket
                .next()
                .await
                .expect("DISCONNECT frame")
                .expect("DISCONNECT message")
            {
                WebSocketMessage::Binary(data) => break data,
                WebSocketMessage::Ping(data) => {
                    socket
                        .send(WebSocketMessage::Pong(data))
                        .await
                        .expect("pong");
                }
                message => panic!("expected binary DISCONNECT, got {message:?}"),
            }
        };
        assert_eq!(disconnect[0], 0xe0);
    });

    let kinds = Arc::new(StdMutex::new(Vec::<String>::new()));
    let received_kinds = kinds.clone();
    let channel: Channel<MqttClientMessage> = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body
            && let Ok(message) = serde_json::from_str::<serde_json::Value>(&json)
            && let Some(kind) = message["kind"].as_str()
        {
            received_kinds
                .lock()
                .expect("event lock")
                .push(kind.to_string());
        }
        Ok::<(), tauri::Error>(())
    });
    let sessions = new_sessions();
    connect(
        &sessions,
        MqttConnectSpec {
            host: format!("ws://127.0.0.1:{port}/mqtt"),
            port: 0,
            use_tls: false,
            client_id: Some("websocket-test".into()),
            username: None,
            password: None,
            version: "3.1.1".into(),
            keep_alive_secs: Some(0),
            clean_session: Some(true),
            verify_tls: None,
            ca_pem: None,
            scheme: None,
            path: None,
        },
        "websocket-session".into(),
        channel,
    )
    .await
    .expect("WebSocket MQTT connect");
    subscribe(
        &sessions,
        "websocket-session",
        vec![MqttSubscription {
            topic: "news".into(),
            qos: 0,
        }],
    )
    .await
    .expect("subscribe");
    publish(
        &sessions,
        "websocket-session",
        "reqora/1".into(),
        "hello".into(),
        0,
        false,
    )
    .await
    .expect("publish");
    tokio::time::sleep(Duration::from_millis(120)).await;
    disconnect(&sessions, "websocket-session")
        .await
        .expect("disconnect");
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("server shutdown")
        .expect("server task");
    assert!(negotiated.load(Ordering::SeqCst));
    let events = kinds.lock().expect("event lock").clone();
    for expected in ["open", "subscribed", "message", "published", "closed"] {
        assert!(
            events.contains(&expected.into()),
            "missing {expected}: {events:?}"
        );
    }
}

#[test]
fn mqtt_url_and_scheme_are_normalized() {
    assert!(normalize_mqtt_target("http://host".into(), 0, None, None, false).is_err());
    assert!(normalize_mqtt_target("host".into(), 1883, Some("http".into()), None, false).is_err());
    let (host, port, transport, path) = normalize_mqtt_target(
        "wss://broker.local:9443/events".into(),
        0,
        None,
        None,
        false,
    )
    .expect("wss URL");
    assert_eq!(host, "broker.local");
    assert_eq!(port, 9443);
    assert_eq!(transport, Transport::WebSocketTls);
    assert_eq!(path, "events");
    let (_, port, transport, path) = normalize_mqtt_target(
        "broker.local".into(),
        0,
        Some("wss".into()),
        Some("mqtt".into()),
        false,
    )
    .expect("wss scheme");
    assert_eq!(port, 8084);
    assert_eq!(transport, Transport::WebSocketTls);
    assert_eq!(path, "mqtt");
}
