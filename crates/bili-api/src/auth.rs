use reqwest::header::{COOKIE, REFERER, SET_COOKIE};
use serde_json::Value;

use crate::client::{norm_url, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::models::{AuthCookies, NavUserInfo, QrCodeSession, QrPollStatus};
use crate::wbi::{extract_wbi_key, mixin_key};

impl BiliClient {
    pub async fn get_nav(&self) -> Result<NavUserInfo> {
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/nav")
            .header(REFERER, "https://www.bilibili.com/");
        if !cookie_hdr.is_empty() {
            req = req.header(COOKIE, cookie_hdr);
        }
        let root: Value = req.send().await?.json().await?;
        let data = root.get("data").cloned().unwrap_or(Value::Null);

        let wbi_img = data.get("wbi_img").cloned().unwrap_or(Value::Null);
        let img_url = val_str(&wbi_img, "img_url");
        let sub_url = val_str(&wbi_img, "sub_url");
        if !img_url.is_empty() && !sub_url.is_empty() {
            let ik = extract_wbi_key(&img_url);
            let sk = extract_wbi_key(&sub_url);
            let mk = mixin_key(&ik, &sk);
            *self.wbi.write() = Some(crate::client::WbiKeys {
                img_key: ik,
                sub_key: sk,
                mixin: mk,
            });
        }

        let is_login = data.get("isLogin").and_then(|x| x.as_bool()).unwrap_or(false);
        let level_info = data.get("level_info").cloned().unwrap_or(Value::Null);

        let mut info = NavUserInfo {
            is_login,
            mid: val_i64(&data, "mid"),
            uname: val_str(&data, "uname"),
            face: norm_url(&val_str(&data, "face")),
            level: val_i64(&level_info, "current_level") as i32,
            current_exp: val_i64(&level_info, "current_exp"),
            next_exp: val_i64(&level_info, "next_exp"),
            money: data.get("money").and_then(|x| x.as_f64()).unwrap_or(0.0),
            wbi_img_url: img_url,
            wbi_sub_url: sub_url,
            ..Default::default()
        };

        if is_login {
            if let Ok(stat) = self
                .get_json(
                    "https://api.bilibili.com/x/web-interface/nav/stat",
                    &[],
                    false,
                    true,
                    "https://www.bilibili.com/",
                    "data",
                )
                .await
            {
                info.following = val_i64(&stat, "following");
                info.follower = val_i64(&stat, "follower");
                info.dynamic_count = val_i64(&stat, "dynamic_count");
            }
        }
        Ok(info)
    }

    pub async fn qr_generate(&self) -> Result<QrCodeSession> {
        let _ = self.ensure_buvid().await;
        let c = self.cookies.read().clone();
        let mut fp = Vec::new();
        if !c.buvid3.is_empty() {
            fp.push(format!("buvid3={}", c.buvid3));
        }
        if !c.buvid4.is_empty() {
            fp.push(format!("buvid4={}", c.buvid4));
        }
        let mut req = self
            .http
            .get("https://passport.bilibili.com/x/passport-login/web/qrcode/generate")
            .header(REFERER, "https://passport.bilibili.com/login");
        if !fp.is_empty() {
            req = req.header(COOKIE, fp.join("; "));
        }
        let root: Value = req.send().await?.json().await?;
        let data = root.get("data").cloned().unwrap_or(Value::Null);
        Ok(QrCodeSession {
            url: val_str(&data, "url"),
            qrcode_key: val_str(&data, "qrcode_key"),
        })
    }

    pub async fn qr_poll(&self, qrcode_key: &str) -> Result<QrPollStatus> {
        let url = format!(
            "https://passport.bilibili.com/x/passport-login/web/qrcode/poll?qrcode_key={}",
            urlencoding::encode(qrcode_key)
        );
        let resp = self
            .http
            .get(&url)
            .header(REFERER, "https://passport.bilibili.com/login")
            .send()
            .await?;

        let set_cookies: Vec<String> = resp
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(|s| s.to_string()))
            .collect();

        let root: Value = resp.json().await?;
        let data = root.get("data").cloned().unwrap_or(Value::Null);
        let code = val_i64(&data, "code");
        match code {
            86101 => Ok(QrPollStatus::Waiting),
            86090 => Ok(QrPollStatus::Scanned),
            86038 => Ok(QrPollStatus::Expired),
            0 => {
                let mut cookies = self.cookies.read().clone();
                // Parse Set-Cookie headers
                for hdr in &set_cookies {
                    if let Some(kv) = hdr.split(';').next() {
                        if let Some((k, v)) = kv.split_once('=') {
                            match k.trim() {
                                "SESSDATA" => cookies.sessdata = v.trim().to_string(),
                                "bili_jct" => cookies.bili_jct = v.trim().to_string(),
                                "DedeUserID" => cookies.dede_user_id = v.trim().to_string(),
                                "DedeUserID__ckMd5" => {
                                    cookies.dede_user_id_ck_md5 = v.trim().to_string()
                                }
                                "sid" => cookies.sid = v.trim().to_string(),
                                _ => {}
                            }
                        }
                    }
                }
                // Fallback: parse from data.url query params
                let redirect_url = val_str(&data, "url");
                if let Ok(parsed) = url::Url::parse(&redirect_url) {
                    for (k, v) in parsed.query_pairs() {
                        match k.as_ref() {
                            "SESSDATA" if cookies.sessdata.is_empty() => {
                                cookies.sessdata = v.into_owned()
                            }
                            "bili_jct" if cookies.bili_jct.is_empty() => {
                                cookies.bili_jct = v.into_owned()
                            }
                            "DedeUserID" if cookies.dede_user_id.is_empty() => {
                                cookies.dede_user_id = v.into_owned()
                            }
                            "DedeUserID__ckMd5" if cookies.dede_user_id_ck_md5.is_empty() => {
                                cookies.dede_user_id_ck_md5 = v.into_owned()
                            }
                            _ => {}
                        }
                    }
                }
                cookies.b_nut = chrono::Utc::now().timestamp().to_string();
                self.set_cookies(cookies.clone());
                let _ = self.ensure_buvid().await;
                Ok(QrPollStatus::Success(self.cookies()))
            }
            _ => Ok(QrPollStatus::Error(val_str(&data, "message"))),
        }
    }
}
