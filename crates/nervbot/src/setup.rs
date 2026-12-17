use super::*;
use reqwest::{StatusCode, Url};
use serde_json::Value;

impl NervBot {
    pub const OPENROUTER: &'static str = "https://openrouter.ai/api/v1";

    pub fn endpoint(value: &str) -> Result<String> {
        let url = Url::parse(value.trim()).context("Проверьте адрес API.")?;
        let local = matches!(url.host_str(), Some("localhost" | "[::1]"))
            || url
                .host_str()
                .and_then(|h| h.parse::<std::net::Ipv4Addr>().ok())
                .is_some_and(|ip| ip.is_loopback());
        ensure!(
            (url.scheme() == "https" || (local && url.scheme() == "http"))
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Нужен HTTPS без параметров и учётных данных. HTTP доступен только на этом компьютере."
        );
        Ok(url.as_str().trim_end_matches('/').to_owned())
    }

    pub fn recipient(&self) -> &str {
        self.target.endpoint.base_url()
    }

    /// No workspace data is used by either setup request.
    pub async fn models(base: &str, key: &str) -> Result<Vec<String>> {
        let data = request(base, key, None).await?;
        let mut ids: Vec<_> = data["data"]
            .as_array()
            .context("Введите модель вручную.")?
            .iter()
            .filter_map(|v| v["id"].as_str())
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains(char::is_control))
            .map(str::to_owned)
            .collect();
        ids.sort();
        ids.dedup();
        ensure!(!ids.is_empty(), "Список пуст. Введите модель вручную.");
        Ok(ids)
    }

    pub async fn probe(base: &str, model: &str, key: &str) -> Result<bool> {
        let model = model.trim();
        ensure!(!model.is_empty(), "Укажите модель.");
        // Reasoning tokens also consume the completion budget on OpenRouter.
        let router = Self::endpoint(base)? == Self::OPENROUTER;
        let (text_limit, tool_limit) = if router { (512, 512) } else { (16, 64) };
        let basic = json!({"model":model,"messages":[{"role":"user","content":"Reply OK"}],"max_tokens":text_limit});
        let response = request(base, key, Some(&basic)).await?;
        ensure!(
            response["choices"][0]["message"]["content"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty()),
            "Модель не вернула текст."
        );
        let tools = json!({"model":model,"messages":[{"role":"user","content":"Call ping"}],"max_tokens":tool_limit,
            "tools":[{"type":"function","function":{"name":"ping","description":"Connection test","parameters":{"type":"object","properties":{}}}}]});
        Ok(request(base, key, Some(&tools)).await.is_ok_and(|v| {
            v["choices"][0]["message"]["tool_calls"][0]["function"]["name"] == "ping"
        }))
    }
}

async fn request(base: &str, key: &str, body: Option<&Value>) -> Result<Value> {
    let base = NervBot::endpoint(base)?;
    // OpenRouter publishes its catalogue without authentication. Never attach a
    // stored token to this request, even if one is available.
    let public_catalog = body.is_none() && base == NervBot::OPENROUTER;
    let key = key.trim();
    ensure!(
        public_catalog || (!key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())),
        "Проверьте API-ключ."
    );
    let http = reqwest::Client::builder()
        .tls_backend_rustls()
        .redirect(redirect::Policy::none())
        .timeout(Duration::from_secs(
            if base == NervBot::OPENROUTER && body.is_some() {
                60
            } else {
                15
            },
        ))
        .build()?;
    let req = match body {
        None => http.get(format!("{base}/models")),
        Some(body) => http.post(format!("{base}/chat/completions")).json(body),
    };
    let req = if public_catalog {
        req
    } else {
        req.bearer_auth(key)
    };
    let response = req.send().await.map_err(|e| {
        if e.is_timeout() {
            anyhow!("Истекло время ожидания.")
        } else {
            anyhow!("Проверьте адрес API и сеть.")
        }
    })?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => bail!("Провайдер отклонил API-ключ."),
        StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST if body.is_some() => {
            bail!("Проверьте модель и адрес API.")
        }
        status if !status.is_success() => bail!("Провайдер вернул HTTP {}.", status.as_u16()),
        _ => {}
    }
    response
        .json()
        .await
        .context("Провайдер вернул неожиданный ответ.")
}
