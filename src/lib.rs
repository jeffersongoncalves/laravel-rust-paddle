//! Paddle Billing API client for Laravel for Rust: products, prices, customers, subscriptions,
//! transactions, discounts, adjustments, events, notifications, and webhook signature
//! verification.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::client::{self, PendingRequest};
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};
use sha2::Sha256;

/// Package config, read from `PADDLE_*` env vars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddleConfig {
    /// `PADDLE_API_KEY`, sent as a bearer token.
    pub api_key: String,
    /// `PADDLE_BASE_URL`; else `https://sandbox-api.paddle.com` when `PADDLE_SANDBOX=true`,
    /// `https://api.paddle.com` otherwise.
    pub base_url: String,
    /// Notification destination secret, `PADDLE_WEBHOOK_SECRET`.
    pub webhook_secret: Option<String>,
    /// `PADDLE_DEFAULT_PER_PAGE`, default 50.
    pub default_per_page: u32,
}

impl Default for PaddleConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://api.paddle.com".into(),
            webhook_secret: None,
            default_per_page: 50,
        }
    }
}

/// A failed call.
#[derive(Debug)]
pub enum PaddleError {
    /// A required attribute is missing, or no webhook secret is set; nothing was sent.
    InvalidArgument(&'static str),
    /// Paddle refused the call: `error.detail` (or `error.code`), the `error.code`, the HTTP status
    /// and the whole body.
    Api {
        status: u16,
        code: Option<String>,
        message: String,
        body: Value,
    },
    Http(client::Error),
}

impl fmt::Display for PaddleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) => f.write_str(message),
            Self::Api { message, .. } => f.write_str(message),
            Self::Http(error) => write!(f, "Paddle request failed: {error}"),
        }
    }
}

impl std::error::Error for PaddleError {}

pub type Result<T> = std::result::Result<T, PaddleError>;

