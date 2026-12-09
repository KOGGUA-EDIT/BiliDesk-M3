use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::RwLock;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, COOKIE, ORIGIN, REFERER, USER_AGENT};
use serde_json::Value;

use crate::error::{BiliError, Result};
use crate::models::AuthCookies;
use crate::wbi::{extract_wbi_key, mixin_key, sign_wbi_params};

pub const USER_AGENT_STR: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct WbiKeys {
    pub img_key: String,
    pub sub_key: String,
    pub mixin: String,
}

pub struct BiliClient {
    pub(crate) http: reqwest::Client,
    pub(crate) cookies: RwLock<AuthCookies>,
    pub(crate) wbi: RwLock<Option<WbiKeys>>,
    write_ready: AtomicBool,
}

impl BiliClient {
    pub fn new(cookies: AuthCookies) -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_STR));
        headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/plain, */*"));
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("zh-CN,zh;q=0.9"));

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(16)
            .tcp_nodelay(true)
            .build()?;

        Ok(Self {
            http,
            cookies: RwLock::new(cookies),
            wbi: RwLock::new(None),
            write_ready: AtomicBool::new(false),
        })
    }

    pub fn cookies(&self) -> AuthCookies {
        self.cookies.read().clone()
    }

    pub fn set_cookies(&self, cookies: AuthCookies) {
        *self.cookies.write() = cookies;
        *self.wbi.write() = None;
        self.write_ready.store(false, Ordering::Relaxed);
    }

    pub fn is_logged_in(&self) -> bool {
        self.cookies.read().is_logged_in()
    }

    pub fn csrf(&self) -> String {
        self.cookies.read().bili_jct.clone()
    }

    pub fn uid(&self) -> i64 {
        self.cookies.read().uid()
    }

    pub fn invalidate_wbi(&self) {
        *self.wbi.write() = None;
    }

    pub async fn ensure_buvid(&self) -> Result<()> {
        if !self.cookies.read().buvid3.is_empty() {
            return Ok(());
        }
        self.rotate_buvid().await
    }

    pub async fn rotate_buvid(&self) -> Result<()> {
        let resp = self
            .http
            .get("https://api.bilibili.com/x/frontend/finger/spi")
            .header(REFERER, "https://www.bilibili.com/")
            .send()
            .await?;
        let v: Value = resp.json().await?;
        if let Some(data) = v.get("data") {
            let b3 = data.get("b_3").and_then(|x| x.as_str()).unwrap_or_default();
            let b4 = data.get("b_4").and_then(|x| x.as_str()).unwrap_or_default();
            if !b3.is_empty() {
                let mut c = self.cookies.write();
                c.buvid3 = b3.to_string();
                if !b4.is_empty() {
                    c.buvid4 = b4.to_string();
                }
                if c.b_nut.is_empty() {
                    c.b_nut = chrono::Utc::now().timestamp().to_string();
                }
            }
        }
        Ok(())
    }

    pub async fn ensure_wbi_keys(&self) -> Result<WbiKeys> {
        if let Some(k) = self.wbi.read().clone() {
            return Ok(k);
        }
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/nav")
            .header(REFERER, "https://www.bilibili.com/");
        if !cookie_hdr.is_empty() {
            req = req.header(COOKIE, cookie_hdr);
        }
        let v: Value = req.send().await?.json().await?;
        let wbi_img = v
            .get("data")
            .and_then(|d| d.get("wbi_img"))
            .ok_or_else(|| BiliError::Other("nav response missing wbi_img".into()))?;
        let img_url = wbi_img.get("img_url").and_then(|x| x.as_str()).unwrap_or_default();
        let sub_url = wbi_img.get("sub_url").and_then(|x| x.as_str()).unwrap_or_default();
        let img_key = extract_wbi_key(img_url);
        let sub_key = extract_wbi_key(sub_url);
        let mk = mixin_key(&img_key, &sub_key);
        let keys = WbiKeys {
            img_key,
            sub_key,
            mixin: mk,
        };
        *self.wbi.write() = Some(keys.clone());
        Ok(keys)
    }

    pub async fn ensure_write_ready(&self) {
        if self.write_ready.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.ensure_buvid().await;
        let c = self.cookies.read().clone();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let payload = serde_json::json!({
            "3064": 1,
            "5062": now_ms.to_string(),
            "03bf": "https%3A%2F%2Fwww.bilibili.com%2F",
            "39c8": "333.1007.fp.risk",
            "6e7c": "1920x1080",
            "3c43": { "2673": 0, "5766": 24, "6527": 0, "7003": 1 }
        });
        let cookie_hdr = c.to_cookie_header(true);
        let mut req = self
            .http
            .post("https://api.bilibili.com/x/internal/gaia-gateway/ExClimbWuzhi")
            .header(REFERER, "https://www.bilibili.com/")
            .header(ORIGIN, "https://www.bilibili.com")
            .form(&[("payload", payload.to_string())]);
        if !cookie_hdr.is_empty() {
            req = req.header(COOKIE, cookie_hdr);
        }
        let _ = req.send().await;
    }

    pub fn origin_for(referer: &str) -> String {
        url::Url::parse(referer)
            .ok()
            .map(|u| format!("{}://{}", u.scheme(), u.host_str().unwrap_or("www.bilibili.com")))
            .unwrap_or_else(|| "https://www.bilibili.com".to_string())
    }

    pub async fn get_json(
        &self,
        base_url: &str,
        params: &[(String, String)],
        sign_wbi: bool,
        fingerprint: bool,
        referer: &str,
        payload_key: &str,
    ) -> Result<Value> {
        if fingerprint {
            let _ = self.ensure_buvid().await;
        }

        let mut wbi_retried = false;
        let mut risk_retries: u32 = 2;

        loop {
            let full_url = if sign_wbi {
                let keys = self.ensure_wbi_keys().await?;
                let qs = sign_wbi_params(params, &keys.mixin, chrono::Utc::now().timestamp());
                format!("{}?{}", base_url, qs)
            } else if params.is_empty() {
                base_url.to_string()
            } else {
                let qs = params
                    .iter()
                    .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
                    .collect::<Vec<_>>()
                    .join("&");
                format!("{}?{}", base_url, qs)
            };

            let cookie_hdr = self.cookies.read().to_cookie_header(fingerprint);
            let mut req = self.http.get(&full_url).header(REFERER, referer);
            if !cookie_hdr.is_empty() {
                req = req.header(COOKIE, cookie_hdr);
            }

            let text = req.send().await?.text().await?;
            let trimmed = text.trim_start();
            if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html") {
                return Err(BiliError::RiskControl {
                    code: -2,
                    snippet: trimmed.chars().take(120).collect(),
                });
            }

            let root: Value = serde_json::from_str(&text)?;
            let code = root.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
            if code == 0 {
                return Ok(root.get(payload_key).cloned().unwrap_or(Value::Null));
            }
            if code == -403 && sign_wbi && !wbi_retried {
                wbi_retried = true;
                self.invalidate_wbi();
                continue;
            }
            if code == -412 && risk_retries > 0 {
                let delay_ms = 1500 * risk_retries as u64;
                risk_retries -= 1;
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                continue;
            }
            let msg = root
                .get("message")
                .or_else(|| root.get("msg"))
                .and_then(|x| x.as_str())
                .unwrap_or("API error")
                .to_string();
            return Err(BiliError::Api { code, message: msg });
        }
    }

    pub async fn post_form(
        &self,
        url: &str,
        form: &[(String, String)],
        referer: &str,
    ) -> Result<Value> {
        if !self.is_logged_in() {
            return Err(BiliError::NotLoggedIn);
        }
        self.ensure_write_ready().await;
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        let origin = Self::origin_for(referer);
        let resp = self
            .http
            .post(url)
            .header(REFERER, referer)
            .header(ORIGIN, origin)
            .header(COOKIE, cookie_hdr)
            .form(form)
            .send()
            .await?;
        let root: Value = resp.json().await?;
        let code = root.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
        if code == 0 {
            Ok(root.get("data").cloned().unwrap_or(Value::Null))
        } else {
            let msg = root
                .get("message")
                .or_else(|| root.get("msg"))
                .and_then(|x| x.as_str())
                .unwrap_or("POST failed")
                .to_string();
            Err(BiliError::Api { code, message: msg })
        }
    }

    pub async fn post_json(&self, url: &str, body: &Value, referer: &str) -> Result<Value> {
        if !self.is_logged_in() {
            return Err(BiliError::NotLoggedIn);
        }
        self.ensure_write_ready().await;
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        let origin = Self::origin_for(referer);
        let resp = self
            .http
            .post(url)
            .header(REFERER, referer)
            .header(ORIGIN, origin)
            .header(COOKIE, cookie_hdr)
            .json(body)
            .send()
            .await?;
        let root: Value = resp.json().await?;
        let code = root.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
        if code == 0 {
            Ok(root.get("data").cloned().unwrap_or(Value::Null))
        } else {
            let msg = root
                .get("message")
                .or_else(|| root.get("msg"))
                .and_then(|x| x.as_str())
                .unwrap_or("POST JSON failed")
                .to_string();
            Err(BiliError::Api { code, message: msg })
        }
    }

    pub async fn get_bytes(&self, url: &str, referer: &str, with_cookie: bool) -> Result<Vec<u8>> {
        let mut req = self.http.get(url).header(REFERER, referer);
        if with_cookie {
            let cookie_hdr = self.cookies.read().to_cookie_header(true);
            if !cookie_hdr.is_empty() {
                req = req.header(COOKIE, cookie_hdr);
            }
        }
        let resp = req.send().await?;
        if resp.status().as_u16() == 304 || !resp.status().is_success() {
            return Ok(Vec::new());
        }
        if let Some(code_hdr) = resp.headers().get("Bili-Status-Code") {
            if code_hdr.to_str().unwrap_or("") == "-304" {
                return Ok(Vec::new());
            }
        }
        Ok(resp.bytes().await?.to_vec())
    }
}

pub fn norm_url(u: &str) -> String {
    if u.starts_with("//") {
        format!("https:{}", u)
    } else if u.starts_with("http://") {
        u.replacen("http://", "https://", 1)
    } else {
        u.to_string()
    }
}

pub fn val_i64(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn val_str(v: &Value, key: &str) -> String {
    let s = v.get(key).and_then(|x| x.as_str()).unwrap_or_default();
    if s.contains('\u{FE0F}') || s.contains('\u{FE0E}') {
        s.chars()
            .filter(|&c| c != '\u{FE0F}' && c != '\u{FE0E}')
            .collect()
    } else {
        s.to_string()
    }
}

pub fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

pub fn parse_duration_str(s: &str) -> i64 {
    let parts: Vec<i64> = s.split(':').filter_map(|p| p.trim().parse().ok()).collect();
    match parts.len() {
        2 => parts[0] * 60 + parts[1],
        3 => parts[0] * 3600 + parts[1] * 60 + parts[2],
        1 => parts[0],
        _ => 0,
    }
}
