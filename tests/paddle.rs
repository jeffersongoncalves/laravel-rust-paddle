use hmac::{Hmac, KeyInit, Mac};
use laravel::config::Env;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_rust_paddle::{Paddle, PaddleConfig, PaddleError};
use serde_json::{Value, json};
use sha2::Sha256;

fn paddle() -> Paddle {
    Paddle::new(PaddleConfig {
        api_key: "pdl_key".into(),
        webhook_secret: Some("whsec".into()),
        ..PaddleConfig::default()
    })
}

fn app() -> Application {
    Application::configure()
        .replace_env(Env::default())
        .create()
}

fn sign(ts: i64, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(b"whsec").unwrap();
    mac.update(format!("{ts}:{body}").as_bytes());
    format!("ts={ts};h1={}", hex::encode(mac.finalize().into_bytes()))
}

#[tokio::test]
async fn calls_the_api() {
    app()
        .scope(async || {
            let http = client::fake().with("*", json!({ "data": { "id": "pro_1" } }));
            let paddle = paddle();
            paddle
                .products()
                .create(json!({ "name": "Pro", "tax_category": "saas" }))
                .await?;
            paddle
                .create_price("pro_1", "1000", "USD", "Monthly")
                .await?;
            paddle
                .subscriptions()
                .list(&[("status", "active".into())])
                .await?;
            paddle.cancel_subscription("sub_1", "immediately").await?;
            paddle.customers().archive("ctm_1").await?;

            let sent = http.sent();
            assert_eq!(sent[0].url(), "https://api.paddle.com/products");
            assert_eq!(sent[0].header("authorization"), Some("Bearer pdl_key"));
            assert_eq!(
                sent[1].json::<Value>().unwrap()["unit_price"],
                json!({ "amount": "1000", "currency_code": "USD" })
            );
            assert_eq!(
                sent[2].url(),
                "https://api.paddle.com/subscriptions?per_page=50&status=active"
            );
            assert_eq!(
                sent[3].json::<Value>().unwrap(),
                json!({ "effective_from": "immediately" })
            );
            assert_eq!(sent[4].method(), "PATCH");
            Ok::<(), laravel::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn errors() {
    app()
        .scope(async || {
            let _http = client::fake().with(
                "*",
                client::response()
                    .status(404)
                    .json(json!({ "error": { "type": "request_error", "code": "not_found", "detail": "Entity pro_x not found" } })),
            );
            let paddle = paddle();
            assert!(matches!(
                paddle.products().create(json!({ "name": "Pro" })).await,
                Err(PaddleError::InvalidArgument(_))
            ));
            assert!(matches!(paddle.transactions().create(json!({ "items": [] })).await, Err(PaddleError::InvalidArgument(_))));
            match paddle.products().get("pro_x").await {
                Err(PaddleError::Api { status, code, message, .. }) => {
                    assert_eq!((status, code.as_deref(), message.as_str()), (404, Some("not_found"), "Entity pro_x not found"));
                }
                other => panic!("{other:?}"),
            }
            Ok::<(), laravel::Error>(())
        })
        .await
        .unwrap();
}

#[test]
fn verifies_webhook_signatures() {
    let paddle = paddle();
    let body = r#"{"event_type":"subscription.created"}"#;
    let now = Timestamp::now().as_second();
    assert!(
        paddle
            .verify_webhook(body.as_bytes(), &sign(now, body), 5)
            .unwrap()
    );
    assert!(
        !paddle
            .verify_webhook(b"tampered", &sign(now, body), 5)
            .unwrap()
    );
    assert!(
        !paddle
            .verify_webhook(body.as_bytes(), &sign(now - 60, body), 5)
            .unwrap()
    );
    assert!(
        paddle
            .verify_webhook(body.as_bytes(), &sign(now - 60, body), 0)
            .unwrap()
    );
    assert!(!paddle.verify_webhook(body.as_bytes(), "h1=abc", 5).unwrap());
    assert!(matches!(
        Paddle::new(PaddleConfig::default()).verify_webhook(b"", "", 5),
        Err(PaddleError::InvalidArgument(_))
    ));
}
