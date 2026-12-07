![Laravel Rust Paddle](banners/laravel-rust-paddle.png)

# Laravel Rust Paddle

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-paddle?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-paddle/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-paddle/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-paddle/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-paddle?style=flat-square)](LICENSE.md)

[Paddle Billing](https://www.paddle.com/) API client for [Laravel for Rust](https://laravel.com/rust): products, prices, customers, subscriptions, transactions, discounts, adjustments, events, notifications, and webhook signature verification.

Rust port of [jeffersongoncalves/laravel-paddle](https://github.com/jeffersongoncalves/laravel-paddle). Every failure is an `Err`: missing required attributes are caught before sending, and Paddle errors carry `error.code`.

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

## Installation

```toml
[dependencies]
laravel-rust-paddle = { git = "https://github.com/jeffersongoncalves/laravel-rust-paddle" }
```

```rust
providers.add(laravel_rust_paddle::PaddleServiceProvider);
```

| Env | Default | |
|---|---|---|
| `PADDLE_API_KEY` | empty | Bearer token |
| `PADDLE_SANDBOX` | `false` | Uses `https://sandbox-api.paddle.com` |
| `PADDLE_BASE_URL` | from `PADDLE_SANDBOX` | Override for a proxy |
| `PADDLE_WEBHOOK_SECRET` | unset | Notification destination secret |
| `PADDLE_DEFAULT_PER_PAGE` | `50` | |

## Usage

```rust
use laravel::container::Inject;
use laravel_rust_paddle::Paddle;
use serde_json::json;

async fn billing(paddle: Inject<Paddle>) -> laravel::Result<()> {
    let product = paddle.products().create(json!({ "name": "Pro", "tax_category": "saas" })).await?;
    let product_id = product["data"]["id"].as_str().unwrap_or_default();
    paddle.create_price(product_id, "1000", "USD", "Monthly").await?;
    let active = paddle.subscriptions().list(&[("status", "active".into())]).await?;
    paddle.cancel_subscription("sub_01h...", "next_billing_period").await?;
    Ok(())
}
```

Collections (`products()`, `prices()`, `customers()`, `subscriptions()`, `transactions()`, `discounts()`, `adjustments()`, `events()`, `notifications()`) share `list(params)`, `get(id)`, `create(attrs)`, `update(id, attrs)` and `archive(id)`.

| Extra calls | |
|---|---|
| `create_price(product, amount, currency, description)`, `customer_credit_balances(id)` | |
| `cancel_subscription`, `pause_subscription`, `resume_subscription`, `activate_subscription`, `charge_subscription`, `update_payment_method_transaction` | |
| `transaction_invoice(id)`, `credit_note(adjustment)`, `event_types()`, `replay_notification(id)`, `notification_logs(id, params)` | |

Every call returns the API's JSON as `serde_json::Value`; `get/post/patch` reach any other endpoint.

## Webhooks

```rust
let valid = paddle.verify_webhook(&raw_body, request_signature_header, 5)?;
```

Checks the `Paddle-Signature` header (`ts=..;h1=..`): HMAC-SHA256 of `ts:body` with `PADDLE_WEBHOOK_SECRET`, constant-time compare, timestamp within `max_age` seconds (0 disables the age check).

## Errors

`Result<_, PaddleError>`: `InvalidArgument` (missing attribute or webhook secret; nothing was sent), `Api { status, code, message, body }`, `Http(..)`.

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