/// Query parameters (`status`, `after`, `include`, `customer_id`, ...).
pub type Params<'a> = &'a [(&'a str, String)];

fn missing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// Paddle Billing API client.
#[derive(Debug, Clone, Default)]
pub struct Paddle {
    config: PaddleConfig,
}

#[allow(clippy::missing_errors_doc)]
impl Paddle {
    #[must_use]
    pub fn new(config: PaddleConfig) -> Self {
        Self { config }
    }

    async fn send(&self, request: impl FnOnce(PendingRequest) -> PendingRequest) -> Result<Value> {
        let pending = PendingRequest::new()
            .base_url(self.config.base_url.trim_end_matches('/'))
            .token(&self.config.api_key)
            .accept_json();
        let response = request(pending).send().await.map_err(PaddleError::Http)?;
        let body: Value = response.json().unwrap_or(Value::Null);
        if response.failed() {
            let status = response.status().as_u16();
            let code = body["error"]["code"].as_str().map(str::to_owned);
            let message = body["error"]["detail"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| code.clone())
                .unwrap_or_else(|| format!("Paddle API error (HTTP {status})."));
            return Err(PaddleError::Api {
                status,
                code,
                message,
                body,
            });
        }
        Ok(body)
    }

    pub async fn get(&self, path: &str, params: Params<'_>) -> Result<Value> {
        let query = params.to_vec();
        self.send(|r| r.get(path).query(query)).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.send(|r| r.post(path).json(body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Result<Value> {
        self.send(|r| r.patch(path).json(body)).await
    }

    #[must_use]
    pub const fn products(&self) -> Resource<'_> {
        Resource(self, "/products")
    }

    #[must_use]
    pub const fn prices(&self) -> Resource<'_> {
        Resource(self, "/prices")
    }

    #[must_use]
    pub const fn customers(&self) -> Resource<'_> {
        Resource(self, "/customers")
    }

    #[must_use]
    pub const fn subscriptions(&self) -> Resource<'_> {
        Resource(self, "/subscriptions")
    }

    #[must_use]
    pub const fn transactions(&self) -> Resource<'_> {
        Resource(self, "/transactions")
    }

    #[must_use]
    pub const fn discounts(&self) -> Resource<'_> {
        Resource(self, "/discounts")
    }

    #[must_use]
    pub const fn adjustments(&self) -> Resource<'_> {
        Resource(self, "/adjustments")
    }

    #[must_use]
    pub const fn events(&self) -> Resource<'_> {
        Resource(self, "/events")
    }

    #[must_use]
    pub const fn notifications(&self) -> Resource<'_> {
        Resource(self, "/notifications")
    }

    /// A price for a product; `amount` in the currency's lowest unit (`"1000"` = $10.00).
    pub async fn create_price(
        &self,
        product_id: &str,
        amount: &str,
        currency_code: &str,
        description: &str,
    ) -> Result<Value> {
        self.prices()
            .create(json!({
                "product_id": product_id,
                "description": description,
                "unit_price": { "amount": amount, "currency_code": currency_code },
            }))
            .await
    }

    pub async fn customer_credit_balances(&self, id: &str) -> Result<Value> {
        self.get(&format!("/customers/{id}/credit-balances"), &[])
            .await
    }

    /// `effective_from`: `next_billing_period` or `immediately`.
    pub async fn cancel_subscription(&self, id: &str, effective_from: &str) -> Result<Value> {
        self.post(
            &format!("/subscriptions/{id}/cancel"),
            json!({ "effective_from": effective_from }),
        )
        .await
    }

    pub async fn pause_subscription(&self, id: &str, resume_at: Option<&str>) -> Result<Value> {
        let body = resume_at.map_or_else(|| json!({}), |at| json!({ "resume_at": at }));
        self.post(&format!("/subscriptions/{id}/pause"), body).await
    }

    pub async fn resume_subscription(&self, id: &str, effective_from: &str) -> Result<Value> {
        self.post(
            &format!("/subscriptions/{id}/resume"),
            json!({ "effective_from": effective_from }),
        )
        .await
    }

    /// Activate a trialing subscription now.
    pub async fn activate_subscription(&self, id: &str) -> Result<Value> {
        self.post(&format!("/subscriptions/{id}/activate"), json!({}))
            .await
    }

    /// One-time charge: `items` like `[{"price_id": "pri_..", "quantity": 1}]`.
    pub async fn charge_subscription(
        &self,
        id: &str,
        items: Value,
        effective_from: &str,
    ) -> Result<Value> {
        self.post(
            &format!("/subscriptions/{id}/charge"),
            json!({ "items": items, "effective_from": effective_from }),
        )
        .await
    }

    pub async fn update_payment_method_transaction(&self, subscription_id: &str) -> Result<Value> {
        self.get(
            &format!("/subscriptions/{subscription_id}/update-payment-method-transaction"),
            &[],
        )
        .await
    }

    /// Invoice PDF URL of a transaction.
    pub async fn transaction_invoice(&self, id: &str) -> Result<Value> {
        self.get(&format!("/transactions/{id}/invoice"), &[]).await
    }

    pub async fn credit_note(&self, adjustment_id: &str) -> Result<Value> {
        self.get(&format!("/adjustments/{adjustment_id}/credit-note"), &[])
            .await
    }

    pub async fn event_types(&self) -> Result<Value> {
        self.get("/event-types", &[]).await
    }

    pub async fn replay_notification(&self, id: &str) -> Result<Value> {
        self.post(&format!("/notifications/{id}/replay"), json!({}))
            .await
    }

    pub async fn notification_logs(&self, id: &str, params: Params<'_>) -> Result<Value> {
        self.get(&format!("/notifications/{id}/logs"), params).await
    }

    /// Checks a `Paddle-Signature` header (`ts=..;h1=..`) against the raw body: HMAC-SHA256 of
    /// `ts:body` with the webhook secret, compared in constant time, and `ts` within `max_age`
    /// seconds (0 = no age check).
    pub fn verify_webhook(&self, payload: &[u8], signature: &str, max_age: u64) -> Result<bool> {
        let secret = self
            .config
            .webhook_secret
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or(PaddleError::InvalidArgument(
                "No Paddle webhook secret configured. Set PADDLE_WEBHOOK_SECRET.",
            ))?;
        let part = |name: &str| {
            signature.split(';').find_map(|pair| {
                let (key, value) = pair.split_once('=')?;
                (key.trim() == name).then(|| value.trim())
            })
        };
        let (Some(ts), Some(h1)) = (part("ts"), part("h1")) else {
            return Ok(false);
        };
        let Ok(timestamp) = ts.parse::<i64>() else {
            return Ok(false);
        };
        if max_age > 0 && Timestamp::now().as_second().abs_diff(timestamp) > max_age {
            return Ok(false);
        }
        let Ok(expected) = hex::decode(h1) else {
            return Ok(false);
        };
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
            return Ok(false);
        };
        mac.update(ts.as_bytes());
        mac.update(b":");
        mac.update(payload);
        Ok(mac.verify_slice(&expected).is_ok())
    }
}

