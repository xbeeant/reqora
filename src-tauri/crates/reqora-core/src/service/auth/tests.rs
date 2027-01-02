use super::*;

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

const VANILLA_CR: &str = concat!(
    "GET\n",
    "/\n",
    "\n",
    "host:examplebucket.s3.amazonaws.com\n",
    "x-amz-content-sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n",
    "x-amz-date:20130524T000000Z\n",
    "\n",
    "host;x-amz-content-sha256;x-amz-date\n",
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
);

fn sample_sigv4() -> SigV4Config {
    SigV4Config {
        access_key_id: "AKIDEXAMPLE".into(),
        secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".into(),
        region: "us-east-1".into(),
        service: "s3".into(),
        ..Default::default()
    }
}

#[test]
fn sha256_hex_known_vectors() {
    assert_eq!(sha256_hex(b""), EMPTY_SHA256);
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn canonical_request_get_vanilla_hardcoded() {
    let url = Url::parse("https://examplebucket.s3.amazonaws.com/").unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        "host",
        HeaderValue::from_static("examplebucket.s3.amazonaws.com"),
    );
    headers.insert("x-amz-date", HeaderValue::from_static("20130524T000000Z"));
    headers.insert(
        "x-amz-content-sha256",
        HeaderValue::from_static(EMPTY_SHA256),
    );
    // 传入小写方法，验证会被规范化为大写。
    let (canonical, signed) = canonical_request("get", &url, &headers, EMPTY_SHA256, false);
    assert_eq!(canonical, VANILLA_CR);
    assert_eq!(signed, "host;x-amz-content-sha256;x-amz-date");
}

#[test]
fn canonical_query_sorts_and_encodes() {
    let url = Url::parse("https://example.com/path?z=last&a=hello%20world&a=early&m=a/b").unwrap();
    assert_eq!(
        canonical_query(&url),
        "a=early&a=hello%20world&m=a%2Fb&z=last"
    );
}

#[test]
fn canonical_uri_no_double_encoding() {
    let url = Url::parse("https://example.com/a%20b/c~d").unwrap();
    assert_eq!(canonical_uri(&url), "/a%20b/c~d");
    // url crate 会把字面空格规范化成 %20，不应出现 %2520。
    let url2 = Url::parse("https://example.com/a b").unwrap();
    assert_eq!(canonical_uri(&url2), "/a%20b");
    let (canonical, _) = canonical_request("GET", &url, &HeaderMap::new(), EMPTY_SHA256, false);
    assert!(!canonical.contains("%2520"));
}