/// One collection (`/products`, `/subscriptions`, ...).
pub struct Resource<'a>(&'a Paddle, &'static str);

#[allow(clippy::missing_errors_doc)]
impl Resource<'_> {
    /// `per_page` (default from config) unless `params` sets it.
    pub async fn list(&self, params: Params<'_>) -> Result<Value> {
        let mut query = Vec::new();
        if !params.iter().any(|(k, _)| *k == "per_page") {
            query.push(("per_page", self.0.config.default_per_page.to_string()));
        }
        query.extend(params.iter().cloned());
        self.0.get(self.1, &query).await
    }

    pub async fn get(&self, id: &str) -> Result<Value> {
        self.0.get(&format!("{}/{id}", self.1), &[]).await
    }

    /// Checks the attributes Paddle requires: products `name` + `tax_category`, prices
    /// `product_id` + `unit_price`, customers `email`, transactions `items`, discounts `amount` +
    /// `type`, adjustments `transaction_id` + `action` + `reason` + `items`.
    pub async fn create(&self, attributes: Value) -> Result<Value> {
        let attributes = match attributes {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let required: &[(&str, &'static str)] = match self.1 {
            "/products" => &[
                ("name", "The \"name\" attribute is required."),
                (
                    "tax_category",
                    "The \"tax_category\" attribute is required (e.g. standard, digital-goods, saas).",
                ),
            ],
            "/prices" => &[
                (
                    "product_id",
                    "Both \"product_id\" and \"unit_price\" are required.",
                ),
                (
                    "unit_price",
                    "Both \"product_id\" and \"unit_price\" are required.",
                ),
            ],
            "/customers" => &[("email", "The \"email\" attribute is required.")],
            "/transactions" => &[("items", "The \"items\" array must not be empty.")],
            "/discounts" => &[
                ("amount", "Both \"amount\" and \"type\" are required."),
                ("type", "Both \"amount\" and \"type\" are required."),
            ],
            "/adjustments" => &[
                (
                    "transaction_id",
                    "\"transaction_id\", \"action\", \"reason\" and \"items\" are all required.",
                ),
                (
                    "action",
                    "\"transaction_id\", \"action\", \"reason\" and \"items\" are all required.",
                ),
                (
                    "reason",
                    "\"transaction_id\", \"action\", \"reason\" and \"items\" are all required.",
                ),
                (
                    "items",
                    "\"transaction_id\", \"action\", \"reason\" and \"items\" are all required.",
                ),
            ],
            _ => &[],
        };
        if let Some((_, message)) = required
            .iter()
            .find(|(key, _)| missing(attributes.get(*key).unwrap_or(&Value::Null)))
        {
            return Err(PaddleError::InvalidArgument(message));
        }
        self.0.post(self.1, Value::Object(attributes)).await
    }

    pub async fn update(&self, id: &str, attributes: Value) -> Result<Value> {
        self.0.patch(&format!("{}/{id}", self.1), attributes).await
    }

    pub async fn archive(&self, id: &str) -> Result<Value> {
        self.update(id, json!({ "status": "archived" })).await
    }
}

/// Reads `PADDLE_*` and registers a shared [`Paddle`] (`Inject<Paddle>`).
pub struct PaddleServiceProvider;

impl ServiceProvider for PaddleServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = PaddleConfig::default();
        let filled = |key: &str| env.get::<String>(key).filter(|v| !v.is_empty());
        let sandbox = env.get::<bool>("PADDLE_SANDBOX").unwrap_or(false);
        config.set(PaddleConfig {
            api_key: filled("PADDLE_API_KEY").unwrap_or_default(),
            base_url: filled("PADDLE_BASE_URL").unwrap_or_else(|| {
                if sandbox {
                    "https://sandbox-api.paddle.com".into()
                } else {
                    defaults.base_url
                }
            }),
            webhook_secret: filled("PADDLE_WEBHOOK_SECRET"),
            default_per_page: env
                .get("PADDLE_DEFAULT_PER_PAGE")
                .unwrap_or(defaults.default_per_page),
        });
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PaddleConfig>().clone();
        app.instance(Paddle::new(config));
    }
}