#[test]
fn hmac_chain_known_values() {
    // RFC 4231 test case 2，验证 HMAC-SHA256 基础实现。
    assert_eq!(
        hex::encode(hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    // AWS 官方密钥派生链（date=20130524, region=us-east-1, service=s3）的最终 kSigning。
    let key = signing_key(
        "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        "20130524",
        "us-east-1",
        "s3",
    );
    assert_eq!(
        hex::encode(key),
        "f117494eff5d09da21cbf7f0339559ea04fc9582d31299cb992be70a6b27c97a"
    );
}

#[test]
fn signature_known_and_stable() {
    let first = sign_string(
        "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        "20130524",
        "20130524T000000Z",
        "us-east-1",
        "s3",
        VANILLA_CR,
    );
    let second = sign_string(
        "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        "20130524",
        "20130524T000000Z",
        "us-east-1",
        "s3",
        VANILLA_CR,
    );
    assert_eq!(first, second);
    assert_eq!(first.len(), 64);
    assert_eq!(
        first,
        "59d704f75576980a08333a71d37c8c7a666713ef305e7b9a6ac767f3f05dcd6d"
    );
}

#[test]
fn pkce_s256_relation() {
    let (verifier, challenge) = pkce_pair();
    assert!(verifier.len() >= 43);
    assert!(!verifier.contains('=') && !challenge.contains('='));
    assert!(
        verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_eq!(
        challenge,
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    );
}

#[test]
fn utc_now_parts_format() {
    let (amz_date, short_date, now_ms) = utc_now_parts();
    assert_eq!(amz_date.len(), 16);
    assert_eq!(short_date.len(), 8);
    assert_eq!(&amz_date[8..9], "T");
    assert!(amz_date.ends_with('Z'));
    assert_eq!(&amz_date[..8], short_date);
    assert!(short_date.bytes().all(|b| b.is_ascii_digit()));
    assert!(now_ms > 1_600_000_000_000);
    // 纯手写日期换算的已知锚点。
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(1), (1970, 1, 2));
    assert_eq!(civil_from_days(18_262), (2020, 1, 1));
    assert_eq!(civil_from_days(20_000), (2024, 10, 4));
}

#[test]
fn authorize_url_params() {
    let cfg = OAuth2Config {
        grant: "authorizationCode".into(),
        auth_url: Some("https://idp.example.com/oauth/authorize".into()),
        client_id: Some("client-1".into()),
        redirect_uri: Some("http://127.0.0.1:8787/cb".into()),
        scope: Some("openid profile".into()),
        audience: Some("api://default".into()),
        ..Default::default()
    };
    let url = Url::parse(&authorize_url(&cfg, "state-xyz", Some("chal-abc")).unwrap()).unwrap();
    let params: HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(
        params.get("response_type").map(|v| v.as_ref()),
        Some("code")
    );
    assert_eq!(
        params.get("client_id").map(|v| v.as_ref()),
        Some("client-1")
    );
    assert_eq!(params.get("state").map(|v| v.as_ref()), Some("state-xyz"));
    assert_eq!(
        params.get("scope").map(|v| v.as_ref()),
        Some("openid profile")
    );
    assert_eq!(
        params.get("audience").map(|v| v.as_ref()),
        Some("api://default")
    );
    assert_eq!(
        params.get("redirect_uri").map(|v| v.as_ref()),
        Some("http://127.0.0.1:8787/cb")
    );
    assert_eq!(
        params.get("code_challenge").map(|v| v.as_ref()),
        Some("chal-abc")
    );
    assert_eq!(
        params.get("code_challenge_method").map(|v| v.as_ref()),
        Some("S256")
    );
}

#[test]
fn sigv4_header_authorization() {
    let url = Url::parse("https://examplebucket.s3.amazonaws.com/test.txt").unwrap();
    let outcome = sigv4_outcome(
        &sample_sigv4(),
        "GET",
        &url,
        &HeaderMap::new(),
        EMPTY_SHA256,
    )
    .unwrap();
    let auth = outcome
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        .map(|(_, v)| v.clone())
        .unwrap();
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"));
    assert!(auth.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"));
    assert!(auth.contains("Signature="));
    assert!(
        outcome
            .headers
            .iter()
            .any(|(k, _)| k.as_str() == "x-amz-date")
    );
    assert!(
        outcome
            .headers
            .iter()
            .any(|(k, _)| k.as_str() == "x-amz-content-sha256")
    );
    assert!(outcome.query.is_empty());
}

#[test]
fn sigv4_presign_query_complete() {
    let mut cfg = sample_sigv4();
    cfg.sign_query = true;
    cfg.expires_in = Some(900);
    cfg.session_token = Some("session-token".into());
    let url = Url::parse("https://examplebucket.s3.amazonaws.com/test.txt").unwrap();
    let outcome = sigv4_outcome(&cfg, "GET", &url, &HeaderMap::new(), UNSIGNED_PAYLOAD).unwrap();
    let keys: Vec<&str> = outcome.query.iter().map(|(k, _)| k.as_str()).collect();
    for expected in [
        "X-Amz-Algorithm",
        "X-Amz-Credential",
        "X-Amz-Date",
        "X-Amz-Expires",
        "X-Amz-SignedHeaders",
        "X-Amz-Security-Token",
        "X-Amz-Signature",
    ] {
        assert!(keys.contains(&expected), "缺少预签名参数 {expected}");
    }
    let get = |name: &str| {
        outcome
            .query
            .iter()
            .find(|(k, _)| k.as_str() == name)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert_eq!(get("X-Amz-Algorithm"), ALGORITHM);
    assert_eq!(get("X-Amz-Expires"), "900");
    assert_eq!(get("X-Amz-SignedHeaders"), "host");
    let signature = get("X-Amz-Signature");
    assert_eq!(signature.len(), 64);
    assert!(signature.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(outcome.headers.is_empty());
}

#[test]
fn mtls_pem_concat_and_p12_error() {
    let cert = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
    let key = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----";
    let ca = "-----BEGIN CERTIFICATE-----\nROOT\n-----END CERTIFICATE-----";
    let cfg = MtlsConfig {
        cert_pem: Some(cert.into()),
        key_pem: Some(key.into()),
        ca_pem: Some(ca.into()),
        min_tls_version: Some("1.2".into()),
        ..Default::default()
    };
    let outcome = mtls_outcome(&cfg).unwrap();
    assert_eq!(
        String::from_utf8(outcome.identity_pem.clone().unwrap()).unwrap(),
        format!("{key}\n{cert}\n")
    );
    assert_eq!(
        String::from_utf8(outcome.ca_pem.clone().unwrap()).unwrap(),
        format!("{ca}\n")
    );
    assert!(outcome.min_tls_12);

    // 仅提供无效 PKCS#12 而无 PEM：直接解析并返回明确的 PKCS#12 错误，而非要求先转 PEM。
    let p12 = MtlsConfig {
        p12_base64: Some("MIIxxx".into()),
        ..Default::default()
    };
    let err = mtls_outcome(&p12).unwrap_err();
    match err {
        AppError::InvalidInput(msg) => assert!(msg.contains("PKCS#12")),
        other => panic!("期望 InvalidInput，实际 {other:?}"),
    }
}

#[test]
fn mtls_rejects_invalid_pem() {
    let cfg = MtlsConfig {
        cert_pem: Some("not-a-cert".into()),
        key_pem: Some("-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----".into()),
        ..Default::default()
    };
    assert!(matches!(mtls_outcome(&cfg), Err(AppError::InvalidInput(_))));
}

#[tokio::test]
async fn oauth2_direct_bearer_no_network() {
    let cfg = OAuth2Config {
        grant: "authorizationCode".into(),
        access_token: Some("abc123".into()),
        token_type: Some("Bearer".into()),
        ..Default::default()
    };
    let outcome = oauth2_outcome(&cfg).await.unwrap();
    assert_eq!(
        outcome.headers[0],
        ("Authorization".to_string(), "Bearer abc123".to_string())
    );
    assert_eq!(outcome.oauth2.unwrap().access_token, "abc123");

    // token_prefix 可覆盖前缀。
    let cfg2 = OAuth2Config {
        token_prefix: Some("Token".into()),
        ..cfg
    };
    let outcome2 = oauth2_outcome(&cfg2).await.unwrap();
    assert_eq!(outcome2.headers[0].1, "Token abc123");
}

#[tokio::test]
async fn oauth2_implicit_requires_prior_auth() {
    // grant=implicit 且无 access_token：在发起任何网络请求之前就应报参数错误。
    let cfg = OAuth2Config {
        grant: "implicit".into(),
        token_url: Some("http://127.0.0.1:1/token".into()),
        ..Default::default()
    };
    assert!(matches!(
        oauth2_outcome(&cfg).await,
        Err(AppError::InvalidInput(_))
    ));
}

#[test]
fn digest_matches_rfc_7616_sha256_vector() {
    let cfg = DigestConfig {
        username: "Mufasa".into(),
        password: "Circle of Life".into(),
    };
    let challenge = concat!(
        r#"Digest realm="http-auth@example.org", qop="auth, auth-int", "#,
        r#"algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", "#,
        r#"opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#
    );
    let header = digest_authorization_with_cnonce(
        &cfg,
        "GET",
        "/dir/index.html",
        &[challenge.to_string()],
        "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
    )
    .unwrap()
    .unwrap();
    assert!(header.starts_with("Digest "));
    assert!(header.contains(
        r#"response="753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1""#
    ));
    assert!(header.contains("qop=auth"));
    assert!(header.contains("nc=00000001"));
    assert!(header.contains(r#"uri="/dir/index.html""#));
}

#[test]
fn digest_selects_digest_from_combined_challenge_and_escapes_values() {
    let cfg = DigestConfig {
        username: "user\"name".into(),
        password: "secret".into(),
    };
    let challenges = vec![
        r#"Basic realm="fallback""#.to_string(),
        r#"Digest realm="a \"quoted\" realm", nonce="n,1", algorithm=MD5, qop=auth"#.to_string(),
    ];
    let header =
        digest_authorization_with_cnonce(&cfg, "POST", "/v1/items?x=1", &challenges, "cnonce")
            .unwrap()
            .unwrap();
    assert!(header.contains(r#"username="user\"name""#));
    assert!(header.contains(r#"realm="a \"quoted\" realm""#));
    assert!(header.contains(r#"nonce="n,1""#));
    assert!(header.contains("algorithm=MD5"));
}

#[test]
fn digest_rejects_unsupported_or_incomplete_challenges() {
    let cfg = DigestConfig {
        username: "u".into(),
        password: "p".into(),
    };
    let unsupported_algorithm =
        vec![r#"Digest realm="r", nonce="n", algorithm=SHA-1, qop=auth"#.to_string()];
    assert!(matches!(
        digest_authorization(&cfg, "GET", "/", &unsupported_algorithm),
        Err(AppError::InvalidInput(message)) if message.contains("不支持的算法")
    ));

    let missing_nonce = vec![r#"Digest realm="r", qop=auth"#.to_string()];
    assert!(matches!(
        digest_authorization(&cfg, "GET", "/", &missing_nonce),
        Err(AppError::InvalidInput(message)) if message.contains("缺少 nonce")
    ));

    assert_eq!(
        digest_authorization(&cfg, "GET", "/", &["Basic realm=\"x\"".into()]).unwrap(),
        None
    );
}

#[test]
fn mtls_p12_decodes_openssl_bundles_and_pem_keypairs() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let expected_cert = include_str!("../testdata/mtls_fixture_cert.pem").trim();
    let expected_key = include_str!("../testdata/mtls_fixture_key.pem").trim();

    let fixtures: [(&[u8], &str); 5] = [
        (
            include_bytes!("../testdata/mtls_pbes2_aes256.p12"),
            "secret123",
        ),
        (
            include_bytes!("../testdata/mtls_legacy_rc2_3des.p12"),
            "secret123",
        ),
        (
            include_bytes!("../testdata/mtls_pbe_sha1_3des.p12"),
            "secret123",
        ),
        (include_bytes!("../testdata/mtls_empty_pass.p12"), ""),
        (include_bytes!("../testdata/mtls_unencrypted_key.p12"), ""),
    ];

    for (bytes, password) in fixtures {
        let b64 = STANDARD.encode(bytes);
        let wrapped = format!("{}\n  {}", &b64[..64], &b64[64..]);
        let outcome = mtls_outcome(&MtlsConfig {
            p12_base64: Some(wrapped),
            passphrase: Some(password.to_string()),
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("expected PFX decode to succeed: {e:?}"));
        let identity = String::from_utf8(outcome.identity_pem.unwrap()).unwrap();
        assert!(identity.contains(expected_cert), "cert PEM mismatch");
        assert!(identity.contains(expected_key), "key PEM mismatch");
        reqwest::Identity::from_pem(identity.as_bytes())
            .expect("rustls/reqwest must accept decoded PKCS#8 key + cert PEM");
    }

    let pb2 = include_bytes!("../testdata/mtls_pbes2_aes256.p12");
    let wrong_pass = mtls_outcome(&MtlsConfig {
        p12_base64: Some(STANDARD.encode(pb2)),
        passphrase: Some("wrong-password".into()),
        ..Default::default()
    })
    .unwrap_err();
    assert!(
        matches!(wrong_pass, AppError::InvalidInput(msg) if msg.contains("口令错误或文件已损坏"))
    );

    let bad_b64 = mtls_outcome(&MtlsConfig {
        p12_base64: Some("!!!not-base64!!!".into()),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(bad_b64, AppError::InvalidInput(msg) if msg.contains("base64")));

    let override_cfg = MtlsConfig {
        p12_base64: Some("not-even-base64".into()),
        cert_pem: Some(expected_cert.into()),
        key_pem: Some(expected_key.into()),
        ..Default::default()
    };
    assert!(mtls_outcome(&override_cfg).is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mtls_p12_identity_completes_mutual_tls_handshake() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
    use rustls::{RootCertStore, ServerConfig};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsAcceptor;

    fn pem_certs(pem: &str) -> Vec<CertificateDer<'static>> {
        CertificateDer::pem_slice_iter(pem.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn pem_key(pem: &str) -> PrivateKeyDer<'static> {
        PrivateKeyDer::from_pem_slice(pem.as_bytes()).unwrap()
    }

    let server_cert_pem = include_str!("../testdata/mtls_server_cert.pem");
    let server_key_pem = include_str!("../testdata/mtls_server_key.pem");
    let ca_cert_pem = include_str!("../testdata/mtls_ca_cert.pem");

    let mut server_client_roots = RootCertStore::empty();
    for cert in pem_certs(ca_cert_pem) {
        server_client_roots.add(cert).unwrap();
    }

    let verifier = rustls::server::WebPkiClientVerifier::builder(Arc::new(server_client_roots))
        .build()
        .unwrap();
    let server_config =
        ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .unwrap()
            .with_client_cert_verifier(verifier)
            .with_single_cert(
                [pem_certs(server_cert_pem), pem_certs(ca_cert_pem)].concat(),
                pem_key(server_key_pem),
            )
            .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(server_config));
    let server_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut tls = acceptor.accept(stream).await.unwrap();
        let mut buf = [0u8; 256];
        let n = tls.read(&mut buf).await.unwrap();
        assert!(n > 0);
        tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nmtls")
            .await
            .unwrap();
        let _ = tls.shutdown().await;
    });

    let p12_b64 = STANDARD.encode(include_bytes!("../testdata/mtls_pbes2_aes256.p12"));
    let outcome = mtls_outcome(&MtlsConfig {
        p12_base64: Some(p12_b64),
        passphrase: Some("secret123".into()),
        min_tls_version: Some("1.2".into()),
        ..Default::default()
    })
    .unwrap();

    let identity_bytes = outcome.identity_pem.unwrap();
    let identity = reqwest::Identity::from_pem(&identity_bytes).unwrap();
    let ca_bytes = outcome.ca_pem.expect("PFX should carry the CA certificate");
    let root_ca = reqwest::Certificate::from_pem(&ca_bytes).unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .identity(identity)
        .add_root_certificate(root_ca)
        .build()
        .unwrap();

    let response = client
        .get(format!("https://localhost:{}/mtls", addr.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.text().await.unwrap(), "mtls");
    server_task.await.unwrap();
}

#[test]
fn parses_oauth_callback_urls_queries_fragments_and_state() {
    let cb = parse_callback_url("http://127.0.0.1:8080/callback?code=abc%2B123&state=st1", Some("st1")).unwrap();
    assert_eq!(cb.code.as_deref(), Some("abc+123"));
    assert_eq!(cb.state.as_deref(), Some("st1"));

    let frag = parse_callback_url("https://app.example/callback#access_token=tok123&token_type=Bearer&expires_in=3600", None).unwrap();
    assert_eq!(frag.access_token.as_deref(), Some("tok123"));
    assert_eq!(frag.expires_in, Some(3600));

    assert!(parse_callback_url("code=x&state=evil", Some("st1")).is_err());
    let err = parse_callback_url("error=access_denied&error_description=user+cancelled", None).unwrap_err();
    assert!(err.to_string().contains("access_denied"));
    assert!(parse_callback_url("foo=bar", None).is_err());
}

async fn spawn_oauth_server(
    device_statuses: Vec<(u16, String)>,
) -> (String, tokio::task::JoinHandle<usize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut token_hits = 0usize;
        for (status, body) in device_statuses {
            let Ok(Ok((mut stream, _))) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                listener.accept(),
            ).await else { break };
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            if req.contains("device_code=") {
                token_hits += 1;
            }
            let header = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
        }
        token_hits
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

fn device_test_cfg(base: &str) -> OAuth2Config {
    OAuth2Config {
        grant: "deviceCode".into(),
        client_id: Some("tv-client".into()),
        client_secret: Some("secret".into()),
        token_url: Some(format!("{base}/token")),
        device_authorization_endpoint: Some(format!("{base}/device")),
        scope: Some("read".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn device_flow_authorization_and_polling_succeeds_after_pending_and_slow_down() {
    let (base, server) = spawn_oauth_server(vec![
        (200, r#"{"device_code":"dev-1","user_code":"ABCD-1234","verification_uri":"https://idp.example/activate","verification_uri_complete":"https://idp.example/activate?user_code=ABCD-1234","expires_in":120,"interval":1}"#.into()),
        (400, r#"{"error":"authorization_pending"}"#.into()),
        (400, r#"{"error":"slow_down"}"#.into()),
        (200, r#"{"access_token":"at-xyz","refresh_token":"rt-xyz","token_type":"Bearer","expires_in":3600}"#.into()),
    ]).await;
    let cfg = device_test_cfg(&base);
    let device = request_device_authorization(&cfg).await.unwrap();
    assert_eq!(device.user_code, "ABCD-1234");
    assert_eq!(device.verification_uri_complete.as_deref(), Some("https://idp.example/activate?user_code=ABCD-1234"));

    let cancel = std::sync::atomic::AtomicBool::new(false);
    let intervals = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let rec = intervals.clone();
    let token = poll_device_token_with_sleep(&cfg, &device, &cancel, Some(10), move |secs| {
        rec.lock().unwrap().push(secs);
        async {}
    }).await.unwrap();
    assert_eq!(token.access_token, "at-xyz");
    assert_eq!(token.refresh_token.as_deref(), Some("rt-xyz"));
    assert_eq!(intervals.lock().unwrap().as_slice(), &[1, 1, 6]);
    assert_eq!(server.await.unwrap(), 3);
}

#[tokio::test]
async fn device_flow_handles_access_denied_and_expiry_and_cancel() {
    let (base, server) = spawn_oauth_server(vec![
        (200, r#"{"device_code":"d2","user_code":"WXYZ","verification_uri":"https://v.example","expires_in":60,"interval":1}"#.into()),
        (400, r#"{"error":"access_denied"}"#.into()),
    ]).await;
    let cfg = device_test_cfg(&base);
    let device = request_device_authorization(&cfg).await.unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let err = poll_device_token_with_sleep(&cfg, &device, &cancel, Some(5), |_| async {}).await.unwrap_err();
    assert!(err.to_string().contains("access_denied") || err.to_string().contains("拒绝"));
    server.await.unwrap();

    // Expired token response stops immediately
    let (base2, server2) = spawn_oauth_server(vec![
        (400, r#"{"error":"expired_token"}"#.into()),
    ]).await;
    let cfg2 = device_test_cfg(&base2);
    let dev2 = DeviceAuthorization {
        device_code: "d".into(), user_code: "u".into(), verification_uri: "https://v".into(),
        verification_uri_complete: None, expires_in: 60, interval: 1,
    };
    assert!(matches!(
        poll_device_token_with_sleep(&cfg2, &dev2, &cancel, Some(5), |_| async {}).await,
        Err(AppError::Timeout)
    ));
    server2.await.unwrap();

    // Cancel flag before sleep
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(poll_device_token_with_sleep(&cfg2, &dev2, &cancel, Some(5), |_| async {}).await.is_err());
}

#[tokio::test]
async fn loopback_callback_listener_receives_browser_redirect() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let redirect = format!("http://127.0.0.1:{port}/cb");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let client = reqwest::Client::new();
    let cancel_task = cancel.clone();
    let redirect_task = redirect.clone();
    let handle = tokio::spawn(async move {
        listen_loopback_callback(&redirect_task, "expected-state", 10, &cancel_task).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let resp = client.get(format!("http://127.0.0.1:{port}/cb?code=cb-code&state=expected-state")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let cb = handle.await.unwrap().unwrap();
    assert_eq!(cb.code.as_deref(), Some("cb-code"));
}
